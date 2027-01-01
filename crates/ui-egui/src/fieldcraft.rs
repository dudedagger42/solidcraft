//! FieldCraft's simulations as a workspace (feature `fieldcraft`): its own ribbon over the open
//! design, and the study's panel with FieldCraft's own forms at the browser's place. Everything of FieldCraft in the window is in this
//! folder; what can be simulated is in `solidcraft-fieldcraft`.
//!
//! Nothing here runs before the workspace is first opened.
mod colours;
mod commands;
mod faces;
mod panel;
mod ribbon;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use cad_values::Vec3;
use solidcraft_engine::Sel;
use solidcraft_engine::doc::ModelState;
use solidcraft_fieldcraft::{Design, FieldValues, Picks, Reading, hand_over, picked_face};

pub(crate) use colours::{key, legend, mode, on};

use crate::SolveApp;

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
    logo: Some(solidcraft_fieldcraft::LOGO),
    place: crate::built_in_tools::Place::AddIn,
    families: &["fieldcraft"],
    commands: commands::COMMANDS,
    on_by_default: true,
    when_off: "fieldcraft.when_off",
    window: Some(&ribbon::WINDOW),
    enter,
    leave,
};

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    /// The open design ([`solidcraft_engine::Session::uid`]) that `panel`, `handed` and `painted` are of.
    of: u64,
    /// Those of the other open designs: each has a study and a result of its own.
    others: HashMap<u64, Own>,
    /// The design a command solves in.
    asked: Option<u64>,
    panel: panel::Panel,
    handed: Option<Handed>,
    painted: Option<colours::Painted>,
    /// The part is shown in its own colours, not the result's.
    plain: bool,
    /// The result's colours are the rainbow many know, not those every eye can tell apart.
    rainbow: bool,
    /// The highest value is marked in the view.
    mark: bool,
    /// The face whose field in the panel the pointer is on, lit in the view.
    lit: Vec<Sel>,
    /// What the panel selected last: no point in it was clicked.
    selected: Vec<Sel>,
    /// The panel was drawn since the workspace's last frame: what is lit is of now.
    panel_drawn: bool,
    /// The results given when the workspace was last drawn.
    seen: u64,
    /// Whether the browser, whose place the panel has, was hidden before.
    browser_was_hidden: bool,
}

/// What an open design has of its own, while another one is shown.
#[derive(Default)]
struct Own {
    panel: panel::Panel,
    handed: Option<Handed>,
    painted: Option<colours::Painted>,
}

/// Takes up the study of the design that is shown now, and lays the one before aside as it is.
fn turn_to_shown(app: &mut SolveApp) {
    let (shown, state) = (app.session.uid, &mut app.fieldcraft);
    if state.of == shown {
        return;
    }
    let own = state.others.remove(&shown).unwrap_or_default();
    let before = Own {
        panel: std::mem::replace(&mut state.panel, own.panel),
        handed: std::mem::replace(&mut state.handed, own.handed),
        painted: std::mem::replace(&mut state.painted, own.painted),
    };
    state.others.insert(std::mem::replace(&mut state.of, shown), before);
    state.lit.clear();
    // What came out meanwhile is no news that changes the ribbon's tab.
    state.panel.listen();
    state.seen = state.panel.results_given();
    if state.open {
        state.panel.begin();
    }
}

/// The study of the open design `of`, shown or not, with the design as it was handed over.
fn of_design(app: &mut SolveApp, of: u64) -> Option<(&mut panel::Panel, Option<&Handed>)> {
    let state = &mut app.fieldcraft;
    if state.of == of {
        return Some((&mut state.panel, state.handed.as_ref()));
    }
    state.others.get_mut(&of).map(|own| (&mut own.panel, own.handed.as_ref()))
}

/// Solves of designs not shown go on; the studies of closed designs go.
fn mind_others(app: &mut SolveApp) {
    if app.fieldcraft.others.is_empty() {
        return;
    }
    // The shown one too: its study is taken up only when FieldCraft is opened.
    let open: HashSet<u64> = app.docs.background().map(|session| session.uid).chain([app.session.uid]).collect();
    app.fieldcraft.others.retain(|of, _| open.contains(of));
    app.fieldcraft.others.values_mut().for_each(|own| own.panel.listen());
}

