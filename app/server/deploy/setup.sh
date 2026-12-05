#!/usr/bin/env bash
# Run once on the Oracle VM as root, after Tailscale is up (`tailscale up`).
# Creates the `this-is-giedrius` user and folders, a server token, the systemd unit,
# and lets the tailnet (only) reach the server's port. Safe to run again:
# it keeps an existing token and ledger.
set -euo pipefail

PORT="${PORT:-8443}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ip="$(tailscale ip -4 | head -1)"
[ -n "$ip" ] || { echo "Tailscale has no address: run 'tailscale up' first." >&2; exit 1; }

id this-is-giedrius >/dev/null 2>&1 || useradd --system --home-dir /var/lib/this-is-giedrius --shell /usr/sbin/nologin this-is-giedrius
install -d -o this-is-giedrius -g this-is-giedrius -m 0700 /var/lib/this-is-giedrius /var/lib/this-is-giedrius/this-is-giedrius /var/lib/this-is-giedrius/secrets
install -d -o root -g root -m 0755 /opt/this-is-giedrius /opt/this-is-giedrius/ui

# `dev` builds, runs CI and Claude Code; it has no sudo except the deploy
# script, and cannot read /var/lib/this-is-giedrius (the ledger and the secrets).
id dev >/dev/null 2>&1 || useradd --create-home --shell /bin/bash dev
install -o root -g root -m 0755 "$HERE/this-is-giedrius-deploy" /usr/local/sbin/this-is-giedrius-deploy
echo 'dev ALL=(root) NOPASSWD: /usr/local/sbin/this-is-giedrius-deploy ""' > /etc/sudoers.d/this-is-giedrius-deploy
chmod 0440 /etc/sudoers.d/this-is-giedrius-deploy
visudo -cf /etc/sudoers.d/this-is-giedrius-deploy >/dev/null

token=/var/lib/this-is-giedrius/secrets/server-token
if [ ! -s "$token" ]; then
  (umask 077; openssl rand -hex 32 > "$token")
  chown this-is-giedrius:this-is-giedrius "$token"
  echo "New server token in $token (sudo cat it once to sign in from the phone and the Mac)."
fi

echo "FINANCE_LISTEN=$ip:$PORT" > /etc/this-is-giedrius-server.env
install -m 0644 "$HERE/this-is-giedrius-server.service" /etc/systemd/system/this-is-giedrius-server.service

# Oracle's Ubuntu images reject everything but SSH in iptables. Accept the
# tailnet interface only; the public interface stays closed.
if ! iptables -C INPUT -i tailscale0 -j ACCEPT 2>/dev/null; then
  iptables -I INPUT 1 -i tailscale0 -j ACCEPT
  command -v netfilter-persistent >/dev/null && netfilter-persistent save
fi

systemctl daemon-reload
systemctl enable this-is-giedrius-server
echo "Set up. Push the build with push.sh from the Mac, then: systemctl start this-is-giedrius-server"
echo "Address: http://$ip:$PORT"
