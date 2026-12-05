# The server

The app's commands, the built UI and the background work (bank sync, the
20:00 email, AI suggestions, forecasts) as one program on an always-on Linux
machine, so the phone can open the app in a browser and syncs run with the
laptop closed. Design: `docs/superpowers/specs/2026-11-24-cloud-hosting-design.md`.

It listens only on the Tailscale address, never on the public internet,
and every request needs the server token (a header from the Mac app, or the
cookie the login page sets on the phone).

## Oracle VM, once

1. **Instance** (Compute → Instances → Create): image Canonical Ubuntu 24.04
   (aarch64), shape `VM.Standard.A1.Flex` with 2 OCPU and 12 GB, boot
   volume 50 GB. Networking: the default new VCN with a public subnet and a
   public IPv4 address (Tailscale needs outbound internet). Paste your SSH
   public key (`~/.ssh/id_ed25519.pub`). "Out of host capacity" means try
   again later or another availability domain.
2. **SSH once over the public address**, `ssh ubuntu@<public ip>`, and:
   ```bash
   sudo apt-get update && sudo apt-get -y upgrade && sudo apt-get -y install unattended-upgrades
   curl -fsSL https://tailscale.com/install.sh | sh
   sudo tailscale up --ssh --hostname finance
   ```
   Approve the machine in the Tailscale admin page that link opens.
3. **Close the public door.** Networking → the VCN → its security list:
   delete the ingress rule for port 22. From now on `ssh ubuntu@finance`
   goes over Tailscale. (Tailscale itself needs no inbound rule.)
4. **Install the service**: copy `app/server/deploy/` to the VM and run
   `sudo ./setup.sh`. It prints the server's address and makes a token in
   `/var/lib/this-is-giedrius/secrets/server-token`.
5. **Push the build** from the Mac (Docker via `colima start`, and `trunk`):
   `app/server/deploy/push.sh ubuntu@finance`. Run it again after each change.

Until the move (step 5 of the design), the server runs against a **copy** of
the ledger and no bank secrets: syncs report `missing_config`.

## Layout on the VM

| Path | What |
|---|---|
| `/opt/this-is-giedrius/this-is-giedrius-server`, `/opt/this-is-giedrius/ui/` | The program and the built UI |
| `/var/lib/this-is-giedrius/this-is-giedrius/finance.sqlite3` | The ledger; `backups/` next to it |
| `/var/lib/this-is-giedrius/this-is-giedrius/move.sqlite3`, `move-photos/` | Move's data and pictures (made on first start) |
| `/var/lib/this-is-giedrius/secrets/` | `server-token`, later the bank and mail secrets (0600) |
| `/etc/this-is-giedrius-server.env` | `FINANCE_LISTEN=<tailnet ip>:8443` |

Logs: `journalctl -u this-is-giedrius-server`.

Forecasts use TimesFM when its two files (`config.json`, `model.safetensors`,
1.3 GB) are in `/var/lib/this-is-giedrius/this-is-giedrius/models/timesfm-3.0/`, owned by
`this-is-giedrius`; restart after copying them. Without them, simple forecasts.

## Running it locally

```bash
FINANCE_LISTEN=127.0.0.1:18443 FINANCE_UI_DIST=app/ui/dist \
FINANCE_SECRETS_DIR=/path/to/scratch/secrets FINANCE_DB=/path/to/copy.sqlite3 \
cargo run -p this-is-giedrius-server
```

`FINANCE_SECRETS_DIR` needs a `server-token` (`openssl rand -hex 32`). Never
point a local run at the real secrets folder: it would sync the real banks
against the copy.

## The Mac app as a window onto the server

Put the server's address in `~/Library/Application Support/this-is-giedrius/server-url`
(one line, e.g. `http://100.83.10.51:8443`) and the server token in
`…/this-is-giedrius/secrets/server-token` (0600), then restart the app. Every command
except updates now goes to the server, and the app stops its own bank sync,
email, suggestions and forecasts. Plain `http://` is accepted only for a
Tailscale address; anything else must be `https://`. Delete `server-url`
and restart to return to the local ledger (the two do not merge).

Not yet in server mode: screens do not reload by themselves after a sync
on the server (use the refresh button), and alerts are not shown.

## The phone

Open the server's `https://` address in Chrome, sign in with the token once,
then menu → "Install app" (the UI ships a web app manifest and icons).

Notifications: in the installed app, Manage → Settings → Phone notifications
→ "Turn on for this device" (on iPhone, Share → Add to Home Screen first;
iOS 16.4 or later). Budget and goal alerts then arrive as they happen, and on
a day that went over, the overspend summary at the email hour. The server
signs pushes with a VAPID key it makes on first start and keeps in the
secret store as `web-push-vapid-key`; deleting that file makes every phone
subscribe again. It sends only to Apple, Google, Mozilla and Microsoft push
services, outbound over HTTPS.

