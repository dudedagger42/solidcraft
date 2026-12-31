//! FieldCraft's simulations as a workspace (feature `fieldcraft`): the open design, a study's panel
//! over it, and FieldCraft's own forms in it. Everything of FieldCraft in the window is in this
//! folder; what can be simulated is in `solidcraft-fieldcraft`.
//!
//! Nothing here runs before the workspace is first opened.
mod colours;
mod commands;
mod panel;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Weak};

use solidcraft_engine::Sel;
use solidcraft_engine::doc::ModelState;
use solidcraft_fieldcraft::{Design, Picks, hand_over, picked_face};

pub(crate) use colours::{key, legend, mode, on};

use crate::{SolveApp, ui_kit};

/// The workspace, as [`crate::workspace::enter`] takes it. Also the key of its saved switch: it
/// never changes.
pub(crate) const ID: &str = "builtin:fieldcraft";

/// Its entry among the tools that can be turned off.
pub(crate) const TOOL: crate::built_in_tools::Tool = crate::built_in_tools::Tool {
    id: ID,
    name: "fieldcraft.name",
    about: "fieldcraft.about",
    tabs: "fieldcraft.tabs",
    icon: "compute",
    logo: None,
    place: crate::built_in_tools::Place::BuiltIn,
    families: &["fieldcraft"],
    commands: commands::COMMANDS,
    on_by_default: true,
    when_off: "fieldcraft.when_off",
    enter,
    leave,
};

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    panel: panel::Panel,
    handed: Option<Handed>,
    painted: Option<colours::Painted>,
}

/// The design as it was handed over, kept until the design changes.
struct Handed {
    /// The bodies it was made from. Held weakly: whether they are still the design's is all that is
    /// asked.
    world: Weak<ModelState>,
    design: Result<Arc<Design>, String>,
}

/// Shows the workspace: Design's own view, browser and ribbon, with the study's panel.
pub(crate) fn enter(app: &mut SolveApp) -> Result<(), String> {
    // From a drawing or a render: faces are picked in the design.
    crate::workspace::enter(app, "design")?;
    app.fieldcraft.open = true;
    Ok(())
}

/// Takes the colours away. A solve goes on and its result stays, for whoever comes back or reads it
/// from another workspace. The setup stays too.
pub(crate) fn leave(app: &mut SolveApp) {
    app.fieldcraft.open = false;
    app.fieldcraft.painted = None;
    if !app.fieldcraft.panel.busy() {
        app.fieldcraft.handed = None;
    }
}

/// Turned off, it keeps the setup alone: no solve, no result, no design.
fn rest_if_off(app: &mut SolveApp) {
    if app.fieldcraft.handed.is_some() && !crate::built_in_tools::is_on(&app.preferences, &TOOL) {
        app.fieldcraft.panel.rest();
        app.fieldcraft.handed = None;
    }
}

/// The workspace's part of a frame.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    rest_if_off(app);
    if !app.fieldcraft.open {
        return;
    }
    hand_over_changes(app);
    let picks = picks(app);
    let (pivot, at) = crate::shell::floating_editor_anchor(app, ctx);
    let State { panel, handed, .. } = &mut app.fieldcraft;
    let Some(handed) = handed else { return };
    let design = handed.design.as_ref().map_err(String::as_str);
    let (closed, _) = ui_kit::Window::new(egui::Id::unique("fieldcraft_study"), "compute", tr!("fieldcraft.name"))
        .placed(pivot, at)
        .fields()
        .actions("", tr!("ui.close"), None)
        .show(ctx, true, |ui| panel.show(ui, design, &picks));
    paint(app, ctx);
    if closed && let Err(e) = crate::workspace::enter(app, "design") {
        app.messages.push(&e, true, crate::now_ms());
    }
}

/// Keeps the colours those of the result and the field the panel shows.
fn paint(app: &mut SolveApp, ctx: &egui::Context) {
    let state = &app.fieldcraft;
    let shown = state.handed.as_ref().and_then(|h| state.panel.shown(h.design.as_ref().ok()?));
    let world = app.session.world_state().ok();
    let wanted = shown.and_then(|(outcome, field)| Some((outcome.clone(), field, world?.body(&outcome.body)?.mesh())));
    match wanted {
        Some((outcome, field, body)) => {
            if !state.painted.as_ref().is_some_and(|p| p.is_of(&outcome, field, &body)) {
                app.fieldcraft.painted = Some(colours::Painted::new(&outcome, field, &body));
                ctx.request_repaint();
            }
        }
        None => {
            if app.fieldcraft.painted.take().is_some() {
                ctx.request_repaint();
            }
        }
    }
}

/// Hands the design over again when its bodies are others than last time.
fn hand_over_changes(app: &mut SolveApp) {
    let world = match app.session.world_state() {
        Ok(world) => world,
        Err(e) => {
            app.fieldcraft.handed = Some(Handed { world: Weak::new(), design: Err(e.to_string()) });
            return;
        }
    };
    if app.fieldcraft.handed.as_ref().is_some_and(|h| std::ptr::eq(h.world.as_ptr(), Arc::as_ptr(&world))) {
        return;
    }
    let design = hand_over(&app.session.doc, &app.session.model);
    app.fieldcraft.handed = Some(Handed { world: Arc::downgrade(&world), design });
}

/// The faces selected in the view, by their lasting names.
fn picks(app: &SolveApp) -> Picks {
    let Some(Ok(design)) = app.fieldcraft.handed.as_ref().map(|h| h.design.as_ref()) else { return Picks::new() };
    let face = |sel: &Sel| match sel {
        Sel::Face { body, index, .. } => picked_face(design, body, *index),
        _ => None,
    };
    app.session.selection.iter().filter_map(face).collect()
}
