//! The Finance server: the app's commands and the built UI over HTTP on a
//! private network (Tailscale), plus what the app does in the background —
//! bank sync, the daily email, AI suggestions, forecasts — so they run with
//! the laptop closed and the phone can open the same screens in a browser.
//!
//! Configuration, all from the environment (see `app/server/README.md`):
//! - `FINANCE_LISTEN`: address and port, never `0.0.0.0`.
//! - `FINANCE_UI_DIST`: the built UI (`app/ui/dist`).
//! - `FINANCE_SECRETS_DIR`: the secret store folder; must be set. Holds
//!   `server-token` and, once moved, the bank and mail secrets.
//! - `FINANCE_ACCESS_TEAM`, `FINANCE_ACCESS_AUD`, `FINANCE_ACCESS_EMAIL`
//!   (optional, all three): trust that Cloudflare Access login (`access.rs`).
//! - `FINANCE_DB` (optional): the ledger; default `<data dir>/Finance/finance.sqlite3`.
//! - `MOVE_DB` (optional): Move's data; default `<data dir>/Finance/move.sqlite3`,
//!   with its pictures in `move-photos/` beside it.
//! - `FINANCE_MODEL_DIR` (optional): the TimesFM weights; default
//!   `<data dir>/Finance/models/timesfm-3.0`.

use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde_json::Value;
use this_is_giedrius_ai::Assistant;
use this_is_giedrius_bank::{Credentials, Syncer};
use this_is_giedrius_core::daily::SeriesForecaster;
use this_is_giedrius_core::forecast_model::ForecastModel;
use this_is_giedrius_core::service::Service;
use this_is_giedrius_core::spending_email::{Message, Sender, Smtp};
use this_is_giedrius_notify::giphy::{self, Giphy};
use this_is_giedrius_notify::push::{self, Http, PushAlerts, PushMessage, Pusher, Vapid};
use this_is_giedrius_notify::telegram::{self, Bot, Https};
use this_is_giedrius_notify::{EmailAlerts, Fanout, Mailer, MistralBrief, MistralWriter};
use this_is_giedrius_secrets::{Item, Secret};
use this_is_giedrius_server::access::{self, Access};
use this_is_giedrius_server::auth;
use this_is_giedrius_server::commands::{self, arg, ok};
use this_is_giedrius_server::http::{self, Request, respond, respond_with};
use this_is_giedrius_server::move_commands;
use this_is_giedrius_timesfm::{FILES, NAME, TimesFm};
use this_is_giedrius_types::notify::{
    Brief, BriefPreview, BriefSettings, BriefStatus, DaySummary, EmailSettings, Persona,
    PushStatus, PushSubscription, VoiceOption,
};

/// Bank sync checks for due banks this often; each bank syncs once a day.
const BANK_EVERY: Duration = Duration::from_secs(15 * 60);
/// The daily email's slot is checked this often.
const EMAIL_EVERY: Duration = Duration::from_secs(15 * 60);
/// A suggestion pass every minute, or sooner after a sync wrote transactions.
const AI_EVERY: Duration = Duration::from_secs(60);
/// Mistral writing an email line or the brief's script.
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
/// Voxtral speaking a brief of a minute or so.
const SPEAK_TIMEOUT: Duration = Duration::from_secs(120);
/// Let the server settle before the first background run.
const FIRST: Duration = Duration::from_secs(60);
/// A wrong login waits this long, to slow guessing (the token is 256 bits).
const WRONG_LOGIN: Duration = Duration::from_secs(1);
/// The gym reminder's hour is checked this often.
const REMINDER_EVERY: Duration = Duration::from_secs(10 * 60);
/// Reading a scan sheet's picture.
const SCAN_TIMEOUT: Duration = Duration::from_secs(90);
/// Reading what the owner typed (food to sort, a gym session): a short
/// answer, and the owner waits.
const TEXT_TIMEOUT: Duration = Duration::from_secs(30);
/// The phone's Health Connect export, uploaded as one file.
const HEALTH_IMPORT: &str = "/move/health-import";
const MAX_HEALTH_IMPORT: usize = 96 << 20;

#[derive(Debug)]
struct App {
    service: Service,
    /// Move's own data (gym, food, body); `None` when it could not be
    /// opened (logged at start), and Money still runs.
    moves: Option<move_core::Service>,
    syncer: Syncer,
    assistant: Assistant,
    token: Secret,
    /// The owner's Cloudflare Access login, when configured (the phone).
    access: Option<Access>,
    dist: PathBuf,
    model_dir: PathBuf,
    /// Web Push to the installed web app; `None` when the key could not be
    /// made or read (logged at start).
    pusher: Option<Arc<Pusher<Http>>>,
    /// The Telegram Bot API client; `None` when it could not be built.
    telegram: Option<Https>,
    /// GIPHY, for the GIF after the Telegram brief.
    giphy: Option<Giphy>,
}

fn required(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("{name} must be set"))
}

