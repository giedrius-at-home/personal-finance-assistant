//! The phone's Health Connect export: a ZIP holding one SQLite database
//! (Health Connect → Manage data → Export), where the Samsung watch's data
//! ends up through Samsung Health.
//!
//! Android does not document the database's tables, so nothing here assumes
//! them: each kind is read only when its table and columns are present, and
//! the report says which were found and which were not.

use std::collections::BTreeMap;
use std::io::{Cursor, Read as _};
use std::path::Path;

use jiff::tz::TimeZone;
use move_types::{ImportReport, WatchDay, WatchSession};
use rusqlite::{Connection, OpenFlags};

/// The database inside the ZIP may be this large.
const MAX_DATABASE: u64 = 1 << 30;

#[derive(Debug, Default)]
pub struct Read {
    pub days: Vec<WatchDay>,
    /// By start time (milliseconds), which tells sessions apart.
    pub sessions: Vec<(i64, WatchSession)>,
    /// (date, kg), the last weight of each day.
    pub weights: Vec<(String, f64)>,
    pub report: ImportReport,
}

fn failed(e: impl std::fmt::Display) -> String {
    format!("The export could not be read ({e}).")
}

/// Read an export (`upload`: the ZIP or the bare database). The database
/// is unpacked into `scratch` and removed again.
pub fn read(upload: &[u8], scratch: &Path, zone: &TimeZone) -> Result<Read, String> {
    let database: Vec<u8>;
    let bytes = if upload.starts_with(b"SQLite format 3\0") {
        upload
    } else if upload.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(Cursor::new(upload)).map_err(failed)?;
        let name = archive
            .file_names()
            .filter_map(Result::ok)
            .find(|n| n.ends_with(".db") || n.ends_with(".sqlite"))
            .map(|n| n.into_owned())
            .ok_or("The ZIP holds no Health Connect database.")?;
        let file = archive.by_name(&name).map_err(failed)?;
        let mut out = Vec::new();
        file.take(MAX_DATABASE + 1)
            .read_to_end(&mut out)
            .map_err(failed)?;
        if out.len() as u64 > MAX_DATABASE {
            return Err("The export is too large.".into());
        }
        if !out.starts_with(b"SQLite format 3\0") {
            return Err("The file in the ZIP is not a Health Connect database.".into());
        }
        database = out;
        &database
    } else {
        return Err("Upload the Health Connect export: the ZIP file the phone made.".into());
    };
    std::fs::create_dir_all(scratch).map_err(failed)?;
    let path = scratch.join(format!("health-import-{}.db", std::process::id()));
    std::fs::write(&path, bytes).map_err(failed)?;
    let result = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(failed)
        .and_then(|conn| read_database(&conn, zone));
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    result
}

fn columns(conn: &Connection, table: &str) -> Vec<String> {
    let Ok(mut statement) = conn.prepare("SELECT name FROM pragma_table_info(?1)") else {
        return Vec::new();
    };
    statement
        .query_map([table], |r| r.get::<_, String>(0))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// The first of `names` the table has.
fn pick<'a>(have: &[String], names: &[&'a str]) -> Option<&'a str> {
    names.iter().copied().find(|n| have.iter().any(|h| h == n))
}

fn date_of(millis: i64, zone: &TimeZone) -> Option<String> {
    let stamp = jiff::Timestamp::from_millisecond(millis).ok()?;
    Some(stamp.to_zoned(zone.clone()).date().to_string())
}

/// Rows of `table` as (time, end time, value, writing app), when it has
/// the columns. `None`: the table or a needed column is missing.
fn rows(
    conn: &Connection,
    table: &str,
    value: &[&str],
    ranged: bool,
) -> Option<Vec<(i64, i64, f64, i64)>> {
    let have = columns(conn, table);
    let start = pick(&have, &["start_time", "time"])?;
    let end = if ranged {
        pick(&have, &["end_time"])?
    } else {
        start
    };
    let value = if value.is_empty() {
        "0"
    } else {
        pick(&have, value)?
    };
    let app = pick(&have, &["app_info_id"]).unwrap_or("0");
    let mut statement = conn
        .prepare(&format!(
            "SELECT {start}, {end}, {value}, {app} FROM {table} WHERE {start} IS NOT NULL"
        ))
        .ok()?;
    let found = statement
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                r.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            ))
        })
        .ok()?
        .flatten()
        .collect();
    Some(found)
}

/// Sum per day and writing app, then the largest app's total per day: the
/// phone and the watch both count steps, and adding them would double them.
fn per_day(
    found: &[(i64, i64, f64, i64)],
    zone: &TimeZone,
    amount: impl Fn(&(i64, i64, f64, i64)) -> f64,
    at_end: bool,
) -> BTreeMap<String, f64> {
    let mut by_app: BTreeMap<(String, i64), f64> = BTreeMap::new();
    for row in found {
        let when = if at_end { row.1 } else { row.0 };
        if let Some(date) = date_of(when, zone) {
            *by_app.entry((date, row.3)).or_default() += amount(row);
        }
    }
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for ((date, _), total) in by_app {
        let best = out.entry(date).or_default();
        *best = best.max(total);
    }
    out
}

