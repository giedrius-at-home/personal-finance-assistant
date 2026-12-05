//! Move: the owner's gym, food and body log.
//!
//! Its own SQLite file (`move.sqlite3`) next to the ledger, with pictures as
//! files in `move-photos/` beside it. Every method answers the short error
//! text the UI shows.

pub mod food;
pub mod health;
pub mod scan;
pub mod session;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use base64::Engine;
use jiff::civil::Date;
use jiff::{ToSpan, Unit};
use move_types::{
    Body, Exercise, ExerciseDay, ExerciseDraft, FOOD_KINDS, Food, FoodDay, FoodHistoryDay,
    FoodTrend, KINDS, KnownExercise, Load, Measurement, MeasurementsDraft, Photo, Picture, Scan,
    SessionAnswers, Set, Settings, Today, Watch, WatchDay, WatchSession, Week, Workout,
};
use rusqlite::{Connection, OptionalExtension, params};

/// A picture may be this large once decoded.
pub const MAX_PICTURE: usize = 6 << 20;
const MAX_TEXT: usize = 200;
const MAX_SETS: usize = 30;

type Res<T> = Result<T, String>;

fn db<T>(result: rusqlite::Result<T>) -> Res<T> {
    result.map_err(|e| format!("The Move data could not be read or written ({e})."))
}

/// `date` as a calendar date, or the message for a bad one.
pub fn day(date: &str) -> Res<Date> {
    date.parse::<Date>()
        .map_err(|_| "Enter the date as YYYY-MM-DD.".to_owned())
}

fn text(value: &str, what: &str) -> Res<String> {
    let value = value.trim();
    if value.chars().count() > MAX_TEXT {
        return Err(format!("{what} is too long (200 characters at most)."));
    }
    Ok(value.to_owned())
}

fn named(value: &str, what: &str) -> Res<String> {
    let value = text(value, what)?;
    if value.is_empty() {
        return Err(format!("Enter {}.", what.to_lowercase()));
    }
    Ok(value)
}

fn amount(value: Option<f64>, what: &str, max: f64) -> Res<Option<f64>> {
    match value {
        Some(v) if !v.is_finite() || v < 0.0 || v > max => {
            Err(format!("{what} must be between 0 and {max}."))
        }
        other => Ok(other),
    }
}

fn row_id(id: &str) -> Res<i64> {
    id.parse()
        .map_err(|_| "That entry no longer exists.".to_owned())
}

/// The Monday of `date`'s week.
fn monday(date: Date) -> Date {
    let back = i64::from(date.weekday().to_monday_zero_offset());
    date.saturating_sub(back.days())
}

fn days_between(from: Date, to: Date) -> i64 {
    from.until((Unit::Day, to))
        .map(|s| i64::from(s.get_days()))
        .unwrap_or(0)
}

#[derive(Debug)]
pub struct Service {
    conn: Mutex<Connection>,
    photos: PathBuf,
}

