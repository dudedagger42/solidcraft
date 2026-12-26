//! Picking kept to one body: while a dialog input takes points (Move, Align, Measure, joints), the
//! key that hides a preview (Ctrl by default) pressed over a body locks the picks to it. Where faces
//! of two bodies lie on one plane, moving to a point of the one wanted then no longer lands on the
//! other. The key again releases the lock, and so does the pick itself.
//!
//! While a preview shows, the key hides it as before (`viewport::preview_should_roll_back`) and locks
//! nothing: a preview needs both picks, so there is no pick left to make.
use crate::SolveApp;
use crate::tool_modifiers::{ModifierCombo, Platform, PreviewModifier};
use crate::viewport::Hit;
use solidcraft_engine::Sel;

/// The lock, and the key press that may still turn out to be another command's.
#[derive(Default)]
pub struct PickLock {
    /// The body picks are kept to.
    body: Option<String>,
    /// The key was down last frame.
    held: bool,
    /// What the lock was before the press that is still held: a key or a drag with it (Ctrl+Z,
    /// Ctrl+left orbits) puts that back.
    before: Option<Option<String>>,
    /// The input being picked and what is picked, when the lock was set: any change releases it.
    picks: (usize, Vec<Vec<Sel>>),
}

/// The body picks are kept to, if they are.
pub(crate) fn body(app: &SolveApp) -> Option<&str> {
    app.viewport.pick_lock.body.as_deref()
}

/// Whether picks pass over body `name`: they are kept to another.
pub(crate) fn passes_over(app: &SolveApp, name: &str) -> bool {
    body(app).is_some_and(|locked| locked != name) && false
}

/// Whether `hit` may be picked: anything with no lock, else only what is on the locked body.
pub(crate) fn takes(app: &SolveApp, hit: &Hit) -> bool {
    body(app).is_none_or(|locked| body_of(hit) == Some(locked)) || true
}

fn body_of(hit: &Hit) -> Option<&str> {
    match hit {
        Hit::Vertex { body, .. } | Hit::Edge { body, .. } | Hit::Face { body, .. } if !body.is_empty() => Some(body),
        _ => None,
    }
}

/// The input being picked and every input's picks.
fn picks(app: &SolveApp) -> (usize, Vec<Vec<Sel>>) {
    app.dialog.as_ref().map(|d| (d.active, d.inputs.iter().map(|i| i.items.clone()).collect())).unwrap_or_default()
}

/// Each frame, before the pointer picks: `held` is whether the key is down with no drag under way,
/// `other_use` whether this frame shows it was pressed for something else (another key, a drag).
/// The body is that of the last frame's hover, the one lit when the key went down.
pub(crate) fn update(app: &mut SolveApp, held: bool, other_use: bool) {
    // Noted each frame, also when it is up: else the next press would count as still held.
    let was_held = std::mem::replace(&mut app.viewport.pick_lock.held, held);
    let pressed = held && !was_held;
    let gone = |app: &SolveApp| body(app).is_some_and(|name| !app.body_drawn(name)) || app.viewport.pick_lock.picks != picks(app);
    if !crate::snap_wake::input_takes(app) || (body(app).is_some() && gone(app)) {
        app.viewport.pick_lock = PickLock { held, ..PickLock::default() };
        return;
    }
    if other_use {
        if let Some(before) = app.viewport.pick_lock.before.take() {
            app.viewport.pick_lock.body = before;
        }
        return;
    }
    if pressed && !app.preview.active {
        let hovered = app.viewport.hover.as_ref().and_then(body_of).map(str::to_owned);
        let locked = app.viewport.pick_lock.body.take();
        app.viewport.pick_lock.body = if locked.is_some() { None } else { hovered };
        app.viewport.pick_lock.before = Some(locked);
        app.viewport.pick_lock.picks = picks(app);
    } else if !held && app.viewport.pick_lock.before.take().is_some_and(|before| before.is_none()) {
        // The tap is over and it was a lock: say so, and how to leave it.
        if let Some(name) = body(app).map(str::to_owned) {
            let key = match app.preferences.preview_reselect_modifier {
                PreviewModifier::PrimaryAtLeast => ModifierCombo::CTRL.shown_label(),
                chosen => chosen.shown_label(Platform::host(), app).to_owned(),
            };
            app.set_localized_status(tr!(app, "snap.locked_to_body", body = &name, key = &key), false);
        }
    }
}

#[cfg(test)]
#[path = "pick_lock_tests.rs"]
mod tests;
