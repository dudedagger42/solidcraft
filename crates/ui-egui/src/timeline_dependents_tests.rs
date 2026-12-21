//! The Dependents button of INSPECT ▸ HISTORY asks the engine for the dependents of ONE
//! feature. The button used to run `timeline.dependents` with no `feature` at all, and the
//! engine answered "`feature` must be an id or name" (#12007). With nothing selected it now
//! says what to pick, and with a feature selected it asks about that feature.

use std::time::Duration;

use serde_json::json;

use crate::scenario::Harness;

/// A design with a body and a feature on it, so the timeline has something to ask about.
fn design() -> Harness {
    let mut h = Harness::new();
    h.app.run("solid.box", json!({"length": 20, "width": 20, "height": 10})).unwrap();
    h.app.run("sketch.create", json!({"plane": "XY", "name": "S1"})).unwrap();
    h.app.run("sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [10, 10]})).unwrap();
    h.app.run("sketch.finish", json!({})).unwrap();
    h.app.run("solid.extrude", json!({"distance": 5})).unwrap();
    h.frames(2);
    h
}

/// With nothing selected the button says what to pick, and the engine is never asked.
#[test]
fn the_dependents_button_with_nothing_selected_says_what_to_pick() {
    let mut h = design();
    h.app.run("select.clear", json!({})).unwrap();
    h.frames(2);

    // What the ribbon button does: `app.start(id)` with no parameters.
    h.app.start("timeline.dependents");
    h.frames(2);

    let (text, _, error) = h.app.status.clone().expect("the button says what to pick");
    assert!(!error, "the button must not report a failure: {text}");
    assert_eq!(text, h.app.tr_by_id("ui.dependents_select_first"));
    assert!(!text.contains("must be an id or name"), "{text}");
}

/// With a feature selected the button asks the engine about that feature, and the engine
/// answers instead of refusing the missing `feature`.
#[test]
fn the_dependents_button_with_a_feature_selected_asks_the_engine() {
    let mut h = design();
    let id = h.app.session.doc.find_feature("S1").expect("the sketch").id;
    h.app.run("select.set", json!({"items": [{"type": "feature", "id": id}]})).unwrap();
    h.frames(2);

    h.app.start("timeline.dependents");
    h.frames(2);

    let log = h.app.session.log.join("\n");
    assert!(!log.contains("must be an id or name"), "the engine refused the feature: {log}");
    assert!(log.contains("Feature Dependents done"), "the engine never answered: {log}");
}

/// Select the last `count` features of the design and press Dependents, with the off-thread wait
/// `wait` (`None`: it runs on the window thread). What it leaves: the log lines and the status
/// line it added. With a wait it must be computing meanwhile, and stoppable.
fn press_dependents(wait: Option<Duration>, count: usize) -> (Vec<String>, Option<(String, bool)>) {
    let mut h = design();
    let ids: Vec<u64> = h.app.session.doc.features.iter().rev().take(count).map(|f| f.id).collect();
    let items: Vec<_> = ids.iter().map(|id| json!({"type": "feature", "id": id})).collect();
    h.app.run("select.set", json!({"items": items})).unwrap();
    h.frames(2);
    h.app.apply_off_thread = wait;
    let (logged, features) = (h.app.session.log.len(), h.app.session.doc.features.len());
    h.app.start("timeline.dependents");
    if wait.is_some() {
        assert!(h.app.computing_since().is_some(), "the dependents are computing off the window thread");
        assert!(h.app.can_cancel_computing(), "and can be stopped");
    }
    for _ in 0..500 {
        if h.app.delete_check.is_none() {
            break;
        }
        h.frames(1);
        std::thread::sleep(Duration::from_millis(10));
    }
    h.frames(2);
    assert!(h.app.delete_check.is_none(), "the check is in");
    assert_eq!(h.app.session.doc.features.len(), features, "nothing is deleted");
    let log = h.app.session.log[logged..].to_vec();
    assert_eq!(log.iter().filter(|line| line.contains("Feature Dependents done")).count(), count, "{log:?}");
    (log, h.app.status.clone().map(|(text, _, error)| (text, error)))
}

/// With the off-thread wait at zero the button leaves the window thread free and the outcome is
/// what it was when the command ran on the window thread.
#[test]
fn the_dependents_button_computes_off_the_window_thread() {
    assert_eq!(press_dependents(Some(Duration::ZERO), 1), press_dependents(None, 1));
}

/// Several selected features are one check, each reported in turn, as before.
#[test]
fn the_dependents_of_several_features_are_one_check_reported_in_order() {
    assert_eq!(press_dependents(Some(Duration::ZERO), 2), press_dependents(None, 2));
}
