use move_types::{
    Exercise, ExerciseDraft, Food, Load, MeasurementsDraft, Picture, Scan, SessionAnswers, Set,
    Settings,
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
fn a_described_session_becomes_the_days_workout() {
    let (s, dir) = service();
    s.save_exercise(pull_ups("2026-12-01")).unwrap();
    let answers = |did: &str, went: &str| SessionAnswers {
        date: "2026-12-03".into(),
        kind: "Pull".into(),
        did: did.into(),
        went: went.into(),
    };
    // A model that is down, or an answer that cannot be saved whole, saves nothing.
    assert!(
        s.log_session(&answers("pullups 3x8", ""), |_, _| Err("down".into()))
            .is_err()
    );
    let too_many = format!(
        r#"{{"exercises": [{{"name": "Rows", "sets": [{{"reps": 8, "kg": 50}}]}},
            {{"name": "Curls", "sets": [{}]}}]}}"#,
        vec![r#"{"reps": 1, "kg": 5}"#; 31].join(",")
    );
    assert!(
        s.log_session(&answers("rows and curls", ""), |_, _| Ok(too_many))
            .is_err()
    );
    assert_eq!(s.workouts(10).unwrap().len(), 1);

    let workout = s
        .log_session(&answers("pullups 2x8 with 35 help, bike", "Strong"), |model, prompt| {
            assert_eq!(model, "mistral-small-latest");
            assert!(prompt.contains("\"Pull ups\" (assist)"));
            Ok(r#"{"exercises": [{"name": "pull ups", "sets": [{"reps": 8, "kg": 35}, {"reps": 8, "kg": 35}]}],
                   "other": "bike"}"#
                .into())
        })
        .unwrap();
    assert_eq!(workout.title, "Pull");
    assert_eq!(workout.note, "Strong; bike");
    assert_eq!(workout.exercises.len(), 1);
    assert_eq!(workout.exercises[0].name, "Pull ups");
    assert_eq!(workout.exercises[0].load, Load::Assist);

    // More of the same day is added; without a description the model is not asked.
    let more = s
        .log_session(
            &SessionAnswers {
                kind: String::new(),
                ..answers("", "Tired at the end")
            },
            |_, _| unreachable!(),
        )
        .unwrap();
    assert_eq!(more.title, "Pull");
    assert_eq!(more.note, "Strong; bike; Tired at the end");
    assert_eq!(more.exercises.len(), 1);
    assert!(
        s.log_session(
            &SessionAnswers {
                date: "2026-12-03".into(),
                ..SessionAnswers::default()
            },
            |_, _| unreachable!()
        )
        .is_err()
    );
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
fn food_is_kept_with_the_drinks() {
    let (s, dir) = service();
    let food = |date: &str, name: &str, drinks: Option<f64>| Food {
        date: date.into(),
        name: name.into(),
        drinks,
        ..Food::default()
    };
    s.save_food(food("2026-11-30", "Beer", Some(1.5))).unwrap();
    let saved = s.save_food(food("2026-12-02", "Skyr", None)).unwrap();
    s.save_food(food("2026-12-02", "Wine", Some(2.0))).unwrap();
    let day = s.food_day("2026-12-02").unwrap();
    assert_eq!(day.entries.len(), 2);
    assert_eq!(day.drinks, 2.0);
    assert_eq!(day.history.len(), 14);
    assert_eq!(day.known.len(), 3);
    assert_eq!(day.unsorted, 3);
    // Monday to Wednesday.
    let today = s.today("2026-12-02").unwrap();
    assert_eq!(today.drinks_week, 3.5);
    assert_eq!((today.food_entries, today.drinks_today), (2, 2.0));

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
fn food_is_sorted_into_kinds_and_shows_as_trends() {
    let (s, dir) = service();
    let food = |date: &str, name: &str| Food {
        date: date.into(),
        name: name.into(),
        ..Food::default()
    };
    let kinds = |list: &[&str]| list.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
    s.save_food(food("2026-11-10", "Salmon salad")).unwrap();
    s.save_food(food("2026-11-30", "salmon salad")).unwrap();
    let beer = s.save_food(food("2026-12-02", "A pint of beer")).unwrap();
    assert_eq!(beer.kinds, None);
    assert_eq!(
        s.unsorted_foods(10).unwrap(),
        ["A pint of beer", "salmon salad"]
    );

    s.sort_food(
        "Salmon salad",
        &food::Sorted {
            kinds: kinds(&["vegetables", "fish", "nonsense"]),
            drinks: None,
        },
    )
    .unwrap();
    s.sort_food(
        "A pint of beer",
        &food::Sorted {
            kinds: kinds(&["alcohol"]),
            drinks: Some(2.0),
        },
    )
    .unwrap();
    assert!(s.unsorted_foods(10).unwrap().is_empty());

    let day = s.food_day("2026-12-02").unwrap();
    assert_eq!(day.unsorted, 0);
    assert_eq!(day.entries[0].kinds, Some(kinds(&["alcohol"])));
    assert_eq!(day.drinks, 2.0);
    assert_eq!(day.logged_before, 1);
    let trend = |kind: &str| {
        day.trends
            .iter()
            .find(|t| t.kind == kind)
            .map(|t| (t.days, t.before))
    };
    assert_eq!(trend("fish"), Some((1, 1)));
    assert_eq!(trend("alcohol"), Some((1, 0)));
    assert_eq!(trend("fruit"), None);
    let last = day.history.last().unwrap();
    assert!(last.logged && last.kinds == kinds(&["alcohol"]));
    assert_eq!(
        s.today("2026-12-02").unwrap().food_kinds,
        kinds(&["alcohol"])
    );

    // A food eaten before needs no sorting, and brings its drinks.
    let again = s.save_food(food("2026-12-03", "a pint of beer")).unwrap();
    assert_eq!(again.kinds, Some(kinds(&["alcohol"])));
    assert_eq!(again.drinks, Some(2.0));
    // The owner's own kinds stay while the name does…
    let fixed = s
        .save_food(Food {
            kinds: Some(kinds(&["sugary_drinks", "alcohol", "nonsense"])),
            ..again.clone()
        })
        .unwrap();
    assert_eq!(fixed.kinds, Some(kinds(&["sugary_drinks", "alcohol"])));
    let kept = s
        .save_food(Food {
            kinds: None,
            meal: "Drink".into(),
            ..fixed.clone()
        })
        .unwrap();
    assert_eq!(kept.kinds, fixed.kinds);
    // …and a new name waits to be sorted again.
    let renamed = s
        .save_food(Food {
            kinds: None,
            name: "Radler".into(),
            ..fixed
        })
        .unwrap();
    assert_eq!(renamed.kinds, None);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn waiting_food_is_sorted_in_one_call() {
    let (s, dir) = service();
    for name in ["Oats with banana", "Kebab"] {
        s.save_food(Food {
            date: "2026-12-02".into(),
            name: name.into(),
            ..Food::default()
        })
        .unwrap();
    }
    // A failed call leaves everything waiting.
    assert!(s.sort_waiting_foods(|_, _| Err("down".into())).is_err());
    let done = s
        .sort_waiting_foods(|model, prompt| {
            assert_eq!(model, "mistral-small-latest");
            assert!(prompt.contains("1. \"Kebab\"") && prompt.contains("2. \"Oats with banana\""));
            Ok(
                r#"{"items": [{"n": 2, "kinds": ["whole_grains", "fruit"], "drinks": null}]}"#
                    .into(),
            )
        })
        .unwrap();
    assert_eq!(done, 1);
    assert_eq!(s.unsorted_foods(10).unwrap(), ["Kebab"]);
    let day = s.food_day("2026-12-02").unwrap();
    assert_eq!(
        day.entries[0].kinds,
        Some(vec!["fruit".to_owned(), "whole_grains".to_owned()])
    );
    s.sort_waiting_foods(|_, _| Ok(r#"{"items": [{"n": 1, "kinds": ["fried"]}]}"#.into()))
        .unwrap();
    // Nothing waits: the model is not asked.
    assert_eq!(s.sort_waiting_foods(|_, _| unreachable!()), Ok(0));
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
