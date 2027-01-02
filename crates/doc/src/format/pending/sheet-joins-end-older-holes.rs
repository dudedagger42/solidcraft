//! What a Tab or a joined extrude puts on a sheet after a hole was drilled along the sheet is whole:
//! the hole ends where that metal starts (#46487). Until then the hole ran on through it. This step
//! marks the Tabs and the joined extrudes saved before (`drilled_by_older_holes`), and they keep the
//! shape they were saved with, also when they are edited; one added since ends the older holes. Only
//! an extrude that can join a sheet's panel is marked: no taper, no thin wall. The last release warns
//! about the newer format number, opens the design, and saves the mark back as it came.
use serde_json::Value;

/// Each feature by itself; one it changes has one of these words (see `README.md`).
pub const EACH_FEATURE: &[&str] = &["\"sheet_tab\"", "\"join\""];

pub fn step(v: &mut Value) -> crate::Result<()> {
    for feature in v.get_mut("features").and_then(Value::as_array_mut).into_iter().flatten() {
        let none = |v: Option<&Value>| v.is_none_or(Value::is_null);
        let is = |key: &str, what: &str| feature.get(key).and_then(Value::as_str) == Some(what);
        let straight = || {
            let extent = feature.get("extent");
            none(feature.get("thin")) && ["taper", "taper2"].iter().all(|k| none(extent.and_then(|e| e.get(k))))
        };
        let adds = is("type", "sheet_tab") || is("type", "extrude") && is("operation", "join") && straight();
        if let Some(o) = feature.as_object_mut().filter(|_| adds) {
            o.insert("drilled_by_older_holes".into(), Value::Bool(true));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn older_tabs_and_joined_extrudes_are_marked_once() {
        let mut v = json!({"features": [
            {"type": "sheet_tab", "sketch": 1},
            {"type": "extrude", "operation": "join", "extent": {"distance": "8"}},
            {"type": "extrude", "operation": "join", "extent": {"distance": "8", "taper": "2 deg"}},
            {"type": "extrude", "operation": "join", "extent": {"distance": "8"}, "thin": {"thickness": "1"}},
            {"type": "extrude", "operation": "cut", "extent": {"distance": "8"}},
            {"type": "box", "operation": "join"}
        ]});
        super::step(&mut v).unwrap();
        let marked: Vec<bool> = v["features"].as_array().unwrap().iter().map(|f| f.get("drilled_by_older_holes").is_some()).collect();
        assert_eq!(marked, [true, true, false, false, false, false]);
        let once = v.clone();
        super::step(&mut v).unwrap();
        assert_eq!(v, once);
    }
}
