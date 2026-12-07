#!/bin/sh
# Create or update the desktop app's Keycloak client (desktop/account/keycloak-client.json) in the `market` realm.
# Run it on the host of the Keycloak container: the admin API isn't reachable from outside.
#
#   sh desktop/scripts/keycloak-client.sh <keycloak-container> <admin-user>
#
# It asks for the admin password (kcadm's own prompt; nothing is stored outside the container's kcadm config).
# KC_URL is Keycloak as seen from inside the container (default http://localhost:8080); ADMIN_REALM defaults to master.
set -eu

container=${1:?usage: keycloak-client.sh <keycloak-container> <admin-user>}
user=${2:?usage: keycloak-client.sh <keycloak-container> <admin-user>}
url=${KC_URL:-http://localhost:8080}
admin_realm=${ADMIN_REALM:-master}
json="$(cd "$(dirname "$0")/.." && pwd)/account/keycloak-client.json"
kcadm="/opt/keycloak/bin/kcadm.sh"

docker exec -it "$container" "$kcadm" config credentials --server "$url" --realm "$admin_realm" --user "$user"

id=$(docker exec "$container" "$kcadm" get clients -r market -q clientId=studio-essentials --fields id --format csv --noquotes)
if [ -n "$id" ]; then
  docker exec -i "$container" "$kcadm" update "clients/$id" -r market -f - <"$json"
  echo "Updated studio-essentials ($id) in realm market."
else
  docker exec -i "$container" "$kcadm" create clients -r market -f - <"$json"
  echo "Created studio-essentials in realm market."
fi
