#!/bin/sh
# Install hbench into HBENCH_INSTALL_DIR (default ~/.local/bin).
#   curl -fsSL https://github.com/Actuaria-io/hbench/releases/latest/download/install.sh -o hbench-install.sh && sh hbench-install.sh
# HBENCH_VERSION=vX.Y.Z (or a bare X.Y.Z) pins a release; the default is the latest release of Actuaria-io/hbench.
# HBENCH_CHANNEL=beta installs the beta channel's release instead (the version in the `beta-channel` release's
# latest.json: the newest beta, or a newer stable, whose release updated it; if a release's update of it failed, it
# can be behind stable until that job is re-run). HBENCH_VERSION still wins over it.
set -eu
REPO=Actuaria-io/hbench
# A site serving this script may fill in a default release here; HBENCH_VERSION still overrides it.
DEFAULT_VERSION=
# Resolve the install dir before the cd below, so a relative HBENCH_INSTALL_DIR means "relative to where this
# script was run" instead of a directory inside the temp dir, which the cleanup trap would delete.
DIR=${HBENCH_INSTALL_DIR:-}
if [ -z "$DIR" ]; then
  [ -n "${HOME:-}" ] || { echo "HOME is not set; set HBENCH_INSTALL_DIR to choose the install directory" >&2; exit 1; }
  DIR="$HOME/.local/bin"
fi
case "$DIR" in /*) ;; *) DIR="$PWD/$DIR" ;; esac
CHANNEL=${HBENCH_CHANNEL:-stable}
case "$CHANNEL" in stable | beta) ;; *) echo "unknown HBENCH_CHANNEL: $CHANNEL (use stable or beta)" >&2; exit 1 ;; esac

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) target=x86_64-unknown-linux-musl ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
  Darwin-arm64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  *) echo "unsupported platform: $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# /releases/latest redirects to /releases/tag/<tag>; reading the redirect, without fetching that page, avoids the API rate limit.
if [ -z "${HBENCH_VERSION:-}" ] && [ "$CHANNEL" = beta ]; then
  beta=$(curl -fsSL "https://github.com/$REPO/releases/download/beta-channel/latest.json" | sed -n 's/.*"version" *: *"\([0-9][0-9A-Za-z.-]*\)".*/\1/p' | head -n1)
  [ -n "$beta" ] || { echo "could not read the beta channel of $REPO" >&2; exit 1; }
  HBENCH_VERSION="v${beta#v}"
fi
tag=${HBENCH_VERSION:-${DEFAULT_VERSION:-}}
if [ -z "$tag" ]; then
  redirect=$(curl -fsSI -o /dev/null -w '%{redirect_url}' "https://github.com/$REPO/releases/latest") || { echo "could not reach $REPO to find its latest release (network error?)" >&2; exit 1; }
  [ -n "$redirect" ] || { echo "$REPO reported no latest release" >&2; exit 1; }
  tag=${redirect##*/}
fi
case "$tag" in
  v*) ;;
  [0-9]*) tag="v$tag" ;; # a bare HBENCH_VERSION=0.5.7 pins v0.5.7 just the same
  *) echo "not a release tag: '$tag' (expected vX.Y.Z; HBENCH_VERSION pins a release)" >&2; exit 1 ;;
esac
for f in "hbench-$tag-$target.tar.gz" SHA256SUMS; do
  curl -fsSL -o "$tmp/$f" "https://github.com/$REPO/releases/download/$tag/$f" || { echo "could not download $f of hbench $tag from $REPO" >&2; exit 1; }
done

cd "$tmp"
grep " hbench-$tag-$target.tar.gz\$" SHA256SUMS > sum || { echo "SHA256SUMS of $tag has no entry for hbench-$tag-$target.tar.gz" >&2; exit 1; }
if command -v sha256sum >/dev/null 2>&1; then sha256sum -c sum >/dev/null; else shasum -a 256 -c sum >/dev/null; fi
tar -xzf "hbench-$tag-$target.tar.gz"
mkdir -p "$DIR"
install -m 755 "hbench-$tag-$target/hbench" "$DIR/hbench"
# The tarball's license and readme go to hbench's own doc dir: in $DIR they could overwrite another tool's. A failure
# here, or no HOME, does not fail the install.
data=${XDG_DATA_HOME:-${HOME:+$HOME/.local/share}}
if [ -n "$data" ]; then
  mkdir -p "$data/doc/hbench" 2>/dev/null || true
  for f in LICENSE README.md; do
    install -m 644 "hbench-$tag-$target/$f" "$data/doc/hbench/$f" 2>/dev/null || true
  done
fi
echo "installed hbench $tag to $DIR/hbench"
case ":$PATH:" in *":$DIR:"*) ;; *) echo "add $DIR to your PATH" ;; esac
