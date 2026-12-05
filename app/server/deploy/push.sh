#!/usr/bin/env bash
# From the Mac: build the server for Linux ARM (in Docker, e.g. colima) and
# the UI, copy both to the VM over the tailnet and restart the server.
# usage: app/server/deploy/push.sh <tailnet host, e.g. ubuntu@finance>
set -euo pipefail

host="${1:?usage: push.sh <user@tailnet-host>}"
root="$(cd "$(dirname "$0")/../../.." && pwd)"
# Under the repo (in the home folder), which colima shares with its VM.
out="$root/target/server-push"
rm -rf "$out" && mkdir -p "$out"

docker run --rm -v "$root":/src:ro -v "$out":/out -v finance-target:/target \
  -v finance-cargo:/usr/local/cargo/registry -e CARGO_TARGET_DIR=/target -w /src \
  rust:1-bookworm bash -c 'cargo build --release --locked -p this-is-giedrius-server && cp /target/release/this-is-giedrius-server /out/'
(cd "$root/app/ui" && trunk build --release --dist "$out/ui")

scp "$out/this-is-giedrius-server" "$host":/tmp/this-is-giedrius-server
scp -r "$out/ui" "$host":/tmp/this-is-giedrius-ui
ssh "$host" 'sudo install -m 0755 /tmp/this-is-giedrius-server /opt/this-is-giedrius/this-is-giedrius-server &&
  sudo rm -rf /opt/this-is-giedrius/ui && sudo mv /tmp/this-is-giedrius-ui /opt/this-is-giedrius/ui && sudo chown -R root:root /opt/this-is-giedrius/ui &&
  rm -f /tmp/this-is-giedrius-server && sudo systemctl restart this-is-giedrius-server && systemctl --no-pager status this-is-giedrius-server | head -5'
