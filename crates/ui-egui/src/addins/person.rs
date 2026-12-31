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

/// Why a caller limited to folders uses no add-in. The add-in keeps to no such limit, and it may use
/// a path that this caller never named: one the person typed into it earlier.
pub(super) const FOLDER_LIMITED: &str = "this caller is limited to folders (`allow_paths`), and an add-in is a program of its own \
     that this limit does not hold, so its commands and panels are not for this caller; a client without a folder limit, or the \
     person at the computer, can use them";

/// Whether a request's caller may use some folders only, whatever else it says of itself.
pub(super) fn folder_limited(params: &Value) -> bool {
    params.get("allow_paths").is_some()
}

/// Why a `ui.intent` request may not go to the add-ins; `None` when it may. One refused intent
/// refuses the request, before any of it is done. `limited`: its caller may use some folders only.
pub(crate) fn refuse_intents(app: &SolveApp, request: &Value, limited: bool) -> Option<String> {
    let intents = request.get("intents").and_then(Value::as_array).map_or(std::slice::from_ref(request), Vec::as_slice);
    let of_addin = |intent: &Value| {
        let node = intent.get("node").and_then(Value::as_str).and_then(|node| node.split('/').next());
        let module = intent.pointer("/instance/module").and_then(Value::as_str);
        app.addins.running.values().flat_map(|r| &r.panels).any(|p| [node, module].contains(&Some(p.decl.id.as_str())))
    };
    if limited && intents.iter().any(of_addin) {
        return Some(format!("ui.intent: {FOLDER_LIMITED}"));
    }
    let refused = intents.iter().any(|intent| {
        let Some(node) = intent.get("node").and_then(Value::as_str) else { return false };
        let panels = app.addins.running.values().flat_map(|r| &r.panels);
        // To move the keyboard there presses nothing.
        intent.get("act").is_none_or(|act| act != "focus")
            && panels.filter_map(|p| p.cache.lock().ok()).any(|cache| cache.person_only().iter().any(|id| id.as_str() == node))
    });
    refused.then(|| tr!("addins.person_only").to_owned())
}