Gisel's daily brief: save the Mistral key in Manage → Settings → AI (it is
stored as `mistral-api-key` in the secret store), then turn the brief on in
Manage → Settings → Gisel's daily brief; "Make today's brief now" tries it
at once. The audio is kept in the ledger for two weeks and served to the
signed-in app at `/brief/audio/<date>.mp3`. The server calls
`api.mistral.ai` outbound over HTTPS.

## Move

Move is part of the same server and build; nothing else is installed.

**One address, one login (the owner's choice):** `giedriusathome.com`
is the front door. Add it to the tunnel as a public hostname
(→ `http://<tailnet ip>:8443`) and to the Access application that
protects money. It opens the home screen, and Money and Move both open
inside it (`giedriusathome.com/#money`, `/#move`), so the one Access login
covers everything. Notifications link to those addresses. Phone
notifications belong to an address: turn them on again in the app
installed from `giedriusathome.com`, and remove the old installed app.

`giedriusathome.com` is the only address in the tunnel and in the Access
application; `money.giedriusathome.com` was removed on 2026-12-05. The app
would still open Money or Move directly on a hostname that starts with
`money.` or `move.`, but each extra hostname asks for its own Access
sign-in, and all must be in the same Access application: the server knows
one AUD only.

The Health Connect export is uploaded to `POST /move/health-import` (96 MB
at most; Cloudflare's free plan allows 100 MB).

## Backups

The server holds the ledger; the Mac keeps copies. `app/server/deploy/pull-backup.sh ubuntu@<tailnet host>`
fetches a consistent copy into `~/Library/Application Support/this-is-giedrius/server-backups/`
(integrity-checked, last 14 kept). To go back to the Mac: quit the app, put a
copy at `this-is-giedrius/finance.sqlite3`, move `secrets/on-server/*` back into
`secrets/`, delete `server-url`, and stop the server so only one side syncs.

## A server set up before the rename

A server set up while this was the finance repository has the old names
(the `finance` user, `/opt/finance`, `/var/lib/finance`,
`finance-server.service`, `finance-deploy`). It keeps working: the deploy
falls back to the old deploy command (`go-live.sh`). To move it to the names
above, run once as root, after this version is deployed:

```sh
sudo /home/dev/this-is-giedrius/app/server/deploy/rename-from-finance.sh
```

It stops the server for a few seconds, renames the user and group, moves
`/var/lib` (the ledger and secrets go along untouched), `/opt` and the env
files, installs the new unit and deploy command, and starts it again. It
can be run again after a failure. The environment variables keep their
`FINANCE_` names, the ledger stays `finance.sqlite3`, and the login cookie
stays `finance_session`.

The data folder inside (`Finance`, and `~/Library/Application
Support/Finance` on the Mac) renames itself to `this-is-giedrius` the first
time the new build starts, and leaves a link at the old name so an older
build still finds the same data.

## Development and CI on the server

The `dev` user (no sudo) holds the checkout (`~/this-is-giedrius`), the Rust
toolchain, Trunk and `cargo-deny`, and runs the repository's GitHub Actions
runner (`~/actions-runner`, labels `self-hosted, Linux, ARM64`), so CI uses
no Actions minutes. `dev` cannot read `/var/lib/this-is-giedrius`. Its one root
command is `/usr/local/sbin/this-is-giedrius-deploy`, which installs the build staged
in `~/deploy` (`stage.sh` puts it there), restarts the service and puts the
previous build back if the new one does not stay up.

Every push to `main` that passes `check` and `supply-chain` is deployed by
the CI `deploy` job (built in the runner's workspace, never for pull
requests). `app/server/deploy/deploy-here.sh` does the same by hand from
`~/this-is-giedrius`. After changing `this-is-giedrius-deploy`, reinstall it as root:
`sudo install -o root -g root -m 0755 app/server/deploy/this-is-giedrius-deploy /usr/local/sbin/`. Deployed code still runs with the ledger, so the
separation guards against accidents, not against what gets merged.

## The phone: Cloudflare Access instead of the token

Behind the tunnel (`cloudflared`, public hostname → `http://<tailnet ip>:8443`,
an Access application allowing only the owner's email) the server trusts
the Access login and shows no token page. `/etc/this-is-giedrius-access.env`:

```
FINANCE_ACCESS_TEAM=<name>.cloudflareaccess.com
FINANCE_ACCESS_AUD=<the application's AUD tag>
FINANCE_ACCESS_EMAIL=<the owner's email>
```

Each request's `Cf-Access-Jwt-Assertion` must verify against the team's
keys, be for that AUD, in date, and name that email; otherwise 403. Without
the file, tunnel requests are refused. The token stays for the Mac app and
for browsers on the tailnet. Refusals are logged with their reason.