fn main() -> Result<()> {
    let address = auth::listen_address(&required("FINANCE_LISTEN")?).map_err(anyhow::Error::msg)?;
    let dist = PathBuf::from(required("FINANCE_UI_DIST")?);
    if !dist.join("index.html").is_file() {
        bail!("FINANCE_UI_DIST has no index.html: {}", dist.display());
    }
    // Without it the store would fall back to a macOS path.
    required("FINANCE_SECRETS_DIR")?;
    let token = this_is_giedrius_secrets::get(Item::ServerToken)?
        .map(|t| Secret::new(t.expose().trim().to_owned()))
        .filter(|t| auth::valid_token(t.expose()))
        .context("the secret store needs a server-token of 32 or more letters, digits, - or _ (openssl rand -hex 32)")?;
    let db = match std::env::var_os("FINANCE_DB") {
        Some(path) => PathBuf::from(path),
        None => this_is_giedrius_storage::default_db_path()?,
    };
    let model_dir = match std::env::var_os("FINANCE_MODEL_DIR") {
        Some(path) => PathBuf::from(path),
        None => this_is_giedrius_storage::data_dir()?
            .join("models")
            .join("timesfm-3.0"),
    };
    // Lives as long as the process; every thread borrows it.
    let app: &'static App = Box::leak(Box::new(App {
        service: Service::new(db),
        moves: move_commands::db_path()
            .and_then(|path| move_core::Service::open(&path))
            .inspect_err(|e| eprintln!("move: off ({e})"))
            .ok(),
        syncer: Syncer::default(),
        assistant: Assistant::default(),
        token,
        access: Access::from_env().map_err(anyhow::Error::msg)?,
        dist,
        model_dir,
        pusher: pusher(),
        telegram: Https::new()
            .inspect_err(|e| eprintln!("telegram: {e}"))
            .ok(),
        giphy: Giphy::new().inspect_err(|e| eprintln!("giphy: {e}")).ok(),
    }));
    // Notifications are signed by the owner's persona (Gisel or Rafael).
    this_is_giedrius_core::rafael::set_persona(app.service.persona_name());
    install_model(app);
    register_alerts(app);
    schedule(app);

    let listener = TcpListener::bind(address)?;
    eprintln!("this-is-giedrius-server on http://{address}");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        std::thread::spawn(move || {
            stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
            if let Err(e) = handle(&mut stream, app) {
                eprintln!("request failed: {e}");
            }
        });
    }
    Ok(())
}

