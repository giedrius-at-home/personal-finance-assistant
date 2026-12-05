//! Move: what the owner eats, lifts and measures. Plain data, as the UI
//! sends and reads it. Dates are local `YYYY-MM-DD` text.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What the weight of a set means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Load {
    /// Weight lifted or hung on: more is harder.
    #[default]
    Weight,
    /// Help from a machine or a band: less is harder.
    Assist,
    /// Body weight only.
    Body,
}

impl Load {
    pub const ALL: [Self; 3] = [Self::Weight, Self::Assist, Self::Body];

    pub fn id(self) -> &'static str {
        match self {
            Self::Weight => "weight",
            Self::Assist => "assist",
            Self::Body => "body",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Weight => "kg lifted",
            Self::Assist => "kg help",
            Self::Body => "Body weight",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }
}

/// One set: so many repetitions with so much weight (or help).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Set {
    pub reps: u32,
    /// Kilograms; 0 with [`Load::Body`].
    #[serde(default)]
    pub kg: f64,
}

/// An exercise done in a workout, as the owner typed it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Exercise {
    /// Empty for a new one.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub load: Load,
    pub sets: Vec<Set>,
    #[serde(default)]
    pub note: String,
}

/// "3 × 8 @ 40 kg help", or each set when they differ.
pub fn sets_text(load: Load, sets: &[Set]) -> String {
    if sets.is_empty() {
        return "No sets".into();
    }
    let with = |kg: f64| match load {
        Load::Body => String::new(),
        Load::Weight => format!(" @ {} kg", number(kg)),
        Load::Assist => format!(" @ {} kg help", number(kg)),
    };
    if sets.iter().all(|s| *s == sets[0]) {
        return format!("{} × {}{}", sets.len(), sets[0].reps, with(sets[0].kg));
    }
    if sets.iter().all(|s| s.kg == sets[0].kg) {
        let reps: Vec<String> = sets.iter().map(|s| s.reps.to_string()).collect();
        return format!("{}{}", reps.join(", "), with(sets[0].kg));
    }
    sets.iter()
        .map(|s| match load {
            Load::Body => s.reps.to_string(),
            _ => format!("{}×{}", s.reps, number(s.kg)),
        })
        .collect::<Vec<_>>()
        .join(", ")
        + match load {
            Load::Weight => " kg",
            Load::Assist => " kg help",
            Load::Body => "",
        }
}

/// A number without a trailing ".0", at most two decimals.
pub fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-" || text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workout {
    pub id: String,
    pub date: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub note: String,
    pub exercises: Vec<Exercise>,
}

/// Adds an exercise to the day's workout (made when the day has none).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExerciseDraft {
    pub date: String,
    pub exercise: Exercise,
}

/// An exercise the owner has done before, with what they did last time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnownExercise {
    pub name: String,
    pub load: Load,
    pub last_date: String,
    pub last_sets: Vec<Set>,
    pub times: u32,
}