fn day<'a>(days: &'a mut BTreeMap<String, WatchDay>, date: &str) -> &'a mut WatchDay {
    days.entry(date.to_owned()).or_insert_with(|| WatchDay {
        date: date.to_owned(),
        ..WatchDay::default()
    })
}

fn read_database(conn: &Connection, zone: &TimeZone) -> Result<Read, String> {
    let mut read = Read::default();
    let mut days: BTreeMap<String, WatchDay> = BTreeMap::new();
    let mut note = |found: bool, what: &str| {
        if found {
            read.report.read.push(what.to_owned());
        } else {
            read.report.missing.push(what.to_owned());
        }
    };

    let steps = rows(conn, "steps_record_table", &["count"], true);
    note(steps.is_some(), "Steps");
    for (date, total) in per_day(&steps.unwrap_or_default(), zone, |r| r.2, false) {
        day(&mut days, &date).steps = Some(total.round() as u32);
    }

    // Energy is stored in calories; the app shows kilocalories.
    let energy = rows(
        conn,
        "active_calories_burned_record_table",
        &["energy"],
        true,
    );
    note(energy.is_some(), "Active calories");
    for (date, total) in per_day(&energy.unwrap_or_default(), zone, |r| r.2 / 1000.0, false) {
        day(&mut days, &date).active_kcal = Some(total.round());
    }

    // A night counts for the day it ends on.
    let sleep = rows(conn, "sleep_session_record_table", &[], true);
    note(sleep.is_some(), "Sleep");
    let minutes = |r: &(i64, i64, f64, i64)| ((r.1 - r.0).max(0) as f64) / 60_000.0;
    for (date, total) in per_day(&sleep.unwrap_or_default(), zone, minutes, true) {
        day(&mut days, &date).sleep_minutes = Some(total.round() as u32);
    }

    let resting = rows(
        conn,
        "resting_heart_rate_record_table",
        &["beats_per_minute"],
        false,
    );
    note(resting.is_some(), "Resting heart rate");
    let mut beats: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for row in resting.unwrap_or_default() {
        if let Some(date) = date_of(row.0, zone) {
            let entry = beats.entry(date).or_default();
            entry.0 += row.2;
            entry.1 += 1.0;
        }
    }
    for (date, (sum, count)) in beats {
        day(&mut days, &date).resting_hr = Some((sum / count).round() as u32);
    }

    let sessions = session_rows(conn);
    note(sessions.is_some(), "Exercise sessions");
    for (start, end, kind) in sessions.unwrap_or_default() {
        if let Some(date) = date_of(start, zone) {
            read.sessions.push((
                start,
                WatchSession {
                    date,
                    kind,
                    minutes: ((end - start).max(0) / 60_000) as u32,
                },
            ));
        }
    }

    // Mass is stored in grams.
    let weights = rows(conn, "weight_record_table", &["weight"], false);
    note(weights.is_some(), "Weight");
    let mut by_day: BTreeMap<String, (i64, f64)> = BTreeMap::new();
    for row in weights.unwrap_or_default() {
        let kg = if row.2 > 1000.0 {
            row.2 / 1000.0
        } else {
            row.2
        };
        if let Some(date) = date_of(row.0, zone).filter(|_| (20.0..=400.0).contains(&kg)) {
            let entry = by_day.entry(date).or_insert((row.0, kg));
            if row.0 >= entry.0 {
                *entry = (row.0, kg);
            }
        }
    }
    read.weights = by_day
        .into_iter()
        .map(|(d, (_, kg))| (d, (kg * 10.0).round() / 10.0))
        .collect();

    read.days = days.into_values().collect();
    read.report.days = read.days.len() as u32;
    read.report.sessions = read.sessions.len() as u32;
    read.report.weights = read.weights.len() as u32;
    if read.report.read.is_empty() {
        return Err(
            "That database has none of the Health Connect tables this import knows.".into(),
        );
    }
    Ok(read)
}

/// (start, end, name): the session's own title, or its numbered type.
fn session_rows(conn: &Connection) -> Option<Vec<(i64, i64, String)>> {
    let table = "exercise_session_record_table";
    let have = columns(conn, table);
    pick(&have, &["start_time"])?;
    pick(&have, &["end_time"])?;
    let title = pick(&have, &["title"]).unwrap_or("NULL");
    let kind = pick(&have, &["exercise_type"]).unwrap_or("NULL");
    let mut statement = conn
        .prepare(&format!(
            "SELECT start_time, end_time, {title}, {kind} FROM {table} WHERE start_time IS NOT NULL"
        ))
        .ok()?;
    let found = statement
        .query_map([], |r| {
            let title = r.get::<_, Option<String>>(2)?.unwrap_or_default();
            let kind = r.get::<_, Option<i64>>(3)?;
            let name = match (title.trim(), kind) {
                ("", Some(kind)) => format!("Exercise (type {kind})"),
                ("", None) => "Exercise".to_owned(),
                (title, _) => title.to_owned(),
            };
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                name,
            ))
        })
        .ok()?
        .flatten()
        .collect();
    Some(found)
}
