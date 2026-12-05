//! Move's commands by name (all start with `move_`), with their arguments
//! as the UI sends them, for the server and the devserver. Reading a scan
//! sheet needs Mistral and is the server's own.

use move_core::Service;
use serde_json::Value;

use crate::commands::{arg, ok};

/// Run `cmd`; `None` when it is not one of these.
pub fn run(service: &Service, cmd: &str, args: Value) -> Option<Result<Value, String>> {
    let text = |name: &str| arg::<String>(args.clone(), name);
    Some(match cmd {
        "move_today" => text("date").and_then(|d| ok(service.today(&d))),
        "move_settings" => ok(service.settings()),
        "move_save_settings" => arg(args, "settings").and_then(|s| ok(service.save_settings(s))),
        "move_workouts" => ok(service.workouts(120)),
        "move_save_exercise" => arg(args, "draft").and_then(|d| ok(service.save_exercise(d))),
        "move_delete_exercise" => text("id").and_then(|id| ok(service.delete_exercise(&id))),
        "move_save_workout" => text("date")
            .and_then(|date| ok(service.save_workout(&date, &text("title")?, &text("note")?))),
        "move_delete_workout" => text("id").and_then(|id| ok(service.delete_workout(&id))),
        "move_exercises" => ok(service.known_exercises()),
        "move_exercise_history" => {
            text("name").and_then(|name| ok(service.exercise_history(&name)))
        }
        "move_food_day" => text("date").and_then(|d| ok(service.food_day(&d))),
        "move_save_food" => arg(args, "food").and_then(|f| ok(service.save_food(f))),
        "move_delete_food" => text("id").and_then(|id| ok(service.delete_food(&id))),
        "move_body" => ok(service.body()),
        "move_save_measurements" => {
            arg(args, "draft").and_then(|d| ok(service.save_measurements(d)))
        }
        "move_delete_measurement" => text("id").and_then(|id| ok(service.delete_measurement(&id))),
        "move_add_photo" => text("date").and_then(|date| {
            let picture = arg(args.clone(), "picture")?;
            ok(service.add_photo(&date, &text("pose")?, &picture))
        }),
        "move_photo" => text("id").and_then(|id| ok(service.photo(&id))),
        "move_delete_photo" => text("id").and_then(|id| ok(service.delete_photo(&id))),
        "move_save_scan" => arg(args.clone(), "scan").and_then(|scan| {
            let sheet: Option<move_types::Picture> = arg(args, "sheet")?;
            ok(service.save_scan(scan, sheet.as_ref()))
        }),
        "move_delete_scan" => text("id").and_then(|id| ok(service.delete_scan(&id))),
        "move_watch" => ok(service.watch(60)),
        _ => return None,
    })
}

/// Where Move keeps its data: `MOVE_DB`, or `move.sqlite3` in the
/// application's data folder.
pub fn db_path() -> Result<std::path::PathBuf, String> {
    match std::env::var_os("MOVE_DB") {
        Some(path) => Ok(path.into()),
        None => this_is_giedrius_storage::data_dir()
            .map(|dir| dir.join("move.sqlite3"))
            .map_err(|e| e.to_string()),
    }
}
