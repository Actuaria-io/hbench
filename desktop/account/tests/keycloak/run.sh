#!/bin/sh
# Starts Keycloak 26.8.2 with realm-market.json (studio-essentials as hpg-infra-cloud's tofu/keycloak/clients.tf
# defines it, enabled) and runs the ignored sign-in test against it (src/e2e.rs).
# Usage, from desktop/account: sh tests/keycloak/run.sh
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
PORT=${KEYCLOAK_PORT:-8180}
NAME=actuaria-account-e2e-kc
docker rm -f "$NAME" >/dev/null 2>&1 || true
docker run -d --name "$NAME" -p "127.0.0.1:$PORT:8080" \
  -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=admin \
  -v "$HERE/realm-market.json:/opt/keycloak/data/import/realm-market.json:ro" \
  quay.io/keycloak/keycloak:26.8.2 start-dev --import-realm --http-port=8080 --hostname="http://127.0.0.1:$PORT" >/dev/null
trap 'docker rm -f "$NAME" >/dev/null 2>&1 || true' EXIT
i=0
until curl -sf "http://127.0.0.1:$PORT/realms/market/.well-known/openid-configuration" >/dev/null; do
  i=$((i + 1))
  [ $i -lt 90 ] || { docker logs "$NAME" | tail -40; echo "Keycloak did not start"; exit 1; }
  sleep 2
done
ACCOUNT_E2E_ISSUER="http://127.0.0.1:$PORT/realms/market" ACCOUNT_E2E_BROWSER="$HERE/browser.py" \
  cargo test --locked --manifest-path "$HERE/../../Cargo.toml" e2e -- --ignored --nocapture
