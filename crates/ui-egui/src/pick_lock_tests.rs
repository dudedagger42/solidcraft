use serde_json::json;
use solidcraft_engine::Sel;

use super::*;
use crate::scenario::Harness;

/// Two plates whose tops lie on one plane, z = 10: Base over x and y 0 to 40, Other over 20 to 60.
/// Align is open and takes From.
fn plates_with_level_tops() -> Harness {
    let mut h = Harness::new();
    h.app.run("solid.box", json!({"length": 40, "width": 40, "height": 10, "body_name": "Base"})).unwrap();
    let other = json!({"length": 40, "width": 40, "height": 6, "corner": [20, 20, 4], "operation": "new", "body_name": "Other"});
    h.app.run("solid.box", other).unwrap();
    h.app.cam.distance = 200.0;
    h.settle();
    h.app.start("solid.align");
    h.frames(2);
    h.app.dialog.as_mut().unwrap().active = 1;
    h
}

/// Moves the pointer over `at`, with Ctrl down or not, and gives the body lit there.
fn over(h: &mut Harness, at: [i32; 3], ctrl: bool) -> Option<String> {
    h.step(&json!({ "move": { "world": at }, "ctrl": ctrl })).unwrap();
    h.app.viewport.hover.as_ref().and_then(body_of).map(str::to_owned)
}

/// Ctrl tapped with the pointer over `at`.
fn tap(h: &mut Harness, at: [i32; 3]) {
    over(h, at, false);
    over(h, at, true);
    over(h, at, false);
}

/// Base's corner (40, 40, 10) lies inside Other's top. With picks locked to Base it can be hovered and
/// picked, Other's own corner can't, and the pick releases the lock.
#[test]
fn a_locked_body_gives_its_points_where_another_lies_on_the_same_plane() {
    let mut h = plates_with_level_tops();
    assert_eq!(over(&mut h, [55, 55, 10], false).as_deref(), Some("Other"));
    tap(&mut h, [10, 10, 10]);
    assert_eq!(body(&h.app), Some("Base"));
    assert!(h.app.status.as_ref().is_some_and(|s| s.0.contains("Base")), "{:?}", h.app.status.as_ref().map(|s| &s.0));
    assert_eq!(over(&mut h, [55, 55, 10], false), None, "nothing of Base is there");
    assert_eq!(over(&mut h, [30, 30, 10], false).as_deref(), Some("Base"), "both tops are there");
    over(&mut h, [40, 40, 10], false);
    assert!(
        matches!(&h.app.viewport.hover, Some(Hit::Vertex { body, point }) if body == "Base" && (point.x - 40.0).abs() < 1e-6 && (point.y - 40.0).abs() < 1e-6),
        "{:?}",
        h.app.viewport.hover
    );
    h.step(&json!({ "click": { "world": [40, 40, 10] } })).unwrap();
    let from = h.app.dialog.as_ref().unwrap().inputs[1].items.clone();
    assert!(matches!(from.as_slice(), [Sel::Vertex { body, .. }] if body == "Base"), "{from:?}");
    assert_eq!(body(&h.app), None, "the pick releases it");
    assert_eq!(over(&mut h, [55, 55, 10], false).as_deref(), Some("Other"), "for the next pick, any body");
}

/// The key again releases the lock; over empty space it locks nothing; and pressed for another command
/// or a drag it leaves the lock as it was. Closing the window releases it.
#[test]
fn the_key_again_releases_the_lock_and_another_use_of_it_changes_nothing() {
    let mut h = plates_with_level_tops();
    tap(&mut h, [10, 10, 10]);
    assert_eq!(body(&h.app), Some("Base"));
    tap(&mut h, [10, 10, 10]);
    assert_eq!(body(&h.app), None);

    for locked in [None, Some("Base")] {
        if locked.is_some() {
            tap(&mut h, [10, 10, 10]);
        }
        over(&mut h, [10, 10, 10], false);
        update(&mut h.app, true, false);
        assert_ne!(body(&h.app), locked, "the key alone acts at once");
        update(&mut h.app, true, true);
        assert_eq!(body(&h.app), locked, "another key or a drag with it puts it back");
        update(&mut h.app, false, false);
        assert_eq!(body(&h.app), locked);
    }
    h.app.dialog = None;
    h.frames(1);
    assert_eq!(body(&h.app), None);

    let mut h = plates_with_level_tops();
    h.app.viewport.hover = None;
    update(&mut h.app, true, false);
    assert_eq!(body(&h.app), None, "nothing under the pointer");
}

/// While a preview shows, the key hides it, as it always did, and locks nothing.
#[test]
fn while_a_preview_shows_the_key_hides_it_and_locks_nothing() {
    let mut h = plates_with_level_tops();
    h.step(&json!({ "click": { "world": [10, 10, 10] } })).unwrap();
    h.app.dialog.as_mut().unwrap().active = 2;
    h.step(&json!({ "click": { "world": [55, 55, 10] } })).unwrap();
    for _ in 0..200 {
        h.frames(1);
        if h.app.preview.active && !h.app.preview.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(h.app.preview.active, "both are picked");
    over(&mut h, [10, 10, 10], true);
    assert!(h.app.preview.rolled_back);
    assert_eq!(body(&h.app), None);
}
