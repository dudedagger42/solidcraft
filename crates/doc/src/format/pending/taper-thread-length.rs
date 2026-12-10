//! An internal taper thread (NPT, NPTF, R, Rc: a Thread on a hole's wall, or a tapped Hole's
//! thread) with no length given now runs its standard's length from the hole's mouth (NPT's
//! effective thread length L2, ISO 7-1's useful thread), as an external one always did, not the
//! whole wall. A design saved before keeps the whole wall: as it opens, `step` sets
//! `full_taper_wall` on each Thread whose series or designation is a taper thread, and on each
//! Hole whose `thread` is one, until it is edited, which drops the mark. A design made now never
//! carries it. A thread given a length, or a thread depth, is unchanged.
//!
//! The mark is also set where the size is not known until the design is evaluated: a Hole whose
//! `thread` is not a known parallel thread (a text parameter or an expression that may come to
//! NPT), and a Thread that takes its series from its designation's words
//! (`series_from_designation`). The last release ran the whole wall for whatever size such a
//! thread came to, and the mark is inert unless it comes to a taper thread. The mark is set on an
//! R thread's Rp too (the series `bspt_r` covers R, Rp and Rc), which it leaves unchanged: Rp is
//! parallel. The last release keeps the mark as a field it doesn't know and runs the whole wall,
//! as it always did.
use serde_json::{Map, Value};

pub fn step(v: &mut Value) -> crate::Result<()> {
    for feature in v.get_mut("features").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(f) = feature.as_object_mut() else { continue };
        if is_taper(f) {
            f.insert("full_taper_wall".into(), Value::Bool(true));
        }
    }
    Ok(())
}

/// Whether feature `f` is a Thread of a taper series or designation, or one whose series is not
/// known yet, or a Hole whose thread is not known to be parallel.
fn is_taper(f: &Map<String, Value>) -> bool {
    let reads = |designation: Option<&str>| designation.is_some_and(|d| crate::thread_forms::read_thread(d).is_ok_and(|t| t.taper.is_some()));
    match f.get("type").and_then(Value::as_str) {
        Some("thread") => {
            matches!(f.get("series").and_then(Value::as_str), Some("npt" | "nptf" | "bspt_r"))
                || f.get("series_from_designation").and_then(Value::as_bool) == Some(true)
                || reads(f.get("designation").and_then(Value::as_str))
        }
        // Any thread that is not known to be parallel: a size that is a parameter is not read here.
        Some("hole") => f
            .get("thread")
            .and_then(Value::as_str)
            .is_some_and(|t| !t.trim().is_empty() && !crate::thread_forms::read_thread(t).is_ok_and(|t| t.taper.is_none())),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn old_taper_threads_keep_the_whole_wall() {
        let mut v = json!({"features": [
            {"type": "thread", "series": "npt", "designation": "1/2-14 NPT"},
            {"type": "thread", "series": "bspt_r"},
            {"type": "thread", "designation": "Rc 1/2"},
            {"type": "thread", "designation": "M10"},
            {"type": "thread"},
            {"type": "hole", "thread": "1/2-14 NPT"},
            {"type": "hole", "thread": "M8"},
            {"type": "hole"},
            {"type": "box"},
            {"type": "hole", "thread": "Size"},
            {"type": "thread", "series_from_designation": true, "designation": "Size"}
        ]});
        super::step(&mut v).unwrap();
        let marked: Vec<bool> = v["features"].as_array().unwrap().iter().map(|f| f.get("full_taper_wall") == Some(&json!(true))).collect();
        assert_eq!(marked, [true, true, true, false, false, true, false, false, false, true, true]);
        let mut empty = json!({"name": "Untitled"});
        super::step(&mut empty).unwrap();
        assert_eq!(empty, json!({"name": "Untitled"}));
    }
}