/// One day an exercise was done: its best set and the work in total.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExerciseDay {
    pub date: String,
    pub load: Load,
    pub sets: Vec<Set>,
    /// Heaviest weight (or least help) of the day.
    pub best_kg: f64,
    pub reps: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Food {
    /// Empty for a new one.
    #[serde(default)]
    pub id: String,
    pub date: String,
    /// "Breakfast", "Lunch", "Dinner", "Snack", or the owner's own word.
    #[serde(default)]
    pub meal: String,
    pub name: String,
    #[serde(default)]
    pub grams: Option<f64>,
    #[serde(default)]
    pub kcal: Option<f64>,
    #[serde(default)]
    pub protein: Option<f64>,
    #[serde(default)]
    pub carbs: Option<f64>,
    #[serde(default)]
    pub fat: Option<f64>,
    /// Alcohol, in standard drinks (one is about 10 g of alcohol: a small
    /// beer, a small glass of wine, a shot).
    #[serde(default)]
    pub drinks: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Macros {
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
    /// Standard drinks of alcohol.
    #[serde(default)]
    pub drinks: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FoodDay {
    pub date: String,
    pub entries: Vec<Food>,
    pub total: Macros,
    /// Foods eaten before, newest first, to log again with one tap.
    pub known: Vec<Food>,
    /// Daily totals of the last 14 days, oldest first.
    pub history: Vec<(String, Macros)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    #[serde(default)]
    pub id: String,
    pub date: String,
    /// "Weight", "Waist", "Chest"… or the owner's own.
    pub kind: String,
    pub value: f64,
    /// "kg", "cm", "%".
    pub unit: String,
    /// "manual", "scan" or "watch".
    #[serde(default)]
    pub source: String,
}

/// The measurement kinds offered before the owner adds their own.
pub const KINDS: [(&str, &str); 8] = [
    ("Weight", "kg"),
    ("Waist", "cm"),
    ("Chest", "cm"),
    ("Hips", "cm"),
    ("Shoulders", "cm"),
    ("Arm", "cm"),
    ("Thigh", "cm"),
    ("Neck", "cm"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Photo {
    pub id: String,
    pub date: String,
    /// "Front", "Side", "Back" or "Scan".
    pub pose: String,
}

/// A picture as the UI sends it: base64 of a JPEG or PNG.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub mime: String,
    pub data: String,
}

/// A body composition scan (InBody and the like). Every figure is optional:
/// the reader fills what it finds and the owner corrects the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    #[serde(default)]
    pub id: String,
    pub date: String,
    #[serde(default)]
    pub device: String,
    /// Figures by [`SCAN_FIELDS`] key.
    pub values: BTreeMap<String, f64>,
    /// The scan sheet's picture, when kept.
    #[serde(default)]
    pub photo_id: Option<String>,
}

/// The scan figures: key, label, unit. The first seven show in the table.
pub const SCAN_FIELDS: [(&str, &str, &str); 24] = [
    ("weight", "Weight", "kg"),
    ("muscle", "Skeletal muscle", "kg"),
    ("fat", "Body fat mass", "kg"),
    ("fat_percent", "Body fat", "%"),
    ("bmi", "BMI", ""),
    ("visceral_fat", "Visceral fat area", "cm²"),
    ("score", "Score", ""),
    ("water", "Total body water", "L"),
    ("protein", "Protein", "kg"),
    ("minerals", "Minerals", "kg"),
    ("fat_free", "Fat free mass", "kg"),
    ("bmr", "Basal metabolic rate", "kcal"),
    ("waist_hip", "Waist-hip ratio", ""),
    ("ecw_ratio", "ECW ratio", ""),
    ("phase_angle", "Phase angle", "°"),
    ("target_weight", "Target weight", "kg"),
    ("lean_right_arm", "Lean right arm", "kg"),
    ("lean_left_arm", "Lean left arm", "kg"),
    ("lean_trunk", "Lean trunk", "kg"),
    ("lean_right_leg", "Lean right leg", "kg"),
    ("lean_left_leg", "Lean left leg", "kg"),
    ("fat_trunk", "Fat trunk", "kg"),
    ("fat_arms", "Fat arms (each)", "kg"),
    ("fat_legs", "Fat legs (each)", "kg"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    /// Newest first.
    pub measurements: Vec<Measurement>,
    /// Every kind in use or offered, with its unit.
    pub kinds: Vec<(String, String)>,
    pub photos: Vec<Photo>,
    pub scans: Vec<Scan>,
}

/// Several measurements taken on one day.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeasurementsDraft {
    pub date: String,
    /// (kind, unit, value).
    pub values: Vec<(String, String, f64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// IANA name; decides what "today" is for reminders.
    pub timezone: String,
    pub sessions_per_week: u32,
    /// Planned gym days, 1 = Monday … 7 = Sunday. Empty: any day.
    pub gym_days: Vec<u8>,
    pub kcal_target: Option<f64>,
    pub protein_target: Option<f64>,
    /// The most standard drinks of alcohol a week.
    #[serde(default)]
    pub drinks_limit: Option<f64>,
    pub reminder: bool,
    /// Remind after this many days without a workout.
    pub reminder_after_days: u32,
    /// Local hour (0–23) the reminder goes out.
    pub reminder_hour: u8,
    /// The Mistral model that reads scan sheets.
    pub scan_model: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timezone: "Europe/Amsterdam".into(),
            sessions_per_week: 3,
            gym_days: Vec::new(),
            kcal_target: None,
            protein_target: None,
            drinks_limit: None,
            reminder: true,
            reminder_after_days: 2,
            reminder_hour: 17,
            scan_model: "mistral-small-latest".into(),
        }
    }
}

/// A day of watch data from the phone's Health Connect export.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchDay {
    pub date: String,
    pub steps: Option<u32>,
    pub active_kcal: Option<f64>,
    pub sleep_minutes: Option<u32>,
    pub resting_hr: Option<u32>,
}

/// An exercise session the watch recorded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchSession {
    pub date: String,
    pub kind: String,
    pub minutes: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    /// Newest first.
    pub days: Vec<WatchDay>,
    pub sessions: Vec<WatchSession>,
    pub imported_at: Option<String>,
}

/// What one import read, by kind, and what it could not read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub days: u32,
    pub sessions: u32,
    pub weights: u32,
    pub read: Vec<String>,
    pub missing: Vec<String>,
}

/// A week's gym visits against the plan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Week {
    /// The Monday.
    pub start: String,
    pub sessions: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Today {
    pub date: String,
    /// `None` before the first workout.
    pub days_since_gym: Option<u32>,
    pub last_gym: Option<String>,
    pub week_sessions: u32,
    pub week_target: u32,
    /// Today is a planned gym day.
    pub planned_today: bool,
    /// Weeks in a row (before this one) that met the plan.
    pub streak_weeks: u32,
    /// The last 12 weeks, oldest first; the last is this week.
    pub weeks: Vec<Week>,
    pub food: Macros,
    /// Standard drinks of alcohol since Monday, today included.
    pub drinks_week: f64,
    /// The most drinks a week the owner allows themself.
    pub drinks_limit: Option<f64>,
    pub kcal_target: Option<f64>,
    pub protein_target: Option<f64>,
    pub weight: Option<Measurement>,
    /// The weight about four weeks before `weight`.
    pub weight_before: Option<Measurement>,
    pub workout: Option<Workout>,
    pub watch: Option<WatchDay>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(reps: u32, kg: f64) -> Set {
        Set { reps, kg }
    }

    #[test]
    fn sets_read_like_the_owner_says_them() {
        assert_eq!(
            sets_text(Load::Assist, &[set(8, 40.0); 3]),
            "3 × 8 @ 40 kg help"
        );
        assert_eq!(
            sets_text(Load::Weight, &[set(5, 82.5); 2]),
            "2 × 5 @ 82.5 kg"
        );
        assert_eq!(
            sets_text(Load::Body, &[set(12, 0.0), set(10, 0.0)]),
            "12, 10"
        );
        assert_eq!(
            sets_text(Load::Weight, &[set(8, 60.0), set(6, 70.0)]),
            "8×60, 6×70 kg"
        );
        assert_eq!(
            sets_text(Load::Weight, &[set(8, 60.0), set(6, 60.0)]),
            "8, 6 @ 60 kg"
        );
        assert_eq!(sets_text(Load::Weight, &[]), "No sets");
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(100.0), "100");
    }
}
