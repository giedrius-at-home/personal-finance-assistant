# This is Giedrius

One repository and one app for the owner's own tools, written in Rust
(Tauri 2 + Leptos). The app opens on a home screen that picks one of:

- **Money**: the personal finance app this repository started as. Most of
  this file is about it.
- **Move**: the gym, food and drink, and body log. See [Move](#move).

Both are the same build: one server, one web app, one Mac app, behind one
login at giedriusathome.com (`/#money` and `/#move` open an app directly;
"All apps" in each header goes back). That is the only address; the
app would also open Money or Move straight away on a hostname that starts
with `money.` or `move.`, but none is set up.

## Money

Local-first personal finance app for macOS.
Everything runs on this Mac: data lives in one SQLite file, the window uses
macOS Liquid Glass, and updates arrive as signed GitHub releases the app
checks for itself. The screens follow the web finance UI
(finance.giedriusathome.com, `personal-site`): same sections, design tokens,
Manrope and Tailwind classes, and the Python service's logic ported to Rust.

Design: [docs/specs/2026-10-26-finance-assistant-rust-design.md](docs/specs/2026-10-26-finance-assistant-rust-design.md)

## Layout

| Path | What |
|---|---|
| `crates/types` | Domain types shared by the backend and the UI |
| `crates/storage` | SQLite schema, ledger import and the ledger queries |
| `crates/core` | Finance logic: the canonical model, every report and every write (the Python service's port) |
| `crates/secrets` | Secrets in owner-only files (`Finance/secrets/`, 0600), zeroizing in memory |
| `crates/bank` | Enable Banking client (RS256 application token), consents in the secret store, one sync at a time |
| `crates/timesfm` | TimesFM 3.0 inference (ndarray; Accelerate on macOS) for the forecasts |
| `crates/ai` | Category suggestions on Mistral or Jev (TypeSafe), plus merchant research |
| `crates/mistral` | Mistral AI client (EU): chat, embeddings, Voxtral speech |
| `crates/notify` | Daily spending email (SMTP), Web Push, and Gisel's Mistral writer and voice |
| `crates/migrate` | One-off copy of the data from `laptopthree` |
| `crates/move-types` | Move's types, shared by its service and the UI |
| `crates/move-core` | Move: its own SQLite file, the gym reminder, scan reading, the Health Connect import |
| `app/src-tauri` | The macOS app ("This is Giedrius"): window, glass, commands, updater |
| `app/ui` | Leptos screens (compiled to WASM by Trunk; Tailwind 4 through Trunk): the home screen, Money, and Move in `src/moves` |
| `app/devserver` | Development only: serves the UI and commands over loopback |

## Setup

```bash
brew install rustup trunk cargo-binstall
rustup-init -y   # the toolchain itself comes from rust-toolchain.toml
cargo binstall -y tauri-cli@2.12.4
```

## Copy the data from laptopthree

Reads over SSH on the home network, writes nothing on the server, and checks
every account's postings and sums against MariaDB before replacing the local
database (the previous file is kept as `finance.sqlite3.before-migrate`).

```bash
cargo run --release -p this-is-giedrius-migrate
```

## Run

```bash
cd app/src-tauri && cargo tauri dev           # app with hot reload
cd app/src-tauri && cargo tauri build --bundles app   # needs the signing key, see below
```

To look at the UI in a browser against the real data:

```bash
(cd app/ui && trunk build) && cargo run --release -p this-is-giedrius-devserver -- app/ui/dist 1430
```

The development server writes too. Point it at a copy, never the real file,
when trying edits: `DEV_DB=/path/to/copy.sqlite3 cargo run --release -p this-is-giedrius-devserver …`.

Before the first write of each session the app saves a copy of the database
to `~/Library/Application Support/this-is-giedrius/backups/` (the last ten are kept).

## Bank sync

Banks sync straight from Enable Banking, replacing the old importer and
Firefly. Set up once in Manage → Banks:

1. **Application key**: the Enable Banking application id and its `.pem`
   private key. Both go to the secret store (owner-only files).
2. **Consents**: "Use saved consents" takes over the consents the old
   importer saved on this Mac, with their run history. To connect a bank or
   renew an expiring consent, use "Connect or renew": approve in the browser,
   paste the address the bank returns to (registered redirect, default
   `https://localhost:8444/eb-callback`; the page need not load), then map
   each shared account onto a ledger account. Every ledger account the old
   consent filled must stay mapped. Each bank shows when its consent ends.

While the app is open it checks every 15 minutes and syncs each bank once a
day (hourly retries after a failure, six hours after a rate limit). Each sync
downloads the last 30 days, writes booked transactions it has not seen (by the
bank's entry reference) and flags closed months that received late ones.

## Forecasts

Daily spending, group month-end totals and the three-month outlook use
TimesFM 3.0 when its weights are on this Mac (Hugging Face cache, or
Settings → Forecast model downloads them to
`~/Library/Application Support/this-is-giedrius/models/timesfm-3.0/`). Each method is
backtested against the old service's simple forecast on recent history and
kept only where it wins. Screens never wait: they show the simple forecast
until a background run (a few seconds, ~1.4 GB while it runs) has cached
TimesFM's answers for the current data.

## Suggestions, alerts and email

All off until switched on in Manage → Settings:

- **AI suggestions**: Mistral (EU-hosted) or Jev (TypeSafe) proposes categories
  for new transactions after each sync; proposals at 0.90 or more are applied
  automatically when that is on. Both keys live in the secret store
  (`mistral-api-key`, `typesafe-api-key`); nothing runs a model locally.
- **Notifications**: goal alerts as macOS notifications.
- **Daily spending email** at 20:00 over SMTP (password in the secret store),
  with a "Send test" button; Gisel's opening lines are written by Mistral.
- **Gisel's daily voice brief**: at the chosen hour (08:00 by default) Mistral
  writes a short script from the day's facts (what is left, groups near their
  limit, bills this week, habits against the four weeks before, one thing to
  change, a passing thought), Voxtral speaks it, and the phone gets a push that
  opens the player on Overview. Every number Gisel says is checked against
  the facts; otherwise fixed words are used. With "Also send it on Telegram",
  the brief also arrives as a Telegram voice message from the speaker's own
  bot: make one bot each for Gisel and Rafael with @BotFather, paste the
  tokens in the brief card (stored as `telegram-bot-gisel` and
  `telegram-bot-rafael` in the secret store), send each bot a message, and
  press Test; the chat (and your first name, which the persona calls you
  by) is found and saved from that message. The tone takes turns by day:
  mean but loving one day, full savage the next, loud cheering when the
  habits improve. With "Send a GIF after it", the persona also picks a
  reaction GIF for the day, found on GIPHY (rating R) with the key stored
  as `giphy-api-key`.

## Move

What the owner eats, drinks, lifts and measures, typed in their own words
(on the phone, between sets). Its data is separate from the ledger: `move.sqlite3`
and the pictures in `move-photos/`, beside `finance.sqlite3` on the server.
Move runs on the server only; the Mac app shows it when it is a window onto
the server (`app/server/README.md`).

- **Gym**: a session is logged by answering three fixed questions in the
  owner's own words: what kind of session, what was done ("pull ups 3x8
  with 40 kg help, curls 3x12 at 12.5"), and how it went. A Mistral model
  turns "what was done" into exercises and sets (keeping the names of
  exercises done before); it lands in the day's workout, where anything can
  be changed. The questions are the app's own; the model asks nothing. One
  exercise can also be typed by hand: any name, any number of sets, each
  with its own repetitions and kilograms. The kilograms count as weight
  lifted, as help (assisted pull-ups: "3 × 8 @ 40 kg help", where less is
  better) or not at all (body weight). Progress per exercise, and visits a
  week against the plan.
- **Food & drink**: what was eaten, in the owner's own words ("chicken curry
  with rice and a beer"). Nothing is counted: a Mistral model (the key from
  Money → Manage → Settings → AI) sorts each entry into kinds of food
  (vegetables, fish, whole grains, sweets, fried food…), and the screen
  shows the days each kind was eaten on over the last two weeks against the
  two before. Only the entry's text is sent. A food eaten before is not
  sent again, and the owner can put the kinds right by hand; without a key
  entries are kept and wait to be sorted. Alcohol is counted in standard
  drinks (about 10 g of alcohol each; estimated when left empty) with a
  weekly limit. Earlier foods can be logged again with one tap.
- **Body**: weight and tape measurements (any kind, any unit), progress
  pictures, and the gym's body composition scans. A picture of the scan
  sheet (InBody and the like) is read by a Mistral vision model (the key
  from Money → Manage → Settings → AI), and the owner checks every figure
  before it is saved. Progress pictures are never sent anywhere.
- **Gym reminder**: "You have been 3 days off the gym. Do you want to go
  today?", as a push notification to every phone with notifications on
  (Money → Manage → Settings → Phone notifications): after the chosen number
  of days off, or on a planned gym day, once a day at the chosen hour.
- **Watch data**: Samsung Health and Google Fit offer no way in from a
  server, so the Samsung watch's data comes through the phone. Samsung
  Health syncs to Health Connect; Health Connect → Manage data → Export
  makes a ZIP; Move → Plan & watch uploads it (steps, active calories,
  sleep, resting pulse, exercise sessions, weight). Android does not
  document the export's tables, so the import reads each kind only when
  its table is there and says what it found. It has been tested against a
  database built to the expected layout, not yet against a real export.

To try Move locally on scratch data (never the real files):

```bash
(cd app/ui && trunk build) && DEV_DB=/path/to/scratch/finance.sqlite3 \
MOVE_DB=/path/to/scratch/move.sqlite3 cargo run -p this-is-giedrius-devserver -- app/ui/dist 1430
```

Then open `http://127.0.0.1:1430/#move`.

## Checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p this-is-giedrius-ui --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace
cargo deny check
```

## Releases and updates

Every push to `main` that passes CI is released: once CI has passed (and
deployed the Oracle server), the Release workflow builds and signs
the app as `Giedrius.app.tar.gz`, tags the commit and publishes it with `latest.json`.
It can also be started by hand: **Actions → Release → Run workflow** (or
`gh workflow run release.yml`).

The repository is public, so GitHub's macOS runners build it for free.

- The version is the latest release's patch plus one, stamped into the build
  only; `main` keeps the last hand-set version.
- For a minor or major release, raise `version` in
  `app/src-tauri/tauri.conf.json` and `[workspace.package]` in the PR; the
  workflow uses it when it is newer than the latest release.

The installed app checks at launch and every 15 minutes, installs a new
release by itself and restarts into it once its window is not in front. It
reads the releases with a fine-grained GitHub token with read-only
**Contents** access to this repository (from when the repository was
private); paste it once under **Manage → Settings → Updates** (stored in
the secret store). Updates whose signature does not match the public key in
`tauri.conf.json` are rejected.

The signing key lives in the repository secrets `TAURI_SIGNING_PRIVATE_KEY`
and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Losing it means releases can no
longer update installed apps; a new key needs one manual reinstall.
