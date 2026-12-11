//! The sketch drawing menu's variant rows: while a shape is under way, a right-click lists the
//! running tool's sibling variants at the top of the menu, so a wrong pick can be switched
//! without starting over.
//!
//! The rows are the ribbon dropdown's own entries: [`crate::sketch_families::FAMILIES`] is the
//! one table both read, so a variant added there shows in both places. The running one is
//! checked. Picking another starts it as the dropdown does (it becomes the family's remembered
//! variant) and carries over the points already placed where they still mean the same thing.
//!
//! Which points a switch keeps (the first point is what the first click placed):
//!
//! | Family | Switch | Kept |
//! |---|---|---|
//! | Rectangle | 2-Point, 3-Point, Rounded: any one to another | the first corner |
//! | Rectangle | Center, Edge Center: to or from any variant | nothing (the first click is a centre or an edge's middle, not a corner) |
//! | Circle | 2-Point, 3-Point: one to the other | the first point (a point on the circle) |
//! | Circle | Center Diameter: to or from any variant | nothing (its first click is the centre) |
//! | Circle | 2-Tangent, 3-Tangent | not reachable: they pick curves and a right-click there still ends the tool |
//! | Polygon | Inscribed, Circumscribed: one to the other | the centre |
//! | Polygon | Edge: to or from any variant | nothing (its first click is an edge end) |
//! | Spline | Fit Point, Control Point, Control Point (Degree 5): any | every point placed |
//! | Arc, Slot, Line | any | nothing (the first click means something different in each variant) |
//!
//! "Nothing" restarts the tool cleanly with no point placed. A Line chain's segments already
//! drawn stay in the sketch; only the point waiting for the next click is dropped.

use serde_json::json;

use crate::SolveApp;
use crate::context_menu::cmd;
use crate::ui_kit::Item;

/// The id prefix of a variant row; the rest is the command id.
pub(crate) const ROW: &str = "ui.sketchVariant:";

/// The family of the tool a right-click found drawing a shape.
fn running_family(app: &SolveApp) -> Option<&'static crate::sketch_families::Family> {
    if !crate::tools::drawing_shape(app) {
        return None;
    }
    crate::sketch_families::family(app.tool.as_ref()?.cmd)
}

/// The rows for the top of the menu, with a separator after them; empty when the running tool has
/// no variants.
pub(crate) fn items(app: &SolveApp) -> Vec<Item> {
    let (Some(family), Some(tool)) = (running_family(app), app.tool.as_ref()) else { return Vec::new() };
    let mut rows: Vec<Item> = family
        .commands
        .iter()
        .filter_map(|id| solidcraft_engine::find_command(id))
        .map(|spec| {
            let mut row = cmd(app, spec.id, spec.label);
            row.id = format!("{ROW}{}", spec.id);
            row.params = Some(json!({ "command": spec.id }));
            row.shortcut.clear();
            row.checked = Some(spec.id == tool.cmd);
            row
        })
        .collect();
    if rows.len() < 2 {
        return Vec::new();
    }
    rows.push(Item::sep());
    rows
}

/// How many of the placed points `from` hands on to `to`; see the table above.
pub(crate) fn kept_points(from: &str, to: &str, placed: usize) -> usize {
    #[derive(PartialEq)]
    enum First {
        Corner,
        OnCircle,
        PolygonCentre,
    }
    fn first(cmd: &str) -> Option<First> {
        match cmd {
            "sketch.rectangle.two_point" | "sketch.rectangle.three_point" | "sketch.rectangle.rounded" => Some(First::Corner),
            "sketch.circle.two_point" | "sketch.circle.three_point" => Some(First::OnCircle),
            "sketch.polygon.inscribed" | "sketch.polygon.circumscribed" => Some(First::PolygonCentre),
            _ => None,
        }
    }
    let spline = |c: &str| c.starts_with("sketch.spline.");
    if from == to {
        placed
    } else if spline(from) && spline(to) {
        placed
    } else if first(from).is_some() && first(from) == first(to) {
        placed.min(1)
    } else {
        0
    }
}

/// Switch the running tool to another variant of its family, keeping the points
/// [`kept_points`] allows.
pub(crate) fn switch(app: &mut SolveApp, to: &str) {
    let Some(tool) = app.tool.as_ref() else { return };
    let from = tool.cmd;
    let same_family = matches!((crate::sketch_families::family(from), crate::sketch_families::family(to)), (Some(a), Some(b)) if a.label == b.label);
    if !same_family || from == to {
        return;
    }
    let keep = kept_points(from, to, tool.pts.len());
    let pts: Vec<_> = tool.pts.iter().take(keep).cloned().collect();
    let lined: Vec<_> = tool.lined.iter().take(keep).cloned().collect();
    app.start(to);
    if pts.is_empty() {
        return;
    }
    if let Some(t) = app.tool.as_mut().filter(|t| t.cmd == to) {
        t.pts = pts;
        t.lined = lined;
    }
}