/// The open design `of` as its study knows it, when the setup names faces: asked just before the rebuilt design
/// takes its place, for [`rebuilt`].
pub(crate) fn before_rebuild(app: &SolveApp, of: u64) -> Option<Result<Arc<Design>, String>> {
    let state = &app.fieldcraft;
    let panel = if state.of == of { &state.panel } else { &state.others.get(&of)?.panel };
    let session = crate::documents::render_owner(app, of).filter(|_| panel.names_faces())?;
    Some(hand_over(&session.doc, &session.model))
}

/// The rebuilt design `to` took the place of `from`, which was shown while it was rebuilt: the setup goes on with
/// it. A result was of the old bodies, and a solve that runs too: they end.
pub(crate) fn rebuilt(app: &mut SolveApp, from: u64, to: u64, before: Option<Result<Arc<Design>, String>>) {
    if from == to {
        return;
    }
    let state = &mut app.fieldcraft;
    if state.of == from {
        state.of = to;
        state.panel.go_on_with_rebuilt(before);
        (state.handed, state.painted) = (None, None);
        state.lit.clear();
    } else if let Some(mut own) = state.others.remove(&from) {
        own.panel.go_on_with_rebuilt(before);
        state.others.insert(to, Own { panel: own.panel, ..Own::default() });
    }
}

/// The design as it was handed over, kept until the design changes.
struct Handed {
    /// The bodies it was made from. Held weakly: whether they are still the design's is all that is
    /// asked.
    world: Weak<ModelState>,
    design: Result<Arc<Design>, String>,
}

/// Shows the workspace: Design's own view under FieldCraft's ribbon, with the study's panel.
pub(crate) fn enter(app: &mut SolveApp) -> Result<(), String> {
    // A click picks a face here: a sketch tool would go on drawing. What it drew stays.
    crate::toolbar::finish_tool(app);
    // From a drawing or a render: faces are picked in the design.
    crate::workspace::enter(app, "design")?;
    turn_to_shown(app);
    app.fieldcraft.open = true;
    app.fieldcraft.panel.begin();
    app.fieldcraft.browser_was_hidden = !std::mem::replace(&mut app.ui.show_browser, true);
    app.fieldcraft.seen = app.fieldcraft.panel.results_given();
    Ok(())
}

/// Takes the colours away. A solve goes on and its result stays, for whoever comes back or reads it
/// from another workspace. The setup stays too.
pub(crate) fn leave(app: &mut SolveApp) {
    app.fieldcraft.open = false;
    if std::mem::take(&mut app.fieldcraft.browser_was_hidden) {
        app.ui.show_browser = false;
    }
    app.fieldcraft.painted = None;
    app.fieldcraft.lit.clear();
    if !app.fieldcraft.panel.busy() {
        app.fieldcraft.handed = None;
    }
}

/// Turned off, it keeps the setup alone: no solve, no result, no design.
fn rest_if_off(app: &mut SolveApp) {
    if (app.fieldcraft.handed.is_none() && app.fieldcraft.others.is_empty()) || crate::built_in_tools::is_on(&app.preferences, &TOOL) {
        return;
    }
    app.fieldcraft.panel.rest();
    app.fieldcraft.handed = None;
    for own in app.fieldcraft.others.values_mut() {
        own.panel.rest();
        (own.handed, own.painted) = (None, None);
    }
}

/// The workspace's part of a frame.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    rest_if_off(app);
    mind_others(app);
    if !app.fieldcraft.open {
        return;
    }
    let of_before = app.fieldcraft.of;
    hand_over_changes(app);
    if of_before != app.fieldcraft.of {
        ctx.request_repaint();
    }
    if !std::mem::take(&mut app.fieldcraft.panel_drawn) && !app.fieldcraft.lit.is_empty() {
        app.fieldcraft.lit.clear();
        ctx.request_repaint();
    }
    app.fieldcraft.panel.listen();
    // The person who waits for a solve sees what came out.
    let given = app.fieldcraft.panel.results_given();
    if std::mem::replace(&mut app.fieldcraft.seen, given) != given {
        crate::built_in_tools::window::show_tab(app, ribbon::RESULTS);
    }
    paint(app, ctx);
    mark(app, ctx);
}

