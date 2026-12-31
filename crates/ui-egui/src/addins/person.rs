//! Buttons only the person at the computer may press: the actions an add-in marked `person_only`
//! (`ui@0.3`), and SolidCraft's own "Allow this add-in", "Trust this build", "Developer add-ins", "Stop anyway" and
//! "Quit anyway".
//!
//! Every click and key the control channel makes (`ui.click`, `ui.key`, `ui.drag`, `ui.text`,
//! scenarios) goes through the queue [`SolveApp::synthetic`], and [`SolveApp::raw_input_hook`]
//! marks each frame that takes from it (`scripted_input`), so where input came from is known and
//! never guessed. A frame with both counts as the script's. Module input (`ui.intent`, from agents
//! and device apps) never was a press on a button and is refused as such. Input of the platform,
//! a screen reader's included, is the person's: SolidCraft cannot tell it from another program that
//! drives the computer.
use serde_json::Value;

use crate::SolveApp;

/// Whether this frame's input is a script's, in whole or in part. A press it began and has not let
/// go of makes it so too: the person's release would finish the script's click.
pub(super) fn scripted(app: &SolveApp) -> bool {
    app.scripted_input || app.synthetic_buttons != 0
}

/// Why a script may not press here: with the pointer at a point, or (`None`) with Enter or Space on
/// what has the keyboard. `None` when it may.
pub(crate) fn refuse_script(app: &SolveApp, ctx: &egui::Context, at: Option<egui::Pos2>) -> Option<String> {
    app.addins.bridge.guards(ctx, at).then(|| tr!("addins.person_only").to_owned())
}

/// Why a `ui.intent` request may not go to the add-ins; `None` when it may. One refused intent
/// refuses the request, before any of it is done.
pub(crate) fn refuse_intents(app: &SolveApp, request: &Value) -> Option<String> {
    let intents = request.get("intents").and_then(Value::as_array).map_or(std::slice::from_ref(request), Vec::as_slice);
    let refused = intents.iter().any(|intent| {
        let Some(node) = intent.get("node").and_then(Value::as_str) else { return false };
        let panels = app.addins.running.values().flat_map(|r| &r.panels);
        // To move the keyboard there presses nothing.
        intent.get("act").is_none_or(|act| act != "focus")
            && panels.filter_map(|p| p.cache.lock().ok()).any(|cache| cache.person_only().iter().any(|id| id.as_str() == node))
    });
    refused.then(|| tr!("addins.person_only").to_owned())
}
