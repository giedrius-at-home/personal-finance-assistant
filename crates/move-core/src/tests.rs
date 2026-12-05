use move_types::{
    Exercise, ExerciseDraft, Food, Load, MeasurementsDraft, Picture, Scan, Set, Settings,
};

use super::*;

fn service() -> (Service, std::path::PathBuf) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "move-core-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    (Service::open(&dir.join("move.sqlite3")).unwrap(), dir)
}

fn pull_ups(date: &str) -> ExerciseDraft {
    ExerciseDraft {
        date: date.into(),
        exercise: Exercise {
            name: "Pull ups".into(),
            load: Load::Assist,
            sets: vec![Set { reps: 8, kg: 40.0 }; 3],
            ..Exercise::default()
        },
    }
}

fn at(text: &str) -> jiff::Timestamp {
    text.parse().unwrap()
}

#[test]
fn an_exercise_makes_the_days_workout_and_is_remembered() {
    let (s, dir) = service();
    let workout = s.save_exercise(pull_ups("2026-12-01")).unwrap();
    assert_eq!(workout.exercises.len(), 1);
    let again = s.save_exercise(pull_ups("2026-12-01")).unwrap();
    assert_eq!(again.id, workout.id);
    assert_eq!(again.exercises.len(), 2);

    let known = s.known_exercises().unwrap();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].times, 2);
    assert_eq!(known[0].last_sets.len(), 3);

    // Less help is the better day.
    let mut lighter = pull_ups("2026-12-03");
    lighter.exercise.sets = vec![Set { reps: 8, kg: 35.0 }, Set { reps: 6, kg: 30.0 }];
    s.save_exercise(lighter).unwrap();
    let history = s.exercise_history("pull ups").unwrap();
    assert_eq!(history.last().unwrap().best_kg, 30.0);
    assert_eq!(history.last().unwrap().reps, 14);

    // Deleting the only exercises removes the workout too.
    for e in &again.exercises {
        s.delete_exercise(&e.id).unwrap();
    }
    assert_eq!(s.workouts(10).unwrap().len(), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn bad_exercises_are_refused() {
    let (s, dir) = service();
    let mut draft = pull_ups("2026-12-01");
    draft.exercise.sets.clear();
    assert!(s.save_exercise(draft).is_err());
    let mut draft = pull_ups("yesterday");
    assert!(s.save_exercise(draft.clone()).is_err());
    draft.date = "2026-12-01".into();
    draft.exercise.name = "  ".into();
    assert!(s.save_exercise(draft).is_err());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn today_counts_the_week_against_the_plan() {
    let (s, dir) = service();
    s.save_settings(Settings {
        sessions_per_week: 2,
        gym_days: vec![1, 3, 5],
        ..Settings::default()
    })
    .unwrap();
    // Two full weeks that met the plan, then one visit this week.
    for date in [
        "2026-11-16",
        "2026-11-18",
        "2026-11-23",
        "2026-11-27",
        "2026-11-30",
    ] {
        s.save_exercise(pull_ups(date)).unwrap();
    }
    // 2026-12-04 is a Friday.
    let today = s.today("2026-12-04").unwrap();
    assert_eq!(today.days_since_gym, Some(4));
    assert_eq!(today.last_gym.as_deref(), Some("2026-11-30"));
    assert_eq!(today.week_sessions, 1);
    assert_eq!(today.week_target, 2);
    assert!(today.planned_today);
    assert_eq!(today.streak_weeks, 2);
    assert_eq!(today.weeks.len(), 12);
    assert_eq!(today.weeks.last().unwrap().start, "2026-11-30");
    assert!(today.workout.is_none());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn food_adds_up_with_the_drinks() {
    let (s, dir) = service();
    let food = |date: &str, name: &str, kcal: f64, drinks: Option<f64>| Food {
        date: date.into(),
        name: name.into(),
        kcal: Some(kcal),
        protein: Some(10.0),
        drinks,
        ..Food::default()
    };
    s.save_food(food("2026-11-30", "Beer", 150.0, Some(1.5)))
        .unwrap();
    let saved = s
        .save_food(food("2026-12-02", "Skyr", 120.0, None))
        .unwrap();
    s.save_food(food("2026-12-02", "Wine", 250.0, Some(2.0)))
        .unwrap();
    let day = s.food_day("2026-12-02").unwrap();
    assert_eq!(day.entries.len(), 2);
    assert_eq!(day.total.kcal, 370.0);
    assert_eq!(day.total.drinks, 2.0);
    assert_eq!(day.history.len(), 14);
    assert_eq!(day.known.len(), 3);
    // Monday to Wednesday.
    assert_eq!(s.today("2026-12-02").unwrap().drinks_week, 3.5);

    s.save_food(Food {
        kcal: Some(100.0),
        ..saved.clone()
    })
    .unwrap();
    assert_eq!(s.food_day("2026-12-02").unwrap().total.kcal, 350.0);
    s.delete_food(&saved.id).unwrap();
    assert_eq!(s.food_day("2026-12-02").unwrap().entries.len(), 1);
    assert!(
        s.save_food(Food {
            date: "2026-12-02".into(),
            ..Food::default()
        })
        .is_err()
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_scan_fills_the_days_weight_but_not_over_the_owners_own() {
    let (s, dir) = service();
    s.save_measurements(MeasurementsDraft {
        date: "2026-10-11".into(),
        values: vec![
            ("Waist".into(), "cm".into(), 98.0),
            ("Weight".into(), "kg".into(), 104.2),
        ],
    })
    .unwrap();
    let scan = |date: &str| Scan {
        date: date.into(),
        device: "InBody580".into(),
        values: [
            ("weight".to_owned(), 103.9),
            ("fat_percent".to_owned(), 24.7),
            ("nonsense".to_owned(), 1.0),
        ]
        .into(),
        ..Scan::default()
    };
    let saved = s.save_scan(scan("2026-10-11"), None).unwrap();
    assert_eq!(saved.values.len(), 2);
    s.save_scan(scan("2026-09-05"), None).unwrap();
    let body = s.body().unwrap();
    let value = |date: &str, kind: &str| {
        body.measurements
            .iter()
            .find(|m| m.date == date && m.kind == kind)
            .map(|m| (m.value, m.source.clone()))
    };
    assert_eq!(
        value("2026-10-11", "Weight"),
        Some((104.2, "manual".into()))
    );
    assert_eq!(value("2026-10-11", "Body fat"), Some((24.7, "scan".into())));
    assert_eq!(value("2026-09-05", "Weight"), Some((103.9, "scan".into())));
    assert_eq!(body.scans.len(), 2);
    assert!(body.kinds.iter().any(|(k, _)| k == "Body fat"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn pictures_are_kept_as_files_and_checked() {
    let (s, dir) = service();
    let encode = |bytes: &[u8]| Picture {
        mime: "image/png".into(),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let png = b"\x89PNG\r\n\x1a\n-not-really-a-picture";
    let photo = s.add_photo("2026-12-01", "Front", &encode(png)).unwrap();
    assert_eq!(s.photo(&photo.id).unwrap().mime, "image/png");
    assert_eq!(s.body().unwrap().photos.len(), 1);
    assert!(
        s.add_photo("2026-12-01", "Front", &encode(b"<html>"))
            .is_err()
    );
    s.delete_photo(&photo.id).unwrap();
    assert!(s.photo(&photo.id).is_err());
    assert_eq!(
        std::fs::read_dir(dir.join("move-photos")).unwrap().count(),
        0
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_reminder_goes_once_a_day_after_days_off() {
    let (s, dir) = service();
    s.save_settings(Settings {
        reminder_after_days: 2,
        reminder_hour: 17,
        ..Settings::default()
    })
    .unwrap();
    s.save_exercise(pull_ups("2026-12-01")).unwrap();
    // Amsterdam is UTC+1 in December: 15:30Z is 16:30, before the hour.
    assert_eq!(s.reminder_due(at("2026-12-04T15:30:00Z")).unwrap(), None);
    let now = at("2026-12-04T16:30:00Z");
    let (title, body) = s.reminder_due(now).unwrap().unwrap();
    assert_eq!(title, "3 days off the gym");
    assert!(body.contains("3 days off the gym"), "{body}");
    assert!(body.contains("1 of 3 this week"), "{body}");
    s.reminder_sent(now).unwrap();
    assert_eq!(s.reminder_due(at("2026-12-04T18:00:00Z")).unwrap(), None);
    // The next day it is due again, unless there was a workout.
    assert!(
        s.reminder_due(at("2026-12-05T16:30:00Z"))
            .unwrap()
            .is_some()
    );
    s.save_exercise(pull_ups("2026-12-05")).unwrap();
    assert_eq!(s.reminder_due(at("2026-12-05T16:30:00Z")).unwrap(), None);
    // One day off is not yet worth a reminder; late evening never is.
    assert_eq!(s.reminder_due(at("2026-12-06T16:30:00Z")).unwrap(), None);
    assert_eq!(s.reminder_due(at("2026-12-09T21:30:00Z")).unwrap(), None);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_planned_day_reminds_even_right_after_a_workout_day() {
    let (s, dir) = service();
    // 2026-12-04 is a Friday (5).
    s.save_settings(Settings {
        gym_days: vec![5],
        ..Settings::default()
    })
    .unwrap();
    s.save_exercise(pull_ups("2026-12-03")).unwrap();
    let (title, _) = s.reminder_due(at("2026-12-04T16:30:00Z")).unwrap().unwrap();
    assert_eq!(title, "Gym day");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn settings_are_checked() {
    let (s, dir) = service();
    assert_eq!(s.settings().unwrap(), Settings::default());
    assert!(
        s.save_settings(Settings {
            timezone: "Mars/Olympus".into(),
            ..Settings::default()
        })
        .is_err()
    );
    assert!(
        s.save_settings(Settings {
            sessions_per_week: 0,
            ..Settings::default()
        })
        .is_err()
    );
    let saved = s
        .save_settings(Settings {
            gym_days: vec![9, 3, 3, 1],
            ..Settings::default()
        })
        .unwrap();
    assert_eq!(saved.gym_days, vec![1, 3]);
    assert_eq!(s.settings().unwrap(), saved);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_health_connect_export_fills_the_watch_days() {
    let (s, dir) = service();
    let export = dir.join("export.db");
    let conn = rusqlite::Connection::open(&export).unwrap();
    // 2026-12-01T08:00Z and 2026-12-01T20:00Z, in milliseconds.
    let (morning, evening) = (1_796_112_000_000_i64, 1_796_155_200_000_i64);
    conn.execute_batch(&format!(
        "CREATE TABLE steps_record_table (start_time INTEGER, end_time INTEGER, count INTEGER, app_info_id INTEGER);
         INSERT INTO steps_record_table VALUES ({morning}, {morning} + 60000, 4000, 1), ({evening}, {evening} + 60000, 3000, 1),
                                               ({morning}, {morning} + 60000, 2500, 2);
         CREATE TABLE weight_record_table (time INTEGER, weight REAL, app_info_id INTEGER);
         INSERT INTO weight_record_table VALUES ({morning}, 104500.0, 1), ({evening}, 103900.0, 1);
         CREATE TABLE exercise_session_record_table (start_time INTEGER, end_time INTEGER, title TEXT, exercise_type INTEGER);
         INSERT INTO exercise_session_record_table VALUES ({evening}, {evening} + 3600000, NULL, 70);
         CREATE TABLE sleep_session_record_table (start_time INTEGER, end_time INTEGER, app_info_id INTEGER);
         INSERT INTO sleep_session_record_table VALUES ({morning} - 28800000, {morning} - 3600000, 1);"
    ))
    .unwrap();
    drop(conn);
    let bytes = std::fs::read(&export).unwrap();
    let report = s.import_health(&bytes, at("2026-12-02T10:00:00Z")).unwrap();
    assert_eq!(report.days, 1);
    assert_eq!(report.sessions, 1);
    assert_eq!(report.weights, 1);
    assert!(report.missing.contains(&"Resting heart rate".to_owned()));

    let watch = s.watch(30).unwrap();
    // The larger app's total, not both added.
    assert_eq!(watch.days[0].steps, Some(7000));
    assert_eq!(watch.days[0].sleep_minutes, Some(420));
    assert_eq!(watch.sessions[0].minutes, 60);
    assert_eq!(watch.sessions[0].kind, "Exercise (type 70)");
    assert_eq!(watch.imported_at.as_deref(), Some("2026-12-02 11:00"));
    let weight = s.today("2026-12-01").unwrap().weight.unwrap();
    assert_eq!((weight.value, weight.source.as_str()), (103.9, "watch"));
    // Importing the same file again changes nothing.
    s.import_health(&bytes, at("2026-12-02T10:00:00Z")).unwrap();
    assert_eq!(s.watch(30).unwrap().sessions.len(), 1);
    assert!(
        s.import_health(b"hello", at("2026-12-02T10:00:00Z"))
            .is_err()
    );

    // The phone sends the database inside a ZIP.
    let mut packed = std::io::Cursor::new(Vec::new());
    {
        use std::io::Write as _;
        let mut writer = zip::ZipWriter::new(&mut packed);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer
            .start_file("health_connect_export.db", options)
            .unwrap();
        writer.write_all(&bytes).unwrap();
        writer.finish().unwrap();
    }
    let report = s
        .import_health(packed.get_ref(), at("2026-12-02T10:00:00Z"))
        .unwrap();
    assert_eq!(report.days, 1);
    std::fs::remove_dir_all(dir).ok();
}