/// The panel at the browser's place.
fn panel_contents(app: &mut SolveApp, ui: &mut egui::Ui) {
    hand_over_changes(app);
    let view = faces::view(app);
    let State { panel, handed, .. } = &mut app.fieldcraft;
    if let Some(handed) = handed {
        let wish = panel.show(ui, handed.design.as_ref().map_err(String::as_str), &view);
        faces::grant(app, ui.ctx(), wish);
    }
}

/// What to light up in the view beside the selection.
pub(crate) fn lit(app: &SolveApp) -> &[Sel] {
    &app.fieldcraft.lit
}

/// The field shown and its value where a face of the part was clicked.
fn clicked(app: &SolveApp) -> Option<(&FieldValues, Reading)> {
    let [sel @ Sel::Face { body, point, .. }] = app.session.selection.as_slice() else { return None };
    if app.fieldcraft.selected.as_slice() == std::slice::from_ref(sel) {
        return None;
    }
    let (outcome, field) = colours::shown_outcome(app).filter(|(outcome, field)| outcome.body == *body && field.unit.is_some())?;
    Some((field, outcome.nearest(field, [point.x, point.y, point.z])?.0))
}

/// Rings in the view where the shown field is highest, when that is asked for, and where a face was
/// clicked, each with its value.
fn mark(app: &SolveApp, ctx: &egui::Context) {
    if app.home.open {
        return;
    }
    if let Some(field) = colours::shown_field(app).filter(|_| app.fieldcraft.mark) {
        ring(app, ctx, field, field.highest);
    }
    if let Some((field, reading)) = clicked(app) {
        ring(app, ctx, field, reading);
    }
}

/// It may be on the side turned away: the ring is drawn over the part.
fn ring(app: &SolveApp, ctx: &egui::Context, field: &FieldValues, reading: Reading) {
    let [x, y, z] = reading.at;
    let Some(at) = app.viewport.rect.and_then(|rect| crate::viewport::projection(app, rect).to_screen(Vec3::new(x, y, z))) else { return };
    if !app.viewport.rect.is_some_and(|rect| rect.contains(at)) || crate::shell::covered(app, at) {
        return;
    }
    let t = solidcraft_theme::Tokens::get();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("fieldcraft_highest")));
    painter.circle_stroke(at, 6.0, egui::Stroke::new(2.0, t.accent));
    let text = colours::with_unit(field, reading.value);
    if text.is_empty() {
        return;
    }
    let galley = painter.layout_no_wrap(text, egui::FontId::proportional(t.font_small), t.text);
    let corner = at + egui::vec2(12.0, -galley.size().y - 6.0);
    painter.rect_filled(egui::Rect::from_min_size(corner, galley.size()).expand(4.0), 4.0, t.panel);
    painter.galley(corner, galley, t.text);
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
    turn_to_shown(app);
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
    if let Ok(design) = &design {
        app.fieldcraft.panel.check_faces(design);
    }
    app.fieldcraft.handed = Some(Handed { world: Arc::downgrade(&world), design });
}

/// The faces selected in the view, by their lasting names.
fn picks(app: &SolveApp) -> Picks {
    // The design just left is no measure for what is selected in this one.
    let handed = app.fieldcraft.handed.as_ref().filter(|_| app.fieldcraft.of == app.session.uid);
    let Some(Ok(design)) = handed.map(|h| h.design.as_ref()) else { return Picks::new() };
    let face = |sel: &Sel| match sel {
        Sel::Face { body, index, .. } => picked_face(design, body, *index),
        _ => None,
    };
    app.session.selection.iter().filter_map(face).collect()
}
