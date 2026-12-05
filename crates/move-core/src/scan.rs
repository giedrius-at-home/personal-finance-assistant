//! Reading a body composition scan sheet (InBody and the like) from a
//! picture: the instruction for the vision model and the check of its
//! answer. The model call itself is the server's; nothing is saved until the
//! owner has looked the figures over.

use std::collections::BTreeMap;

use move_types::{SCAN_FIELDS, Scan};
use serde_json::Value;

pub const SYSTEM: &str = "You read printed body composition scan sheets (InBody and similar) from a photo. Answer only with a JSON object. Copy numbers exactly as printed; never estimate, and use null for anything you cannot read.";

/// The instruction that goes with the picture.
pub fn prompt() -> String {
    let fields: Vec<String> = SCAN_FIELDS
        .iter()
        .map(|(key, label, unit)| {
            if unit.is_empty() {
                format!("\"{key}\": {label}")
            } else {
                format!("\"{key}\": {label} in {unit}")
            }
        })
        .collect();
    format!(
        "Read this scan sheet. Answer a JSON object with:\n\
         \"date\": the test date as YYYY-MM-DD (sheets print it as YYYY.MM.DD),\n\
         \"device\": the device model printed on the sheet (for example InBody580),\n\
         \"values\": an object with these keys, each a number or null:\n{}\n\
         Use the measured value, not the normal range printed in brackets under it. \
         \"fat_arms\" and \"fat_legs\" are the right-side values of the segmental fat analysis. \
         \"phase_angle\" is the whole-body phase angle.",
        fields.join("\n")
    )
}

/// The model's answer as a scan to review. Unknown keys and anything that
/// is not a plain number are dropped; a date that is not a date is left
/// empty for the owner to fill.
pub fn parse(answer: &str) -> Result<Scan, String> {
    let document: Value = serde_json::from_str(answer.trim())
        .map_err(|_| "The scan could not be read from that picture.".to_owned())?;
    let mut values = BTreeMap::new();
    if let Some(found) = document.get("values").and_then(Value::as_object) {
        for (key, _, _) in SCAN_FIELDS {
            let number = found.get(key).and_then(|v| match v {
                Value::Number(n) => n.as_f64(),
                // "25.7" or "25,7 kg"
                Value::String(s) => s
                    .split_whitespace()
                    .next()
                    .and_then(|t| t.replace(',', ".").parse().ok()),
                _ => None,
            });
            if let Some(n) = number.filter(|n: &f64| n.is_finite() && *n >= 0.0) {
                values.insert(key.to_owned(), n);
            }
        }
    }
    if values.is_empty() {
        return Err("No scan figures were found in that picture.".into());
    }
    let date = document
        .get("date")
        .and_then(Value::as_str)
        .map(|d| d.trim().trim_end_matches('.').replace('.', "-"))
        .filter(|d| crate::day(d).is_ok())
        .unwrap_or_default();
    let device = document
        .get("device")
        .and_then(Value::as_str)
        .map(|d| d.trim().chars().take(60).collect())
        .unwrap_or_default();
    Ok(Scan {
        id: String::new(),
        date,
        device,
        values,
        photo_id: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_figures_and_drops_the_rest() {
        let scan = parse(
            r#"{"date": "2026.10.11.", "device": "InBody580",
                "values": {"weight": 103.9, "muscle": "44.5", "fat": "25,7 kg",
                           "fat_percent": 24.7, "bmi": null, "made_up": 3, "score": -1}}"#,
        )
        .unwrap();
        assert_eq!(scan.date, "2026-10-11");
        assert_eq!(scan.device, "InBody580");
        assert_eq!(scan.values.get("weight"), Some(&103.9));
        assert_eq!(scan.values.get("muscle"), Some(&44.5));
        assert_eq!(scan.values.get("fat"), Some(&25.7));
        assert_eq!(scan.values.len(), 4);
    }

    #[test]
    fn a_bad_date_is_left_for_the_owner() {
        let scan = parse(r#"{"date": "October", "values": {"weight": 80}}"#).unwrap();
        assert_eq!(scan.date, "");
    }

    #[test]
    fn nothing_readable_is_an_error() {
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"values": {}}"#).is_err());
    }

    #[test]
    fn the_prompt_names_every_field() {
        let prompt = prompt();
        assert!(SCAN_FIELDS.iter().all(|(key, _, _)| prompt.contains(key)));
    }
}
