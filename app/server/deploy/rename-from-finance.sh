#!/usr/bin/env bash
# Run once on the server as root, after the change that renamed the
# server's names is on main and deployed:
#   sudo /home/dev/this-is-giedrius/app/server/deploy/rename-from-finance.sh
#
# Moves a server set up as `finance` to `this-is-giedrius`: the user and
# group, /var/lib (the ledger and the secrets go along, untouched), /opt,
# the env files, the systemd unit and dev's deploy command. The server is
# down for the few seconds in between. Each step is skipped when it is
# already done, so it is safe to run again after a failure. Nothing is
# deleted but the old unit, the old deploy command and its sudoers line.
set -euo pipefail

old=finance
new=this-is-giedrius
HERE="$(cd "$(dirname "$0")" && pwd)"
[ "$(id -u)" = 0 ] || { echo "Run as root (sudo)." >&2; exit 1; }
[ -f "$HERE/$new-server.service" ] && [ -f "$HERE/$new-deploy" ] || {
  echo "Run it from the repository's app/server/deploy folder." >&2; exit 1; }
if ! id "$old" >/dev/null 2>&1 && ! id "$new" >/dev/null 2>&1; then
  echo "No $old or $new user here: use setup.sh for a new server." >&2; exit 1
fi
for path in "/var/lib/$new" "/opt/$new"; do
  base="$(dirname "$path")/$old"
  if [ -e "$path" ] && [ -e "$base" ]; then
    echo "Both $base and $path exist; not guessing which one is the real one." >&2; exit 1
  fi
done

moved() {  # $1 -> $2, when $1 is there and $2 is not
  if [ -e "$1" ] && [ ! -e "$2" ]; then mv "$1" "$2"; echo "moved $1 -> $2"; fi
}

systemctl stop "$old-server" 2>/dev/null || true
systemctl stop "$new-server" 2>/dev/null || true

if id "$old" >/dev/null 2>&1; then
  usermod --login "$new" --home "/var/lib/$new" "$old"
  echo "renamed user $old -> $new"
fi
if getent group "$old" >/dev/null; then
  groupmod --new-name "$new" "$old"
  echo "renamed group $old -> $new"
fi

moved "/var/lib/$old" "/var/lib/$new"
moved "/opt/$old" "/opt/$new"
moved "/opt/$new/$old-server" "/opt/$new/$new-server"
moved "/opt/$new/$old-server.prev" "/opt/$new/$new-server.prev"
moved "/etc/$old-server.env" "/etc/$new-server.env"
moved "/etc/$old-access.env" "/etc/$new-access.env"
[ -x "/opt/$new/$new-server" ] || { echo "No program in /opt/$new." >&2; exit 1; }
[ -f "/etc/$new-server.env" ] || { echo "No /etc/$new-server.env." >&2; exit 1; }

systemctl disable "$old-server" 2>/dev/null || true
rm -f "/etc/systemd/system/$old-server.service"
install -m 0644 "$HERE/$new-server.service" "/etc/systemd/system/$new-server.service"
systemctl daemon-reload
systemctl enable "$new-server"

install -o root -g root -m 0755 "$HERE/$new-deploy" "/usr/local/sbin/$new-deploy"
echo "dev ALL=(root) NOPASSWD: /usr/local/sbin/$new-deploy \"\"" > "/etc/sudoers.d/$new-deploy"
chmod 0440 "/etc/sudoers.d/$new-deploy"
visudo -cf "/etc/sudoers.d/$new-deploy" >/dev/null
rm -f "/etc/sudoers.d/$old-deploy" "/usr/local/sbin/$old-deploy"

systemctl start "$new-server"
sleep 5
if [ "$(systemctl is-active "$new-server")" = active ]; then
  echo "$new-server is up. Logs: journalctl -u $new-server"
else
  journalctl -u "$new-server" -n 30 --no-pager >&2 || true
  echo "$new-server did not start; see the log above." >&2
  exit 1
fi