impl Service {
    /// Open (and create) the Move data at `path`; pictures go beside it.
    pub fn open(path: &Path) -> Res<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("No Move data folder: {e}"))?;
        }
        let conn = db(Connection::open(path))?;
        db(conn.pragma_update(None, "journal_mode", "WAL"))?;
        db(conn.pragma_update(None, "foreign_keys", true))?;
        let version: i64 = db(conn.query_row("PRAGMA user_version", [], |r| r.get(0)))?;
        if version < 1 {
            db(conn.execute_batch(&format!(
                "BEGIN; {} PRAGMA user_version = 1; COMMIT;",
                include_str!("schema.sql")
            )))?;
        }
        if version < 2 {
            // The kinds of food in an entry (a JSON array of keys; NULL
            // until sorted). The calorie and macro columns of version 1
            // stay, unused.
            db(conn.execute_batch(
                "BEGIN; ALTER TABLE foods ADD COLUMN kinds TEXT; PRAGMA user_version = 2; COMMIT;",
            ))?;
        }
        let photos = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("move-photos");
        Ok(Self {
            conn: Mutex::new(conn),
            photos,
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- settings -------------------------------------------------------

    fn kv(conn: &Connection, key: &str) -> Res<Option<String>> {
        db(conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional())
    }

    fn set_kv(conn: &Connection, key: &str, value: &str) -> Res<()> {
        db(conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        ))
        .map(|_| ())
    }

    fn settings_in(conn: &Connection) -> Res<Settings> {
        Ok(Self::kv(conn, "settings")?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }

    pub fn settings(&self) -> Res<Settings> {
        Self::settings_in(&self.conn())
    }

    pub fn save_settings(&self, mut settings: Settings) -> Res<Settings> {
        settings.timezone = settings.timezone.trim().to_owned();
        jiff::tz::TimeZone::get(&settings.timezone)
            .map_err(|_| "That time zone is not known (for example Europe/Amsterdam).")?;
        if !(1..=14).contains(&settings.sessions_per_week) {
            return Err("Plan 1 to 14 sessions a week.".into());
        }
        settings.gym_days.retain(|d| (1..=7).contains(d));
        settings.gym_days.sort_unstable();
        settings.gym_days.dedup();
        settings.drinks_limit = amount(settings.drinks_limit, "The drinks limit", 200.0)?;
        if !(1..=60).contains(&settings.reminder_after_days) {
            return Err("Remind after 1 to 60 days.".into());
        }
        if settings.reminder_hour > 23 {
            return Err("The reminder hour is 0 to 23.".into());
        }
        settings.scan_model = named(&settings.scan_model, "The scan model")?;
        settings.text_model = named(&settings.text_model, "The text model")?;
        let stored = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
        Self::set_kv(&self.conn(), "settings", &stored)?;
        Ok(settings)
    }

    // ---- gym ------------------------------------------------------------

    fn checked_exercise(mut exercise: Exercise) -> Res<Exercise> {
        exercise.name = named(&exercise.name, "The exercise")?;
        exercise.note = text(&exercise.note, "The note")?;
        if exercise.sets.is_empty() || exercise.sets.len() > MAX_SETS {
            return Err("Add 1 to 30 sets.".into());
        }
        for set in &mut exercise.sets {
            if set.reps == 0 || set.reps > 1000 {
                return Err("Each set needs 1 to 1000 repetitions.".into());
            }
            if exercise.load == Load::Body {
                set.kg = 0.0;
            }
            if !set.kg.is_finite() || set.kg < 0.0 || set.kg > 1000.0 {
                return Err("The weight must be between 0 and 1000 kg.".into());
            }
        }
        Ok(exercise)
    }

    fn exercises_of(conn: &Connection, workout: i64) -> Res<Vec<Exercise>> {
        let mut statement = db(conn.prepare(
            "SELECT id, name, load, sets, note FROM exercises
             WHERE workout_id = ?1 ORDER BY position, id",
        ))?;
        let rows = db(statement.query_map([workout], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        }))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, load, sets, note) = db(row)?;
            out.push(Exercise {
                id: id.to_string(),
                name,
                load: Load::from_id(&load).unwrap_or_default(),
                sets: serde_json::from_str(&sets).unwrap_or_default(),
                note,
            });
        }
        Ok(out)
    }

    fn workouts_where(
        conn: &Connection,
        clause: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Res<Vec<Workout>> {
        let mut statement = db(conn.prepare(&format!(
            "SELECT id, date, title, note FROM workouts {clause}"
        )))?;
        let rows = db(statement.query_map(args, |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        }))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, date, title, note) = db(row)?;
            out.push(Workout {
                id: id.to_string(),
                date,
                title,
                note,
                exercises: Self::exercises_of(conn, id)?,
            });
        }
        Ok(out)
    }

    /// The latest workouts, newest first.
    pub fn workouts(&self, limit: u32) -> Res<Vec<Workout>> {
        Self::workouts_where(
            &self.conn(),
            "ORDER BY date DESC LIMIT ?1",
            &[&limit.clamp(1, 500)],
        )
    }

    /// Add an exercise to the day's workout, or save a changed one.
    pub fn save_exercise(&self, draft: ExerciseDraft) -> Res<Workout> {
        let date = day(&draft.date)?.to_string();
        let exercise = Self::checked_exercise(draft.exercise)?;
        let sets = serde_json::to_string(&exercise.sets).map_err(|e| e.to_string())?;
        let mut conn = self.conn();
        let tx = db(conn.transaction())?;
        let workout = if exercise.id.is_empty() {
            db(tx.execute(
                "INSERT INTO workouts (date) VALUES (?1) ON CONFLICT (date) DO NOTHING",
                [&date],
            ))?;
            let workout: i64 = db(tx.query_row(
                "SELECT id FROM workouts WHERE date = ?1",
                [&date],
                |r| r.get(0),
            ))?;
            db(tx.execute(
                "INSERT INTO exercises (workout_id, position, name, load, sets, note)
                 VALUES (?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM exercises WHERE workout_id = ?1), ?2, ?3, ?4, ?5)",
                params![workout, exercise.name, exercise.load.id(), sets, exercise.note],
            ))?;
            workout
        } else {
            let id = row_id(&exercise.id)?;
            let workout: Option<i64> = db(tx
                .query_row(
                    "SELECT workout_id FROM exercises WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional())?;
            let workout = workout.ok_or("That exercise no longer exists.")?;
            db(tx.execute(
                "UPDATE exercises SET name = ?2, load = ?3, sets = ?4, note = ?5 WHERE id = ?1",
                params![id, exercise.name, exercise.load.id(), sets, exercise.note],
            ))?;
            workout
        };
        let saved = Self::workouts_where(&tx, "WHERE id = ?1", &[&workout])?;
        db(tx.commit())?;
        saved
            .into_iter()
            .next()
            .ok_or_else(|| "The workout was not saved.".into())
    }

    /// Remove an exercise; a workout left without any goes too.
    pub fn delete_exercise(&self, id: &str) -> Res<()> {
        let id = row_id(id)?;
        let mut conn = self.conn();
        let tx = db(conn.transaction())?;
        let workout: Option<i64> = db(tx
            .query_row(
                "SELECT workout_id FROM exercises WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional())?;
        db(tx.execute("DELETE FROM exercises WHERE id = ?1", [id]))?;
        if let Some(workout) = workout {
            db(tx.execute(
                "DELETE FROM workouts WHERE id = ?1 AND title = '' AND note = ''
                 AND NOT EXISTS (SELECT 1 FROM exercises WHERE workout_id = ?1)",
                [workout],
            ))?;
        }
        db(tx.commit())
    }

    /// Name the day's workout or note how it went. A day without exercises
    /// still counts as a gym visit once it has a title or a note.
    pub fn save_workout(&self, date: &str, title: &str, note: &str) -> Res<Workout> {
        let date = day(date)?.to_string();
        let (title, note) = (text(title, "The title")?, text(note, "The note")?);
        let conn = self.conn();
        db(conn.execute(
            "INSERT INTO workouts (date, title, note) VALUES (?1, ?2, ?3)
             ON CONFLICT (date) DO UPDATE SET title = excluded.title, note = excluded.note",
            [&date, &title, &note],
        ))?;
        Self::workouts_where(&conn, "WHERE date = ?1", &[&date])?
            .into_iter()
            .next()
            .ok_or_else(|| "The workout was not saved.".into())
    }

    /// Log a session from the owner's answers: `ask(model, prompt)` has
    /// the model read what was done into exercises, which are added to the
    /// day's workout; the kind names it, and how it went (with anything
    /// that has no sets) joins its note. Nothing is saved unless all of it
    /// can be.
    pub fn log_session(
        &self,
        answers: &SessionAnswers,
        ask: impl FnOnce(&str, &str) -> Res<String>,
    ) -> Res<Workout> {
        let date = day(&answers.date)?.to_string();
        let kind = text(&answers.kind, "The kind of session")?;
        let went = text(&answers.went, "How it went")?;
        let did = answers.did.trim();
        if did.chars().count() > session::MAX_DID {
            return Err("What you did is too long (2000 characters at most).".into());
        }
        let reading = if did.is_empty() {
            if kind.is_empty() && went.is_empty() {
                return Err("Say what you did.".into());
            }
            session::Reading::default()
        } else {
            let known = self.known_exercises()?;
            let answer = ask(&self.settings()?.text_model, &session::prompt(did, &known))?;
            session::parse(&answer, &known)?
        };
        let exercises = reading
            .exercises
            .into_iter()
            .map(Self::checked_exercise)
            .collect::<Res<Vec<_>>>()?;
        for exercise in exercises {
            self.save_exercise(ExerciseDraft {
                date: date.clone(),
                exercise,
            })?;
        }
        let before = Self::workouts_where(&self.conn(), "WHERE date = ?1", &[&date])?
            .into_iter()
            .next()
            .unwrap_or_default();
        let note: String = [before.note.as_str(), went.as_str(), reading.other.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("; ")
            .chars()
            .take(MAX_TEXT)
            .collect();
        let title = if kind.is_empty() {
            &before.title
        } else {
            &kind
        };
        self.save_workout(&date, title, &note)
    }

    pub fn delete_workout(&self, id: &str) -> Res<()> {
        db(self
            .conn()
            .execute("DELETE FROM workouts WHERE id = ?1", [row_id(id)?]))
        .map(|_| ())
    }

    /// Every exercise done before, most often first, with the last sets.
    pub fn known_exercises(&self) -> Res<Vec<KnownExercise>> {
        let conn = self.conn();
        let mut statement = db(conn.prepare(
            "SELECT e.name, e.load, e.sets, w.date FROM exercises e
             JOIN workouts w ON w.id = e.workout_id ORDER BY w.date DESC, e.id DESC",
        ))?;
        let rows = db(statement.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        }))?;
        let mut known: Vec<KnownExercise> = Vec::new();
        for row in rows {
            let (name, load, sets, date) = db(row)?;
            match known
                .iter_mut()
                .find(|k| k.name.eq_ignore_ascii_case(&name))
            {
                Some(k) => k.times += 1,
                None => known.push(KnownExercise {
                    name,
                    load: Load::from_id(&load).unwrap_or_default(),
                    last_date: date,
                    last_sets: serde_json::from_str(&sets).unwrap_or_default(),
                    times: 1,
                }),
            }
        }
        known.sort_by(|a, b| b.times.cmp(&a.times).then(b.last_date.cmp(&a.last_date)));
        Ok(known)
    }

    /// Each day `name` was done, oldest first.
    pub fn exercise_history(&self, name: &str) -> Res<Vec<ExerciseDay>> {
        let conn = self.conn();
        let mut statement = db(conn.prepare(
            "SELECT w.date, e.load, e.sets FROM exercises e
             JOIN workouts w ON w.id = e.workout_id
             WHERE e.name = ?1 COLLATE NOCASE ORDER BY w.date, e.id",
        ))?;
        let rows = db(statement.query_map([name.trim()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }))?;
        let mut out = Vec::new();
        for row in rows {
            let (date, load, sets) = db(row)?;
            let load = Load::from_id(&load).unwrap_or_default();
            let sets: Vec<Set> = serde_json::from_str(&sets).unwrap_or_default();
            let kgs = sets.iter().map(|s| s.kg);
            // With help, the best set is the one with the least of it.
            let best_kg = match load {
                Load::Assist => kgs.fold(f64::INFINITY, f64::min),
                _ => kgs.fold(0.0, f64::max),
            };
            out.push(ExerciseDay {
                date,
                load,
                reps: sets.iter().map(|s| s.reps).sum(),
                best_kg: if best_kg.is_finite() { best_kg } else { 0.0 },
                sets,
            });
        }
        Ok(out)
    }

    fn gym_dates(conn: &Connection) -> Res<Vec<Date>> {
        let mut statement = db(conn.prepare("SELECT date FROM workouts ORDER BY date"))?;
        let rows = db(statement.query_map([], |r| r.get::<_, String>(0)))?;
        let mut out = Vec::new();
        for row in rows {
            if let Ok(date) = db(row)?.parse() {
                out.push(date);
            }
        }
        Ok(out)
    }

    // ---- food -----------------------------------------------------------

    const FOOD_COLUMNS: &'static str = "id, date, meal, name, drinks, kinds";

    fn food_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Food> {
        Ok(Food {
            id: r.get::<_, i64>(0)?.to_string(),
            date: r.get(1)?,
            meal: r.get(2)?,
            name: r.get(3)?,
            drinks: r.get(4)?,
            kinds: r
                .get::<_, Option<String>>(5)?
                .and_then(|k| serde_json::from_str(&k).ok()),
        })
    }

    fn foods_where(
        conn: &Connection,
        clause: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Res<Vec<Food>> {
        let mut statement = db(conn.prepare(&format!(
            "SELECT {} FROM foods {clause}",
            Self::FOOD_COLUMNS
        )))?;
        let rows = db(statement.query_map(args, Self::food_row))?;
        db(rows.collect())
    }

    fn drinks(entries: &[Food]) -> f64 {
        // From 0.0: an empty sum of floats is -0.0, which would show as "-0".
        entries
            .iter()
            .filter_map(|f| f.drinks)
            .fold(0.0, |a, b| a + b)
    }

    /// The kinds among `entries`, in [`FOOD_KINDS`] order.
    fn kinds_of<'a>(entries: impl Iterator<Item = &'a Food> + Clone) -> Vec<String> {
        FOOD_KINDS
            .iter()
            .filter(|(key, _, _)| {
                entries
                    .clone()
                    .any(|f| f.kinds.iter().flatten().any(|k| k == key))
            })
            .map(|(key, _, _)| (*key).to_owned())
            .collect()
    }

    /// Only known kinds, each once, in [`FOOD_KINDS`] order.
    pub fn checked_kinds(kinds: &[String]) -> Vec<String> {
        FOOD_KINDS
            .iter()
            .filter(|(key, _, _)| kinds.iter().any(|k| k == key))
            .map(|(key, _, _)| (*key).to_owned())
            .collect()
    }

    pub fn food_day(&self, date: &str) -> Res<FoodDay> {
        let today = day(date)?;
        let conn = self.conn();
        let entries =
            Self::foods_where(&conn, "WHERE date = ?1 ORDER BY id", &[&today.to_string()])?;
        // The newest entry of each name, to log it again.
        let known = Self::foods_where(
            &conn,
            "WHERE id IN (SELECT MAX(id) FROM foods GROUP BY name COLLATE NOCASE)
             ORDER BY id DESC LIMIT 200",
            &[],
        )?;
        let first = today.saturating_sub(13.days());
        let earlier = first.saturating_sub(14.days());
        let recent = Self::foods_where(
            &conn,
            "WHERE date BETWEEN ?1 AND ?2 ORDER BY date",
            &[&earlier.to_string(), &today.to_string()],
        )?;
        let days = |from: Date| -> Vec<FoodHistoryDay> {
            (0..14)
                .map(|i| {
                    let date = from.saturating_add(i64::from(i).days()).to_string();
                    let of_day = recent.iter().filter(|f| f.date == date);
                    FoodHistoryDay {
                        logged: of_day.clone().next().is_some(),
                        kinds: Self::kinds_of(of_day),
                        date,
                    }
                })
                .collect()
        };
        let (history, before) = (days(first), days(earlier));
        let on = |days: &[FoodHistoryDay], key: &str| {
            days.iter()
                .filter(|d| d.kinds.iter().any(|k| k == key))
                .count() as u32
        };
        let trends = FOOD_KINDS
            .iter()
            .map(|(key, _, _)| FoodTrend {
                kind: (*key).to_owned(),
                days: on(&history, key),
                before: on(&before, key),
            })
            .filter(|t| t.days + t.before > 0)
            .collect();
        let unsorted = db(conn.query_row(
            "SELECT COUNT(*) FROM foods WHERE kinds IS NULL",
            [],
            |r| r.get(0),
        ))?;
        Ok(FoodDay {
            date: today.to_string(),
            drinks: Self::drinks(&entries),
            entries,
            known,
            logged_before: before.iter().filter(|d| d.logged).count() as u32,
            history,
            trends,
            unsorted,
        })
    }

    /// Add what was eaten, or save a changed entry.
    ///
    /// With `kinds` given they are the owner's own. Without, an entry keeps
    /// the kinds it had while its name stays; otherwise it takes those of
    /// the last sorted entry of the same name, or waits to be sorted.
    pub fn save_food(&self, mut food: Food) -> Res<Food> {
        food.date = day(&food.date)?.to_string();
        food.name = named(&food.name, "The food")?;
        food.meal = text(&food.meal, "The meal")?;
        food.drinks = amount(food.drinks, "The drinks", 100.0)?;
        let conn = self.conn();
        let id = (!food.id.is_empty())
            .then(|| row_id(&food.id))
            .transpose()?;
        food.kinds = match food.kinds.take() {
            Some(kinds) => Some(Self::checked_kinds(&kinds)),
            None => {
                let like = Self::foods_where(
                    &conn,
                    "WHERE name = ?1 COLLATE NOCASE AND kinds IS NOT NULL
                     ORDER BY id = ?2 DESC, id DESC LIMIT 1",
                    &[&food.name, &id.unwrap_or(-1)],
                )?
                .pop();
                if let Some(like) = &like
                    && food.id.is_empty()
                    && food.drinks.is_none()
                {
                    food.drinks = like.drinks;
                }
                like.and_then(|l| l.kinds)
            }
        };
        let kinds = food
            .kinds
            .as_ref()
            .map(|k| serde_json::to_string(k).map_err(|e| e.to_string()))
            .transpose()?;
        match id {
            None => {
                db(conn.execute(
                    "INSERT INTO foods (date, meal, name, drinks, kinds)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![food.date, food.meal, food.name, food.drinks, kinds],
                ))?;
                food.id = conn.last_insert_rowid().to_string();
            }
            Some(id) => {
                let changed = db(conn.execute(
                    "UPDATE foods SET date = ?1, meal = ?2, name = ?3, drinks = ?4, kinds = ?5
                     WHERE id = ?6",
                    params![food.date, food.meal, food.name, food.drinks, kinds, id],
                ))?;
                if changed == 0 {
                    return Err("That entry no longer exists.".into());
                }
            }
        }
        Ok(food)
    }

    /// The names of entries not sorted yet, newest first, each once.
    pub fn unsorted_foods(&self, limit: u32) -> Res<Vec<String>> {
        let conn = self.conn();
        let mut statement = db(conn.prepare(
            "SELECT name FROM foods WHERE kinds IS NULL
             GROUP BY name COLLATE NOCASE ORDER BY MAX(id) DESC LIMIT ?1",
        ))?;
        let rows = db(statement.query_map([limit], |r| r.get(0)))?;
        db(rows.collect())
    }

    /// Sort every waiting entry called `name`: its kinds, and the alcohol
    /// in it where the owner gave none. Entries sorted meanwhile are left.
    pub fn sort_food(&self, name: &str, sorted: &food::Sorted) -> Res<()> {
        let kinds = serde_json::to_string(&Self::checked_kinds(&sorted.kinds))
            .map_err(|e| e.to_string())?;
        db(self.conn().execute(
            "UPDATE foods SET kinds = ?1, drinks = COALESCE(drinks, ?2)
             WHERE name = ?3 COLLATE NOCASE AND kinds IS NULL",
            params![kinds, sorted.drinks, name],
        ))
        .map(|_| ())
    }

    /// Sort the entries that wait (the newest [`food::BATCH`] names) with
    /// one call of the model: `ask(model, prompt)` answers its text. How
    /// many names were sorted.
    pub fn sort_waiting_foods(&self, ask: impl FnOnce(&str, &str) -> Res<String>) -> Res<u32> {
        let names = self.unsorted_foods(food::BATCH as u32)?;
        if names.is_empty() {
            return Ok(0);
        }
        let answer = ask(&self.settings()?.text_model, &food::prompt(&names))?;
        let mut done = 0;
        for (name, sorted) in names.iter().zip(food::parse(&answer, names.len())?) {
            if let Some(sorted) = sorted {
                self.sort_food(name, &sorted)?;
                done += 1;
            }
        }
        Ok(done)
    }

    pub fn delete_food(&self, id: &str) -> Res<()> {
        db(self
            .conn()
            .execute("DELETE FROM foods WHERE id = ?1", [row_id(id)?]))
        .map(|_| ())
    }

    // ---- body -----------------------------------------------------------

    fn measurements_in(conn: &Connection) -> Res<Vec<Measurement>> {
        let mut statement = db(conn.prepare(
            "SELECT id, date, kind, value, unit, source FROM measurements ORDER BY date DESC, id DESC",
        ))?;
        let rows = db(statement.query_map([], |r| {
            Ok(Measurement {
                id: r.get::<_, i64>(0)?.to_string(),
                date: r.get(1)?,
                kind: r.get(2)?,
                value: r.get(3)?,
                unit: r.get(4)?,
                source: r.get(5)?,
            })
        }))?;
        db(rows.collect())
    }

    /// `manual` replaces whatever the day has; a scan or the watch only
    /// fills a day (and kind) the owner has not measured by hand.
    fn put_measurement(
        conn: &Connection,
        date: &str,
        kind: &str,
        unit: &str,
        value: f64,
        source: &str,
    ) -> Res<()> {
        let sql = if source == "manual" {
            "INSERT INTO measurements (date, kind, value, unit, source) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (date, kind) DO UPDATE SET value = excluded.value, unit = excluded.unit, source = excluded.source"
        } else {
            "INSERT INTO measurements (date, kind, value, unit, source) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (date, kind) DO UPDATE SET value = excluded.value, unit = excluded.unit, source = excluded.source
             WHERE measurements.source <> 'manual'"
        };
        db(conn.execute(sql, params![date, kind, value, unit, source])).map(|_| ())
    }

    pub fn body(&self) -> Res<Body> {
        let conn = self.conn();
        let measurements = Self::measurements_in(&conn)?;
        let mut kinds: Vec<(String, String)> = KINDS
            .iter()
            .map(|(k, u)| ((*k).to_owned(), (*u).to_owned()))
            .collect();
        for m in &measurements {
            if !kinds.iter().any(|(k, _)| k.eq_ignore_ascii_case(&m.kind)) {
                kinds.push((m.kind.clone(), m.unit.clone()));
            }
        }
        let mut statement = db(conn.prepare(
            "SELECT id, date, pose FROM photos WHERE pose <> 'Scan' ORDER BY date DESC, id DESC",
        ))?;
        let photos = db(db(statement.query_map([], |r| {
            Ok(Photo {
                id: r.get::<_, i64>(0)?.to_string(),
                date: r.get(1)?,
                pose: r.get(2)?,
            })
        }))?
        .collect())?;
        let mut statement = db(conn.prepare(
            "SELECT id, date, device, figures, photo_id FROM scans ORDER BY date DESC, id DESC",
        ))?;
        let scans = db(db(statement.query_map([], |r| {
            Ok(Scan {
                id: r.get::<_, i64>(0)?.to_string(),
                date: r.get(1)?,
                device: r.get(2)?,
                values: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                photo_id: r.get::<_, Option<i64>>(4)?.map(|id| id.to_string()),
            })
        }))?
        .collect())?;
        Ok(Body {
            measurements,
            kinds,
            photos,
            scans,
        })
    }

    pub fn save_measurements(&self, draft: MeasurementsDraft) -> Res<()> {
        let date = day(&draft.date)?.to_string();
        if draft.values.is_empty() {
            return Err("Enter at least one measurement.".into());
        }
        let mut conn = self.conn();
        let tx = db(conn.transaction())?;
        for (kind, unit, value) in draft.values {
            let kind = named(&kind, "The measurement")?;
            let unit = text(&unit, "The unit")?;
            if !value.is_finite() || value <= 0.0 || value > 1000.0 {
                return Err(format!("{kind} must be between 0 and 1000."));
            }
            Self::put_measurement(&tx, &date, &kind, &unit, value, "manual")?;
        }
        db(tx.commit())
    }

    pub fn delete_measurement(&self, id: &str) -> Res<()> {
        db(self
            .conn()
            .execute("DELETE FROM measurements WHERE id = ?1", [row_id(id)?]))
        .map(|_| ())
    }

    /// The picture's bytes and file extension, when it is a JPEG, PNG or
    /// WebP of an allowed size.
    pub fn decode(picture: &Picture) -> Res<(Vec<u8>, &'static str)> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(picture.data.trim())
            .map_err(|_| "The picture could not be read.")?;
        if bytes.len() > MAX_PICTURE {
            return Err("The picture is too large (6 MB at most).".into());
        }
        let kind = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "jpg"
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            "webp"
        } else {
            return Err("Use a JPEG, PNG or WebP picture.".into());
        };
        Ok((bytes, kind))
    }

    fn mime(extension: &str) -> &'static str {
        match extension {
            "png" => "image/png",
            "webp" => "image/webp",
            _ => "image/jpeg",
        }
    }

    pub fn add_photo(&self, date: &str, pose: &str, picture: &Picture) -> Res<Photo> {
        let date = day(date)?.to_string();
        let pose = named(pose, "The pose")?;
        let (bytes, extension) = Self::decode(picture)?;
        std::fs::create_dir_all(&self.photos).map_err(|e| format!("No picture folder: {e}"))?;
        let conn = self.conn();
        db(conn.execute(
            "INSERT INTO photos (date, pose, mime, file) VALUES (?1, ?2, ?3, '')",
            params![date, pose, Self::mime(extension)],
        ))?;
        let id = conn.last_insert_rowid();
        let file = format!("{id}.{extension}");
        let written = std::fs::write(self.photos.join(&file), &bytes);
        if let Err(e) = written {
            let _ = conn.execute("DELETE FROM photos WHERE id = ?1", [id]);
            return Err(format!("The picture could not be stored: {e}"));
        }
        db(conn.execute(
            "UPDATE photos SET file = ?2 WHERE id = ?1",
            params![id, file],
        ))?;
        Ok(Photo {
            id: id.to_string(),
            date,
            pose,
        })
    }

    /// A stored picture, as the UI shows it (base64).
    pub fn photo(&self, id: &str) -> Res<Picture> {
        let found: Option<(String, String)> = db(self
            .conn()
            .query_row(
                "SELECT mime, file FROM photos WHERE id = ?1",
                [row_id(id)?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional())?;
        let (mime, file) = found.ok_or("That picture no longer exists.")?;
        let bytes =
            std::fs::read(self.photos.join(file)).map_err(|_| "That picture's file is missing.")?;
        Ok(Picture {
            mime,
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        })
    }

    pub fn delete_photo(&self, id: &str) -> Res<()> {
        let id = row_id(id)?;
        let conn = self.conn();
        let file: Option<String> = db(conn
            .query_row("SELECT file FROM photos WHERE id = ?1", [id], |r| r.get(0))
            .optional())?;
        db(conn.execute("DELETE FROM photos WHERE id = ?1", [id]))?;
        if let Some(file) = file.filter(|f| !f.is_empty()) {
            let _ = std::fs::remove_file(self.photos.join(file));
        }
        Ok(())
    }

    /// Save a scan the owner checked. Its weight, body fat and waist-free
    /// figures also fill that day's measurements. `sheet` keeps the picture.
    pub fn save_scan(&self, mut scan: Scan, sheet: Option<&Picture>) -> Res<Scan> {
        scan.date = day(&scan.date)?.to_string();
        scan.device = text(&scan.device, "The device")?;
        scan.values.retain(|key, value| {
            move_types::SCAN_FIELDS.iter().any(|(k, _, _)| k == key) && value.is_finite()
        });
        if scan.values.is_empty() {
            return Err("Enter at least one figure of the scan.".into());
        }
        if scan.values.values().any(|v| *v < 0.0 || *v > 100_000.0) {
            return Err("A figure of the scan is out of range.".into());
        }
        if let Some(sheet) = sheet {
            scan.photo_id = Some(self.add_photo(&scan.date, "Scan", sheet)?.id);
        }
        let figures = serde_json::to_string(&scan.values).map_err(|e| e.to_string())?;
        let photo = scan.photo_id.as_deref().map(row_id).transpose()?;
        let conn = self.conn();
        if scan.id.is_empty() {
            db(conn.execute(
                "INSERT INTO scans (date, device, figures, photo_id) VALUES (?1, ?2, ?3, ?4)",
                params![scan.date, scan.device, figures, photo],
            ))?;
            scan.id = conn.last_insert_rowid().to_string();
        } else {
            db(conn.execute(
                "UPDATE scans SET date = ?2, device = ?3, figures = ?4 WHERE id = ?1",
                params![row_id(&scan.id)?, scan.date, scan.device, figures],
            ))?;
        }
        for (key, kind, unit) in [("weight", "Weight", "kg"), ("fat_percent", "Body fat", "%")] {
            if let Some(value) = scan.values.get(key).filter(|v| **v > 0.0) {
                Self::put_measurement(&conn, &scan.date, kind, unit, *value, "scan")?;
            }
        }
        Ok(scan)
    }

    pub fn delete_scan(&self, id: &str) -> Res<()> {
        let id = row_id(id)?;
        let photo: Option<i64> = db(self
            .conn()
            .query_row("SELECT photo_id FROM scans WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional())?
        .flatten();
        db(self.conn().execute("DELETE FROM scans WHERE id = ?1", [id]))?;
        if let Some(photo) = photo {
            self.delete_photo(&photo.to_string())?;
        }
        Ok(())
    }

    // ---- watch ----------------------------------------------------------

    pub fn watch(&self, days: u32) -> Res<Watch> {
        let conn = self.conn();
        let mut statement = db(conn.prepare(
            "SELECT date, steps, active_kcal, sleep_minutes, resting_hr FROM watch_days
             ORDER BY date DESC LIMIT ?1",
        ))?;
        let listed = db(db(statement.query_map([days.clamp(1, 366)], Self::watch_row))?.collect())?;
        let mut statement = db(conn.prepare(
            "SELECT date, kind, minutes FROM watch_sessions ORDER BY start_ms DESC LIMIT 60",
        ))?;
        let sessions = db(db(statement.query_map([], |r| {
            Ok(WatchSession {
                date: r.get(0)?,
                kind: r.get(1)?,
                minutes: r.get(2)?,
            })
        }))?
        .collect())?;
        Ok(Watch {
            days: listed,
            sessions,
            imported_at: Self::kv(&conn, "watch_imported_at")?,
        })
    }

    fn watch_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WatchDay> {
        Ok(WatchDay {
            date: r.get(0)?,
            steps: r.get(1)?,
            active_kcal: r.get(2)?,
            sleep_minutes: r.get(3)?,
            resting_hr: r.get(4)?,
        })
    }

    /// Read a Health Connect export (the ZIP the phone makes, or the
    /// database inside it) into the watch tables.
    pub fn import_health(
        &self,
        upload: &[u8],
        now: jiff::Timestamp,
    ) -> Res<move_types::ImportReport> {
        let dir = self.photos.parent().unwrap_or_else(|| Path::new("."));
        let zone =
            jiff::tz::TimeZone::get(&self.settings()?.timezone).unwrap_or(jiff::tz::TimeZone::UTC);
        let read = health::read(upload, dir, &zone)?;
        let mut conn = self.conn();
        let tx = db(conn.transaction())?;
        for d in &read.days {
            db(tx.execute(
                "INSERT INTO watch_days (date, steps, active_kcal, sleep_minutes, resting_hr)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (date) DO UPDATE SET
                   steps = COALESCE(excluded.steps, steps),
                   active_kcal = COALESCE(excluded.active_kcal, active_kcal),
                   sleep_minutes = COALESCE(excluded.sleep_minutes, sleep_minutes),
                   resting_hr = COALESCE(excluded.resting_hr, resting_hr)",
                params![
                    d.date,
                    d.steps,
                    d.active_kcal,
                    d.sleep_minutes,
                    d.resting_hr
                ],
            ))?;
        }
        for (start, s) in &read.sessions {
            db(tx.execute(
                "INSERT INTO watch_sessions (start_ms, date, kind, minutes) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (start_ms) DO UPDATE SET kind = excluded.kind, minutes = excluded.minutes",
                params![start, s.date, s.kind, s.minutes],
            ))?;
        }
        for (date, kg) in &read.weights {
            Self::put_measurement(&tx, date, "Weight", "kg", *kg, "watch")?;
        }
        let stamp = now.to_zoned(zone).strftime("%Y-%m-%d %H:%M").to_string();
        Self::set_kv(&tx, "watch_imported_at", &stamp)?;
        db(tx.commit())?;
        Ok(read.report)
    }

    // ---- today and the reminder -----------------------------------------

    pub fn today(&self, date: &str) -> Res<Today> {
        let today = day(date)?;
        let conn = self.conn();
        let settings = Self::settings_in(&conn)?;
        let gym = Self::gym_dates(&conn)?;
        let last = gym.iter().rev().find(|d| **d <= today).copied();
        let this_week = monday(today);
        let mut per_week: BTreeMap<Date, u32> = BTreeMap::new();
        for date in &gym {
            *per_week.entry(monday(*date)).or_default() += 1;
        }
        let weeks: Vec<Week> = (0..12)
            .rev()
            .map(|back| {
                let start = this_week.saturating_sub((7 * i64::from(back)).days());
                Week {
                    start: start.to_string(),
                    sessions: per_week.get(&start).copied().unwrap_or(0),
                }
            })
            .collect();
        let mut streak = 0;
        let mut week = this_week.saturating_sub(7.days());
        while per_week.get(&week).copied().unwrap_or(0) >= settings.sessions_per_week {
            streak += 1;
            week = week.saturating_sub(7.days());
        }
        let eaten = Self::foods_where(&conn, "WHERE date = ?1", &[&today.to_string()])?;
        let drinks_week = Self::drinks(&Self::foods_where(
            &conn,
            "WHERE date BETWEEN ?1 AND ?2",
            &[&this_week.to_string(), &today.to_string()],
        )?);
        let weights: Vec<Measurement> = Self::measurements_in(&conn)?
            .into_iter()
            .filter(|m| m.kind.eq_ignore_ascii_case("weight") && m.date <= today.to_string())
            .collect();
        let weight = weights.first().cloned();
        let weight_before = weight.as_ref().and_then(|latest| {
            let cut = day(&latest.date)
                .ok()?
                .saturating_sub(21.days())
                .to_string();
            weights.iter().find(|m| m.date <= cut).cloned()
        });
        let workout = Self::workouts_where(&conn, "WHERE date = ?1", &[&today.to_string()])?
            .into_iter()
            .next();
        let watch = db(conn
            .query_row(
                "SELECT date, steps, active_kcal, sleep_minutes, resting_hr FROM watch_days WHERE date = ?1",
                [today.to_string()],
                Self::watch_row,
            )
            .optional())?;
        Ok(Today {
            date: today.to_string(),
            days_since_gym: last.map(|l| u32::try_from(days_between(l, today)).unwrap_or(0)),
            last_gym: last.map(|l| l.to_string()),
            week_sessions: per_week.get(&this_week).copied().unwrap_or(0),
            week_target: settings.sessions_per_week,
            planned_today: settings
                .gym_days
                .contains(&(today.weekday().to_monday_one_offset() as u8)),
            streak_weeks: streak,
            weeks,
            food_entries: eaten.len() as u32,
            food_kinds: Self::kinds_of(eaten.iter()),
            drinks_today: Self::drinks(&eaten),
            drinks_week,
            drinks_limit: settings.drinks_limit,
            weight,
            weight_before,
            workout,
            watch,
        })
    }

    /// The gym reminder that is due at `now`: (title, body). At most one a
    /// day, from the reminder hour until 22:00, and never on a day with a
    /// workout. [`Self::reminder_sent`] records that it went out.
    pub fn reminder_due(&self, now: jiff::Timestamp) -> Res<Option<(String, String)>> {
        let settings = self.settings()?;
        if !settings.reminder {
            return Ok(None);
        }
        let zone = jiff::tz::TimeZone::get(&settings.timezone).map_err(|e| e.to_string())?;
        let local = now.to_zoned(zone);
        let hour = local.hour() as u8;
        if hour < settings.reminder_hour || hour >= 22 {
            return Ok(None);
        }
        let date = local.date().to_string();
        if Self::kv(&self.conn(), "reminded_on")?.as_deref() == Some(&date) {
            return Ok(None);
        }
        Ok(reminder_text(
            &self.today(&date)?,
            settings.reminder_after_days,
        ))
    }

    pub fn reminder_sent(&self, now: jiff::Timestamp) -> Res<()> {
        let zone =
            jiff::tz::TimeZone::get(&self.settings()?.timezone).map_err(|e| e.to_string())?;
        Self::set_kv(
            &self.conn(),
            "reminded_on",
            &now.to_zoned(zone).date().to_string(),
        )
    }
}

/// What the reminder says for `today`, when it has something to say.
pub fn reminder_text(today: &Today, after_days: u32) -> Option<(String, String)> {
    if today.workout.is_some() {
        return None;
    }
    let week = format!(
        "{} of {} this week.",
        today.week_sessions, today.week_target
    );
    match today.days_since_gym {
        Some(days) if days >= after_days => Some((
            format!("{days} days off the gym"),
            format!("You have been {days} days off the gym. Do you want to go today? {week}"),
        )),
        _ if today.planned_today => Some((
            "Gym day".into(),
            format!("Today is a planned gym day. Are you going? {week}"),
        )),
        None if today.week_target > 0 => Some((
            "Start at the gym".into(),
            "No workout logged yet. Do you want to go to the gym today?".into(),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
