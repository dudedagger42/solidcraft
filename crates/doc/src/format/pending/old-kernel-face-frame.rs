//! A face anchor of a design saved in format 48 or before saves `old_kernel_frame`. 0.30.1's
//! kernel read a reversed plane face with its axes swapped, where today's turns the second one
//! over, so on such a face of an imported body the anchor's origin and x direction are in that
//! frame; without the mark the sketch opens turned a quarter turn (#15891). A design of format 48
//! or older gets the mark on every face anchor as it opens; anchors captured since have none. The
//! last release warns about the newer format number, opens what it can read and keeps the rest.

use serde_json::Value;

use crate::Result;

/// The last design format 0.30.1's kernel wrote.
const LAST_OLD_KERNEL_FORMAT: u32 = 48;

pub fn step(v: &mut Value) -> Result<()> {
    // The file's own format is still in it: upgrades never rewrite `format`, and a file without
    // one is format 1.
    let version = match v.get("format").and_then(Value::as_str) {
        Some(format) => crate::format::version_of(format),
        None => Some(1),
    };
    if version.is_none_or(|n| n > LAST_OLD_KERNEL_FORMAT) {
        return Ok(());
    }
    mark(v, 0);
    Ok(())
}

/// Every face anchor under `v` (a sketch's plane, its base planes, a construction plane), outside
/// the bulk payloads that hold none.
fn mark(v: &mut Value, depth: usize) {
    if depth > 128 {
        return;
    }
    match v {
        Value::Object(fields) => {
            if fields.get("type").and_then(Value::as_str) == Some("face")
                && let Some(Value::Object(anchor)) = fields.get_mut("anchor")
            {
                anchor.insert("old_kernel_frame".into(), Value::Bool(true));
            }
            for (key, child) in fields.iter_mut() {
                if !["anchor", "sketch", "meshes", "step", "configs", "appearances", "materials"].contains(&key.as_str()) {
                    mark(child, depth + 1);
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(|child| mark(child, depth + 1)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde_json::json;

    fn design(format: &str) -> serde_json::Value {
        let anchor = json!({"target": {"certificate": {"kind": "imported"}}, "coordinates": [0.0, 0.0], "x_axis": [1.0, 0.0]});
        json!({"format": format, "features": [{"type": "sketch", "plane": {"type": "face", "anchor": anchor}}]})
    }

    #[test]
    fn only_a_design_of_format_48_or_older_is_marked() {
        for (format, marked) in [("solidcraft/48", true), ("solidcraft/12", true), ("solidcraft/49", false), ("solidcraft/77", false)] {
            let mut v = design(format);
            super::step(&mut v).unwrap();
            assert_eq!(v["features"][0]["plane"]["anchor"].get("old_kernel_frame") == Some(&json!(true)), marked, "{format}");
        }
    }
}
