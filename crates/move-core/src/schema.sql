CREATE TABLE workouts (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE exercises (
    id INTEGER PRIMARY KEY,
    workout_id INTEGER NOT NULL REFERENCES workouts(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    load TEXT NOT NULL,
    -- JSON: [{"reps": 8, "kg": 40}, …]
    sets TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);
CREATE INDEX exercises_by_name ON exercises(name COLLATE NOCASE);
CREATE TABLE foods (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    meal TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    grams REAL,
    kcal REAL,
    protein REAL,
    carbs REAL,
    fat REAL,
    -- standard drinks of alcohol
    drinks REAL
);
CREATE INDEX foods_by_date ON foods(date);
CREATE TABLE measurements (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    kind TEXT NOT NULL COLLATE NOCASE,
    value REAL NOT NULL,
    unit TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'manual',
    UNIQUE (date, kind)
);
CREATE TABLE photos (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    pose TEXT NOT NULL,
    mime TEXT NOT NULL,
    file TEXT NOT NULL
);
CREATE TABLE scans (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    device TEXT NOT NULL DEFAULT '',
    -- JSON object: figure key -> number
    figures TEXT NOT NULL,
    photo_id INTEGER REFERENCES photos(id) ON DELETE SET NULL
);
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE watch_days (
    date TEXT PRIMARY KEY,
    steps INTEGER,
    active_kcal REAL,
    sleep_minutes INTEGER,
    resting_hr INTEGER
);
CREATE TABLE watch_sessions (
    start_ms INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    kind TEXT NOT NULL,
    minutes INTEGER NOT NULL
);