const LOGIN_PAGE: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>This is Giedrius</title>
<style>body{font-family:system-ui,sans-serif;display:grid;place-items:center;min-height:100vh;margin:0}form{display:grid;gap:12px;width:min(320px,90vw)}input,button{font:inherit;padding:10px;border-radius:8px;border:1px solid #999}</style>
</head><body><form method="post" action="/login">
<label for="token">Server token</label>
<input id="token" name="token" type="password" autocomplete="current-password" required>
<button type="submit">Open</button>
</form></body></html>"#;

fn handle(stream: &mut TcpStream, app: &App) -> Result<()> {
    let limit = |route: &str| match route {
        HEALTH_IMPORT => MAX_HEALTH_IMPORT,
        _ => http::MAX_BODY,
    };
    let Some(request) = http::read_within(stream, limit)? else {
        return respond(stream, "413 Content Too Large", "text/plain", b"too large");
    };
    let route = request.route();
    // Through the Cloudflare tunnel the Access login decides, alone: a
    // request that carries its header gets in on that or not at all, and is
    // never offered the token page.
    let via_access = request.header(access::HEADER);
    let by_access = match (&app.access, via_access) {
        (Some(access), Some(token)) => access.allows(token),
        _ => false,
    };
    if via_access.is_some() && !by_access {
        return respond(stream, "403 Forbidden", "text/plain", b"forbidden");
    }
    if route == "/login" {
        return if by_access {
            respond_with(
                stream,
                "303 See Other",
                "text/plain",
                &[("Location", "/")],
                b"",
            )
        } else {
            login(stream, app, &request)
        };
    }
    if !by_access && !auth::authorized(&request, app.token.expose()) {
        return if route.starts_with("/invoke/") {
            respond(
                stream,
                "401 Unauthorized",
                "application/json",
                br#""Sign in again.""#,
            )
        } else {
            respond_with(
                stream,
                "303 See Other",
                "text/plain",
                &[("Location", "/login")],
                b"",
            )
        };
    }
    if request.method == "GET"
        && let Some(date) = route
            .strip_prefix("/brief/audio/")
            .and_then(|r| r.strip_suffix(".mp3"))
    {
        return match app.service.brief_audio(date) {
            Ok(Some(audio)) => respond_with(
                stream,
                "200 OK",
                "audio/mpeg",
                &[("Cache-Control", "private, max-age=86400")],
                &audio,
            ),
            _ => respond(stream, "404 Not Found", "text/plain", b"no audio"),
        };
    }
    if request.method == "POST" && route == HEALTH_IMPORT {
        if !auth::same_origin(&request) {
            return respond(stream, "403 Forbidden", "text/plain", b"forbidden");
        }
        let report =
            moves(app).and_then(|m| m.import_health(&request.body, jiff::Timestamp::now()));
        return match ok(report) {
            Ok(v) => respond(
                stream,
                "200 OK",
                "application/json",
                v.to_string().as_bytes(),
            ),
            Err(e) => respond(
                stream,
                "400 Bad Request",
                "application/json",
                Value::String(e).to_string().as_bytes(),
            ),
        };
    }
    if request.method == "POST"
        && let Some(cmd) = route.strip_prefix("/invoke/")
    {
        if !auth::same_origin(&request) {
            return respond(stream, "403 Forbidden", "text/plain", b"forbidden");
        }
        let args: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        return match run(app, cmd, args) {
            Ok(v) => respond(
                stream,
                "200 OK",
                "application/json",
                v.to_string().as_bytes(),
            ),
            Err(e) => respond(
                stream,
                "400 Bad Request",
                "application/json",
                Value::String(e).to_string().as_bytes(),
            ),
        };
    }
    http::serve_file(stream, &app.dist, route)
}

/// The login page, and its form: the right token gets the session cookie.
fn login(stream: &mut TcpStream, app: &App, request: &Request) -> Result<()> {
    if request.method != "POST" {
        return respond(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            LOGIN_PAGE.as_bytes(),
        );
    }
    // Why a login was refused goes to the log (never the token itself), so a
    // failure behind a proxy can be told apart from a mistyped token.
    let refused = if !auth::same_origin(request) {
        Some(format!(
            "origin {:?} is not host {:?}",
            request.header("origin").unwrap_or(""),
            request.header("host").unwrap_or("")
        ))
    } else {
        match auth::login_token(&request.body) {
            None => Some(format!(
                "no usable token in a {}-byte form (64 letters and digits expected)",
                request.body.len()
            )),
            Some(t) if !auth::token_matches(t, app.token.expose()) => Some(format!(
                "a well-formed {}-character token did not match",
                t.len()
            )),
            Some(_) => None,
        }
    };
    if let Some(reason) = refused {
        eprintln!("login refused: {reason}");
        std::thread::sleep(WRONG_LOGIN);
        return respond_with(
            stream,
            "303 See Other",
            "text/plain",
            &[("Location", "/login")],
            b"",
        );
    }
    // HttpOnly: page scripts never see it. SameSite=Strict: other sites'
    // pages cannot send it. Not `Secure`: the private network is plain
    // HTTP, encrypted by WireGuard underneath.
    let cookie = format!(
        "{}={}; HttpOnly; SameSite=Strict; Path=/; Max-Age=31536000",
        auth::COOKIE,
        app.token.expose()
    );
    respond_with(
        stream,
        "303 See Other",
        "text/plain",
        &[("Location", "/"), ("Set-Cookie", &cookie)],
        b"",
    )
}

/// Sends with the secret store's SMTP password, read only when an email
/// goes out (as the app's `StoredMailer`).
#[derive(Debug)]
struct StoredMailer(Smtp);

impl Sender for StoredMailer {
    fn send(&self, message: &Message) -> Result<(), String> {
        let password = this_is_giedrius_secrets::get(Item::SmtpPassword)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Save the SMTP password first.".to_owned())?;
        Mailer::smtp(self.0.clone(), &password)?.send(message)
    }
}

fn password_set() -> bool {
    matches!(
        this_is_giedrius_secrets::get(Item::SmtpPassword),
        Ok(Some(_))
    )
}

fn moves(app: &App) -> Result<&move_core::Service, String> {
    app.moves
        .as_ref()
        .ok_or_else(|| "Move's data could not be opened on the server.".to_owned())
}

/// The figures on a scan sheet's picture, read by Mistral's vision model,
/// for the owner to check. Nothing is saved here.
fn read_scan(app: &App, picture: &move_types::Picture) -> Result<move_types::Scan, String> {
    let service = moves(app)?;
    let (bytes, extension) = move_core::Service::decode(picture)?;
    let mime = match extension {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    let client = app
        .assistant
        .mistral(SCAN_TIMEOUT)
        .map_err(|_| "Save the Mistral key first (Money → Manage → Settings → AI).".to_owned())?;
    let answer = client
        .chat_json_image(
            &service.settings()?.scan_model,
            Some(move_core::scan::SYSTEM),
            &move_core::scan::prompt(),
            mime,
            &bytes,
        )
        .map_err(|e| {
            format!(
                "The scan could not be read: {}",
                this_is_giedrius_mistral::message(&e)
            )
        })?;
    move_core::scan::parse(&answer)
}

/// One question to Mistral about text the owner typed in Move; `what` names
/// the thing that failed ("The food could not be sorted").
fn ask_mistral(
    app: &App,
    system: &str,
    what: &str,
    model: &str,
    prompt: &str,
) -> Result<String, String> {
    let client = app
        .assistant
        .mistral(TEXT_TIMEOUT)
        .map_err(|_| "Save the Mistral key first (Money → Manage → Settings → AI).".to_owned())?;
    client
        .attempts(2)
        .chat_json(model, Some(system), prompt, 0.0)
        .map_err(|e| format!("{what}: {}", this_is_giedrius_mistral::message(&e)))
}

/// Sort the food entries that wait into kinds with Mistral; how many
/// names were sorted.
fn sort_foods(app: &App) -> Result<u32, String> {
    moves(app)?.sort_waiting_foods(|model, prompt| {
        ask_mistral(
            app,
            move_core::food::SYSTEM,
            "The food could not be sorted",
            model,
            prompt,
        )
    })
}

/// Log a gym session from the owner's answers, read by Mistral.
fn log_session(
    app: &App,
    answers: &move_types::SessionAnswers,
) -> Result<move_types::Workout, String> {
    moves(app)?.log_session(answers, |model, prompt| {
        ask_mistral(
            app,
            move_core::session::SYSTEM,
            "The session could not be read",
            model,
            prompt,
        )
    })
}

/// The commands that need the server's own parts; the rest are shared.
fn run(app: &App, cmd: &str, args: Value) -> Result<Value, String> {
    let (service, syncer) = (&app.service, &app.syncer);
    if cmd == "move_read_scan" {
        return arg(args, "picture").and_then(|p| ok(read_scan(app, &p)));
    }
    if cmd == "move_sort_foods" {
        return ok(sort_foods(app));
    }
    if cmd == "move_log_session" {
        return arg(args, "answers").and_then(|a| ok(log_session(app, &a)));
    }
    if cmd.starts_with("move_") {
        let done = move_commands::run(moves(app)?, cmd, args)
            .unwrap_or_else(|| Err(format!("unknown command {cmd}")));
        // A new food is sorted right away; when that fails it waits for
        // the next one (or "Sort now"), and the entry is saved all the same.
        if cmd == "move_save_food"
            && done.is_ok()
            && let Err(why) = sort_foods(app)
        {
            eprintln!("move: {why}");
        }
        return done;
    }
    match cmd {
        "bank_sync_status" => ok(syncer.report(service)),
        "sync_bank" => {
            let result = arg::<String>(args, "bank").and_then(|bank| syncer.sync(service, &bank));
            if result
                .as_ref()
                .is_ok_and(|r| r.created.is_some_and(|n| n > 0))
            {
                app.assistant.wake();
            }
            ok(result)
        }
        "renew_bank_consent" => arg(args, "consent").and_then(|c| ok(syncer.renew(service, &c))),
        "adopt_bank_consents" => {
            Err("Saved consents are taken over on the Mac, before the move.".to_owned())
        }
        "set_bank_credentials" => arg(args, "credentials")
            .and_then(|c| Credentials::store(&c).map_err(|e| e.to_string()))
            .map(|()| Value::Null),
        "forget_bank_credentials" => Credentials::forget()
            .map_err(|e| e.to_string())
            .map(|()| Value::Null),
        // The address to approve at; the server has no browser to open it.
        "bank_link_start" => arg(args, "start").and_then(|s| ok(syncer.link_start(&s))),
        "bank_link_finish" => arg::<String>(args.clone(), "bank").and_then(|bank| {
            let address = arg::<String>(args, "address")?;
            ok(syncer.link_finish(service, &bank, &address))
        }),
        "bank_link_confirm" => {
            arg(args, "confirm").and_then(|c| ok(syncer.link_confirm(service, &c)))
        }
        "email_status" => ok(service.email_status(password_set())),
        "save_email_settings" => {
            let saved = arg(args, "settings").and_then(|s| service.save_email_settings(s));
            ok(saved.and_then(|_| service.email_status(password_set())))
        }
        "set_smtp_password" => arg::<String>(args, "password").and_then(|p| {
            let password = Secret::new(p);
            let length = password.expose().chars().count();
            if length == 0 || length > 256 {
                return Err("The password must be 1 to 256 characters.".into());
            }
            this_is_giedrius_secrets::set(Item::SmtpPassword, &password)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }),
        "forget_smtp_password" => this_is_giedrius_secrets::delete(Item::SmtpPassword)
            .map_err(|e| e.to_string())
            .map(|()| Value::Null),
        "send_test_email" => ok(send_test_email(app)),
        "push_status" => ok(push_status(app)),
        "push_subscribe" => arg::<PushSubscription>(args, "subscription").and_then(|s| {
            app.pusher
                .as_ref()
                .ok_or("Push is not set up on this server.")?;
            push::check_subscription(&s)?;
            service.save_push_subscription(&s)?;
            ok(push_status(app))
        }),
        "push_unsubscribe" => arg::<String>(args, "endpoint").and_then(|e| {
            service.forget_push_subscription(&e)?;
            ok(push_status(app))
        }),
        "push_test" => ok(push_test(app)),
        "brief_status" => ok(brief_status(app, true)),
        "save_brief_settings" => arg::<BriefSettings>(args, "settings").and_then(|s| {
            service.save_brief_settings(s)?;
            ok(brief_status(app, false))
        }),
        "brief_now" => ok(brief_now(app)),
        "set_telegram_token" => arg::<Persona>(args.clone(), "persona").and_then(|p| {
            arg::<String>(args, "token").and_then(|t| ok(set_telegram_token(app, p, t)))
        }),
        "forget_telegram_token" => arg::<Persona>(args, "persona").and_then(|p| {
            this_is_giedrius_secrets::delete(telegram_item(p)).map_err(|e| e.to_string())?;
            ok(brief_status(app, false))
        }),
        "set_giphy_key" => arg::<String>(args, "key").and_then(|k| ok(set_giphy_key(app, k))),
        "forget_giphy_key" => this_is_giedrius_secrets::delete(Item::GiphyApiKey)
            .map_err(|e| e.to_string())
            .and_then(|()| ok(brief_status(app, false))),
        "telegram_test" => arg::<Persona>(args, "persona").and_then(|p| ok(telegram_test(app, p))),
        "brief_preview" => {
            arg::<BriefSettings>(args, "settings").and_then(|s| ok(brief_preview(app, &s)))
        }
        "forecast_model_status" => {
            let available = this_is_giedrius_timesfm::is_complete(&app.model_dir);
            let run = service.forecast_model_status().unwrap_or_default();
            ok(Ok(this_is_giedrius_types::ForecastModelStatus {
                available,
                source: available.then(|| "server".to_owned()),
                download_bytes: FILES.iter().map(|f| f.bytes).sum(),
                downloading: None,
                running: run.running,
                last_run_seconds: run.last_seconds,
                error: run.error,
            }))
        }
        "download_forecast_model" => Err(format!(
            "Copy the model's files to {} on the server and restart it.",
            app.model_dir.display()
        )),
        "update_status" => ok(Ok(this_is_giedrius_types::UpdateStatus {
            current_version: env!("CARGO_PKG_VERSION").into(),
            ..Default::default()
        })),
        "check_for_updates" | "install_update" | "set_release_token" | "forget_release_token" => {
            Err("The server is updated by deploying a new build.".to_owned())
        }
        _ => commands::run(service, &app.assistant, cmd, args)
            .unwrap_or_else(|| Err(format!("unknown command {cmd}"))),
    }
}

/// The app's "Send test": today's email, marked as a test, sent now.
fn send_test_email(app: &App) -> Result<String, String> {
    let service = &app.service;
    let settings = service.email_settings()?;
    let settings = this_is_giedrius_core::spending_email::validate(EmailSettings {
        enabled: true,
        ..settings
    })
    .map_err(|e| e.to_string())?;
    let message = service.spending_email_test(jiff::Timestamp::now(), &settings, &writer(app))?;
    StoredMailer(smtp(app, &settings)).send(&message)?;
    Ok(format!("Test email sent to {}.", settings.recipient))
}

/// The server's VAPID key from the secret store, made on first start.
fn pusher() -> Option<Arc<Pusher<Http>>> {
    let vapid = match this_is_giedrius_secrets::get(Item::VapidKey) {
        Ok(Some(stored)) => Vapid::from_pkcs8(stored.expose()),
        Ok(None) => Vapid::generate().and_then(|(vapid, stored)| {
            this_is_giedrius_secrets::set(Item::VapidKey, &Secret::new(stored))
                .map_err(|e| e.to_string())?;
            Ok(vapid)
        }),
        Err(e) => Err(e.to_string()),
    };
    match vapid.and_then(|v| Ok(Pusher::new(v, Http::new()?))) {
        Ok(p) => Some(Arc::new(p)),
        Err(e) => {
            eprintln!("web push: off ({e})");
            None
        }
    }
}

fn forget_gone(app: &App, s: &PushSubscription) {
    eprintln!(
        "web push: forgetting a device at {}",
        this_is_giedrius_core::push::device_label(&s.endpoint)
    );
    let _ = app.service.forget_push_subscription(&s.endpoint);
}

/// Alerts go to every phone that turned on notifications, and by email when
/// "Email budget and goal alerts" is on. Every evaluation (after a bank
/// sync, after a refresh) records how delivery went.
fn register_alerts(app: &'static App) {
    let mut channels: Vec<Box<dyn this_is_giedrius_core::alerts::Notifier + Send + Sync>> =
        vec![Box::new(EmailAlerts::new(
            move || app.service.email_settings(),
            move |account: &Smtp, message: &Message| {
                let sent = StoredMailer(Smtp {
                    name: app.service.persona_name().into(),
                    ..account.clone()
                })
                .send(message);
                if let Err(e) = &sent {
                    eprintln!("alert email failed: {e}");
                }
                sent
            },
        ))];
    if let Some(pusher) = &app.pusher {
        channels.push(Box::new(PushAlerts::new(
            pusher.clone(),
            move || app.service.push_subscriptions(),
            move |s: &PushSubscription| forget_gone(app, s),
        )));
    }
    app.service.set_alert_notifier(Arc::new(Fanout(channels)));
}

/// The evening overspend summary: to every phone, and by email when "Email
/// budget and goal alerts" is on and today's risk email did not carry it.
fn deliver_summary(app: &App, summary: &DaySummary, now: jiff::Timestamp) -> bool {
    let (title, body) = this_is_giedrius_core::day_summary::push_text(summary);
    let mut sent = false;
    if let Some(pusher) = &app.pusher {
        let devices = app.service.push_subscriptions().unwrap_or_default();
        let message = PushMessage {
            title: title.clone(),
            body,
            url: "/#money".into(),
            tag: "day-summary".into(),
            urgent: false,
        };
        sent |= pusher.push_all(&devices, &message, now.as_second(), &|s| {
            forget_gone(app, s)
        }) == this_is_giedrius_core::alerts::Outcome::Delivered;
    }
    let emailed = app.service.email_settings().and_then(|settings| {
        if !settings.alerts || app.service.risk_email_sent_today(now)? {
            return Ok(false);
        }
        let settings =
            this_is_giedrius_core::spending_email::validate(settings).map_err(|e| e.to_string())?;
        let mut text = this_is_giedrius_core::day_summary::text_lines(summary).join("\n");
        text.push_str(&format!(
            "\n\nOpen your plan: {}\n",
            this_is_giedrius_core::spending_email::PLAN_LINK
        ));
        StoredMailer(smtp(app, &settings)).send(&Message {
            subject: title,
            body: text,
            html_body: None,
        })?;
        Ok(true)
    });
    match emailed {
        Ok(e) => sent |= e,
        Err(e) => eprintln!("day summary email failed: {e}"),
    }
    sent
}

/// The persona's email lines on Mistral; without a key the fixed lines
/// stand in.
fn writer(app: &App) -> MistralWriter {
    MistralWriter {
        client: app.assistant.mistral(WRITE_TIMEOUT).ok(),
        model: chat_model(app),
        name: app.service.persona_name().into(),
    }
}

/// The SMTP account, sending as the persona.
fn smtp(app: &App, settings: &EmailSettings) -> Smtp {
    Smtp {
        name: app.service.persona_name().into(),
        ..Smtp::from_settings(settings)
    }
}

fn chat_model(app: &App) -> String {
    app.service
        .ai_settings()
        .map(|s| s.mistral_model)
        .unwrap_or_else(|_| this_is_giedrius_types::ai::DEFAULT_MISTRAL_MODEL.into())
}

/// The brief's writer and voice (one client; speech gets the longer wait).
fn brief_maker(app: &App) -> MistralBrief {
    MistralBrief {
        client: app.assistant.mistral(SPEAK_TIMEOUT).ok(),
        model: chat_model(app),
    }
}

/// Mistral's voices (the owner's own first); empty without a key.
fn voices(app: &App) -> Vec<VoiceOption> {
    app.assistant
        .mistral(Duration::from_secs(10))
        .ok()
        .and_then(|m| m.attempts(1).voices().ok())
        .unwrap_or_default()
        .into_iter()
        .map(|v| VoiceOption {
            id: v.id,
            slug: v.slug,
            name: v.name,
            languages: v.languages,
            gender: v.gender,
            custom: v.custom,
        })
        .collect()
}

/// The brief to every phone, and on Telegram when that is on.
fn deliver_brief(app: &App, brief: &Brief, now: jiff::Timestamp) -> bool {
    let pushed = push_brief(app, brief, now);
    let sent = match telegram_brief(app, brief) {
        Ok(sent) => sent,
        Err(e) => {
            eprintln!("brief on telegram failed: {e}");
            false
        }
    };
    pushed || sent
}

/// The secret holding `persona`'s bot token.
fn telegram_item(persona: Persona) -> Item {
    match persona {
        Persona::Gisel => Item::TelegramGisel,
        Persona::Rafael => Item::TelegramRafael,
    }
}

/// The persona a brief was spoken by (its stored name).
fn persona_named(name: &str) -> Persona {
    if name == Persona::Rafael.name() {
        Persona::Rafael
    } else {
        Persona::Gisel
    }
}

/// The owner's chat with `bot`: the saved one, else the private chat that
/// last wrote to it (then saved).
fn telegram_chat(app: &App, bot: &Bot<'_, Https>) -> Result<String, String> {
    let saved = app.service.brief_settings()?.telegram_chat;
    if !saved.is_empty() {
        return Ok(saved);
    }
    let found = bot.find_owner()?.ok_or_else(|| {
        format!(
            "Open {} in Telegram and send it any message first, so it knows where to write.",
            bot.username().unwrap_or_else(|_| "the bot".into())
        )
    })?;
    app.service
        .save_telegram_chat(&found.chat, found.first_name.as_deref())?;
    Ok(found.chat)
}

/// `persona`'s bot, when its token is stored.
fn telegram_token(persona: Persona) -> Result<Secret, String> {
    this_is_giedrius_secrets::get(telegram_item(persona))
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("No Telegram bot token for {} yet.", persona.name()))
}

/// The day's brief from the speaking persona's bot: a voice message, or
/// text when there is no audio. `Ok(false)` when Telegram is off.
fn telegram_brief(app: &App, brief: &Brief) -> Result<bool, String> {
    if !app.service.brief_settings()?.telegram {
        return Ok(false);
    }
    let api = app.telegram.as_ref().ok_or("Telegram is not set up.")?;
    let who = if brief.persona.is_empty() {
        app.service.persona_name().to_owned()
    } else {
        brief.persona.clone()
    };
    let token = telegram_token(persona_named(&who))?;
    let bot = Bot { api, token: &token };
    let chat = telegram_chat(app, &bot)?;
    let audio = if brief.has_audio {
        app.service.brief_audio(&brief.date)?
    } else {
        None
    };
    let words = this_is_giedrius_types::notify::plain_script(&brief.script);
    bot.send_brief(&chat, &brief.title, &words, audio)?;
    if let Err(e) = send_gif(app, &bot, &chat, brief) {
        eprintln!("brief gif: {e}");
    }
    Ok(true)
}

/// The reaction GIF after the brief, when it is on, a key is stored and
/// the search finds one. A missing GIF never fails the brief.
fn send_gif(app: &App, bot: &Bot<'_, Https>, chat: &str, brief: &Brief) -> Result<(), String> {
    if !app.service.brief_settings()?.gif || brief.gif.is_empty() {
        return Ok(());
    }
    let Some(key) = this_is_giedrius_secrets::get(Item::GiphyApiKey).map_err(|e| e.to_string())?
    else {
        return Ok(());
    };
    let api = app.giphy.as_ref().ok_or("GIPHY is not set up.")?;
    let seed = jiff::Timestamp::now()
        .subsec_nanosecond()
        .unsigned_abs()
        .into();
    match api.pick(&key, &brief.gif, seed)? {
        Some(url) => bot.send_animation(chat, &url),
        None => Ok(()),
    }
}

/// Store the GIPHY key once a search with it works.
fn set_giphy_key(app: &App, key: String) -> Result<BriefStatus, String> {
    let key = Secret::new(key.trim().to_owned());
    if !giphy::valid_key(key.expose()) {
        return Err("That is not a GIPHY API key: it is letters and digits, from developers.giphy.com → Create an App → API.".into());
    }
    let api = app.giphy.as_ref().ok_or("GIPHY is not set up.")?;
    api.search(&key, "hello")?;
    this_is_giedrius_secrets::set(Item::GiphyApiKey, &key).map_err(|e| e.to_string())?;
    brief_status(app, false)
}

/// Store `persona`'s bot token once Telegram accepts it.
fn set_telegram_token(app: &App, persona: Persona, token: String) -> Result<BriefStatus, String> {
    let token = Secret::new(token.trim().to_owned());
    if !telegram::valid_token(token.expose()) {
        return Err(
            "That is not a bot token: @BotFather gives one like 123456789:AAH… (numbers, a colon, then letters)."
                .into(),
        );
    }
    let api = app.telegram.as_ref().ok_or("Telegram is not set up.")?;
    Bot { api, token: &token }.username()?;
    this_is_giedrius_secrets::set(telegram_item(persona), &token).map_err(|e| e.to_string())?;
    brief_status(app, false)
}

/// "Send a test" on Telegram: a hello from `persona`'s bot.
fn telegram_test(app: &App, persona: Persona) -> Result<String, String> {
    let api = app.telegram.as_ref().ok_or("Telegram is not set up.")?;
    let token = telegram_token(persona)?;
    let bot = Bot { api, token: &token };
    let name = bot.username()?;
    let chat = telegram_chat(app, &bot)?;
    let owner = app.service.brief_settings()?.owner_name;
    let hello = if owner.is_empty() {
        format!("Hola, soy {}.", persona.name())
    } else {
        format!("Hola {}, soy {}.", telegram::escape(&owner), persona.name())
    };
    bot.send_text(
        &chat,
        &format!("{hello} Your morning money brief will come here, no mercy."),
    )?;
    let hi = Brief {
        gif: "hey there wave".into(),
        ..Brief::default()
    };
    if let Err(e) = send_gif(app, &bot, &chat, &hi) {
        return Ok(format!("{name} sent you a test message, but no GIF: {e}"));
    }
    Ok(format!("{name} sent you a test message."))
}

/// The brief to every phone: tapping it opens Overview, where it plays.
fn push_brief(app: &App, brief: &Brief, now: jiff::Timestamp) -> bool {
    let Some(pusher) = &app.pusher else {
        return false;
    };
    let devices = app.service.push_subscriptions().unwrap_or_default();
    let words = this_is_giedrius_types::notify::plain_script(&brief.script);
    let mut body: String = words.chars().take(160).collect();
    if words.chars().count() > 160 {
        body.push('…');
    }
    let who = if brief.persona.is_empty() {
        app.service.persona_name().to_owned()
    } else {
        brief.persona.clone()
    };
    let message = PushMessage {
        title: format!("{who}: {}", brief.title),
        body: if brief.has_audio {
            format!("▶ Tap to hear {who}. {body}")
        } else {
            body
        },
        url: "/?brief=play#money".into(),
        tag: "brief".into(),
        urgent: false,
    };
    pusher.push_all(&devices, &message, now.as_second(), &|s| {
        forget_gone(app, s)
    }) == this_is_giedrius_core::alerts::Outcome::Delivered
}

/// The settings card and player; `voices` also asks Mistral for its
/// preset voices.
fn brief_status(app: &App, voices: bool) -> Result<BriefStatus, String> {
    let voices = if voices {
        self::voices(app)
    } else {
        Vec::new()
    };
    Ok(BriefStatus {
        settings: app.service.brief_settings()?,
        latest: app.service.latest_brief()?,
        voices,
        telegram_gisel: matches!(
            this_is_giedrius_secrets::get(Item::TelegramGisel),
            Ok(Some(_))
        ),
        telegram_rafael: matches!(
            this_is_giedrius_secrets::get(Item::TelegramRafael),
            Ok(Some(_))
        ),
        giphy: matches!(
            this_is_giedrius_secrets::get(Item::GiphyApiKey),
            Ok(Some(_))
        ),
    })
}

/// "Make today's brief now": written, spoken and pushed, outside the
/// schedule.
fn brief_now(app: &App) -> Result<BriefStatus, String> {
    let maker = brief_maker(app);
    let now = jiff::Timestamp::now();
    app.service
        .make_brief(now, &maker, &maker, &|| voices(app), &|b| {
            deliver_brief(app, b, now)
        })?;
    brief_status(app, false)
}

/// "Preview" in the settings card: today's brief from the form as it
/// stands (unsaved), with its audio inline; nothing is saved or sent.
fn brief_preview(app: &App, settings: &BriefSettings) -> Result<BriefPreview, String> {
    let maker = brief_maker(app);
    let (brief, audio) =
        app.service
            .preview_brief(jiff::Timestamp::now(), settings, &maker, &maker, &|| {
                voices(app)
            })?;
    Ok(BriefPreview {
        brief,
        audio: audio.map(|a| base64::engine::general_purpose::STANDARD.encode(a)),
    })
}

fn push_status(app: &App) -> Result<PushStatus, String> {
    Ok(PushStatus {
        public_key: app.pusher.as_ref().map(|p| p.public_key()),
        devices: app
            .service
            .push_subscriptions()?
            .iter()
            .map(|s| this_is_giedrius_core::push::device_label(&s.endpoint))
            .collect(),
    })
}

/// The card's "Send a test": one notification to every device.
fn push_test(app: &App) -> Result<String, String> {
    let pusher = app
        .pusher
        .as_ref()
        .ok_or("Push is not set up on this server.")?;
    let devices = app.service.push_subscriptions()?;
    if devices.is_empty() {
        return Err("Turn on notifications on a phone first.".into());
    }
    let (title, body) = this_is_giedrius_core::rafael::test_message();
    let message = PushMessage {
        title,
        body,
        url: "/".into(),
        tag: "test".into(),
        urgent: true,
    };
    let outcome = pusher.push_all(
        &devices,
        &message,
        jiff::Timestamp::now().as_second(),
        &|s| forget_gone(app, s),
    );
    match outcome {
        this_is_giedrius_core::alerts::Outcome::Delivered => Ok("Test notification sent.".into()),
        _ => Err("The push service did not take the test notification.".into()),
    }
}

/// "You have been 3 days off the gym. Do you want to go today?": to every
/// phone with notifications on, at most once a day (Move → Plan).
fn gym_reminder(app: &App) -> Result<(), String> {
    let (Some(moves), Some(pusher)) = (&app.moves, &app.pusher) else {
        return Ok(());
    };
    let now = jiff::Timestamp::now();
    let Some((title, body)) = moves.reminder_due(now)? else {
        return Ok(());
    };
    let devices = app.service.push_subscriptions()?;
    if devices.is_empty() {
        return Ok(());
    }
    let message = PushMessage {
        title,
        body,
        url: "/#move".into(),
        tag: "gym-reminder".into(),
        urgent: false,
    };
    let outcome = pusher.push_all(&devices, &message, now.as_second(), &|s| {
        forget_gone(app, s)
    });
    if outcome == this_is_giedrius_core::alerts::Outcome::Delivered {
        moves.reminder_sent(now)?;
        eprintln!("gym reminder sent");
    }
    Ok(())
}

/// Give the service the forecast model when its weights are on the server.
fn install_model(app: &'static App) {
    if !this_is_giedrius_timesfm::is_complete(&app.model_dir) {
        eprintln!(
            "forecast model: none at {}; simple forecasts only",
            app.model_dir.display()
        );
        return;
    }
    let dir = app.model_dir.clone();
    app.service.set_forecast_model(Some(ForecastModel {
        name: NAME.into(),
        supports_covariates: true,
        load: Box::new(move || {
            TimesFm::load(&dir)
                .map(|m| Box::new(m) as Box<dyn SeriesForecaster + Send>)
                .map_err(|e| e.to_string())
        }),
        on_done: Box::new(move |ready| {
            let seconds = app
                .service
                .forecast_model_status()
                .and_then(|s| s.last_seconds)
                .unwrap_or_default();
            eprintln!(
                "forecast model run {} in {seconds:.1}s",
                if ready { "ok" } else { "failed" }
            );
        }),
    }));
}

/// What the app does while its window is open, for as long as the server runs.
fn schedule(app: &'static App) {
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            let results = app.syncer.sync_due(&app.service);
            for r in &results {
                eprintln!("scheduled sync {} {:?}", r.bank, r.status);
            }
            if results.iter().any(|r| r.created.is_some_and(|n| n > 0)) {
                app.assistant.wake();
            }
            if !results.is_empty() {
                // Due alerts go out by email when the owner turned that on.
                let _ = app.service.evaluate_alerts_now();
            }
            std::thread::sleep(BANK_EVERY);
        }
    });
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            let outcome = app.service.email_settings().and_then(|settings| {
                let mailer = StoredMailer(smtp(app, &settings));
                app.service
                    .run_spending_email(jiff::Timestamp::now(), &writer(app), &mailer)
            });
            if let Err(e) = outcome {
                eprintln!("spending email failed: {e}");
            }
            let now = jiff::Timestamp::now();
            match app
                .service
                .run_day_summary(now, &|summary| deliver_summary(app, summary, now))
            {
                Ok(true) => eprintln!("day summary sent"),
                Ok(false) => {}
                Err(e) => eprintln!("day summary failed: {e}"),
            }
            let maker = brief_maker(app);
            match app
                .service
                .run_brief(now, &maker, &maker, &|| voices(app), &|b| {
                    deliver_brief(app, b, now)
                }) {
                Ok(true) => eprintln!("brief made"),
                Ok(false) => {}
                Err(e) => eprintln!("brief failed: {e}"),
            }
            std::thread::sleep(EMAIL_EVERY);
        }
    });
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            if let Err(e) = gym_reminder(app) {
                eprintln!("gym reminder failed: {e}");
            }
            std::thread::sleep(REMINDER_EVERY);
        }
    });
    std::thread::spawn(move || {
        app.assistant.wait(FIRST);
        loop {
            match app.assistant.tick(&app.service) {
                Ok(Some(run)) => eprintln!(
                    "ai pass suggested={} applied={} {}ms {}",
                    run.suggested,
                    run.applied,
                    run.millis,
                    if run.error.is_some() { "failed" } else { "ok" }
                ),
                Ok(None) => {}
                Err(_) => eprintln!("ai pass failed"),
            }
            app.assistant.wait(AI_EVERY);
        }
    });
}
