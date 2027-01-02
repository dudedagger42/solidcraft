//! A flange or a hem put on a sheet after a hole was drilled along the sheet is whole: the hole ends
//! where its bend starts (#46514). Until then the hole ran on through the bend. This step marks the
//! flanges and the hems saved before (`drilled_by_older_holes`), and they keep the shape they were
//! saved with, also when they are edited; one added since ends the older holes. The last release warns
//! about the newer format number, opens the design, and saves the mark back as it came.
use serde_json::Value;

/// Each feature by itself; one it changes has one of these words (see `README.md`).
pub const EACH_FEATURE: &[&str] = &["\"sheet_flange\"", "\"sheet_path\"", "\"sheet_hem\""];

pub fn step(v: &mut Value) -> crate::Result<()> {
    for feature in v.get_mut("features").and_then(Value::as_array_mut).into_iter().flatten() {
        let bends = matches!(feature.get("type").and_then(Value::as_str), Some("sheet_flange" | "sheet_path" | "sheet_hem"));
        if let Some(o) = feature.as_object_mut().filter(|_| bends) {
            o.insert("drilled_by_older_holes".into(), Value::Bool(true));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn older_flanges_and_hems_are_marked_once() {
        let mut v = json!({"features": [
            {"type": "sheet_flange"}, {"type": "sheet_path"}, {"type": "sheet_hem"}, {"type": "sheet_fold"}, {"type": "sheet_base"}
        ]});
        super::step(&mut v).unwrap();
        let marked: Vec<bool> = v["features"].as_array().unwrap().iter().map(|f| f.get("drilled_by_older_holes").is_some()).collect();
        assert_eq!(marked, [true, true, true, false, false]);
        let once = v.clone();
        super::step(&mut v).unwrap();
        assert_eq!(v, once);
    }
}
