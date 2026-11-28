//! DM-4.4 prototype: the Move to Part window, and the History's choices for a design with parts.

use std::sync::Mutex;

use serde_json::json;

use crate::SolveApp;

struct Pending {
    bodies: Vec<String>,
    /// Index into the parts list; `None` is New Part.
    choice: Option<usize>,
    name: String,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// Opens Move to Part for `bodies`.
pub(crate) fn open(bodies: Vec<String>) {
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(Pending { bodies, choice: Some(0), name: String::new() });
    }
}

/// Draws the window while it is open.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Ok(mut guard) = PENDING.lock() else { return };
    let Some(pending) = guard.as_mut() else { return };
    let doc = &app.session.doc;
    let parts: Vec<(u64, String)> =
        doc.parts().into_iter().map(|p| (p, if p == 0 { doc.name.clone() } else { crate::timeline_fold::name(app, p) })).collect();
    let mut open = true;
    let mut ok = false;
    let mut cancel = false;
    egui::Window::new("Move to Part").id(egui::Id::unique("dm44_move_to_part")).collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
        let what = if pending.bodies.len() == 1 { pending.bodies[0].clone() } else { format!("{} bodies", pending.bodies.len()) };
        ui.label(format!("Move {what} to:"));
        // The parts, then New Part last.
        let mut options: Vec<&str> = parts.iter().map(|(_, name)| name.as_str()).collect();
        options.push("New Part");
        let mut at = pending.choice.unwrap_or(parts.len());
        crate::ui_kit::dropdown(ui, "dm44_move_to_part", &mut at, &options);
        pending.choice = (at < parts.len()).then_some(at);
        if pending.choice.is_none() {
            let label = solidcraft_ui_text::tr("ui.dm44_part_name");
            crate::ui_kit::row(ui, label, |ui| {
                crate::ui_kit::text_field(ui, &mut pending.name, label);
            });
        }
        ui.separator();
        ui.label("Brings its history when every feature that built it built only these bodies; otherwise transfers them at the marker.");
        ui.horizontal(|ui| {
            ok = crate::ui_kit::button(ui, "OK", crate::ui_kit::Button::Normal).clicked();
            cancel = crate::ui_kit::button(ui, "Cancel", crate::ui_kit::Button::Normal).clicked();
        });
    });
    if !(ok || cancel || !open) {
        return;
    }
    let Some(pending) = guard.take() else { return };
    drop(guard);
    if !ok {
        return;
    }
    let params = match pending.choice.and_then(|i| parts.get(i)) {
        Some((part, _)) => json!({ "bodies": pending.bodies, "part": part }),
        None => {
            let name = pending.name.trim();
            json!({ "bodies": pending.bodies, "new": true, "name": if name.is_empty() { serde_json::Value::Null } else { json!(name) } })
        }
    };
    match app.run("part.move_bodies", params) {
        Ok(out) if out["mode"] == "history" => {
            let n = out["features"].as_array().map_or(0, Vec::len);
            app.set_status(format!("Moved with its history ({n} features)"), false);
        }
        Ok(_) => app.set_status("Transferred at the marker: its earlier history stays in its old part", false),
        Err(e) => app.set_status(format!("Move to Part: {e}"), true),
    }
}

/// The vertical History grouped by part (DM-4.4): turning it on docks the History at the left, where
/// the vertical History draws each part as a node of its own tree (`timeline_left::part_nodes`);
/// turning it off puts the History back at the bottom.
pub(crate) fn set_part_tree(app: &mut SolveApp, on: bool) {
    app.tree.part_tree = on;
    // With parts the bottom History is the rows panel; the vertical History is the History itself.
    app.preferences.timeline_left = on;
    // The History opens again in the next frames (the rows panel held the bottom); it is placed then.
    PENDING_DOCK.with(|p| p.set(Some((if on { "left" } else { "bottom" }, 3))));
}

thread_local! {
    /// Where the History goes once it is open, and for how many more frames to place it.
    static PENDING_DOCK: std::cell::Cell<Option<(&'static str, u8)>> = const { std::cell::Cell::new(None) };
}

/// Places the History where the part tree option put it (outside the panels' own drawing).
fn apply_pending_dock(app: &mut SolveApp) {
    let Some((dock, left)) = PENDING_DOCK.with(std::cell::Cell::get) else { return };
    PENDING_DOCK.with(|p| p.set((left > 1).then_some((dock, left - 1))));
    if let Err(e) = app.run("view.history_layout", json!({ "dock": dock })) {
        app.set_status(format!("History layout: {e}"), true);
    }
}

thread_local! {
    static JOINTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a design with parts shows its joints in the History (hidden until asked for from the
/// History's menu). A design without parts shows them as it always has.
pub(crate) fn show_joints(app: &SolveApp) -> bool {
    !app.session.doc.has_parts() || JOINTS.with(std::cell::Cell::get)
}
pub(crate) fn set_show_joints(on: bool) {
    JOINTS.with(|j| j.set(on));
}

/// Whether a design with parts shows the bottom History as the part rows panel (DM-4.4 build 8):
/// always; its layout follows its height (`timeline::parts_rows`).
pub(crate) fn rows_panel(app: &SolveApp) -> bool {
    app.session.doc.has_parts()
}

/// The DM-4.4 choices in the History's menus: the joints and the part tree. The rows' layout has
/// no choice of its own: it follows the panel's height.
pub(crate) fn history_items(app: &SolveApp) -> Vec<crate::ui_kit::Item> {
    use crate::ui_kit::Item;
    if !app.session.doc.has_parts() {
        return Vec::new();
    }
    let joints = JOINTS.with(std::cell::Cell::get);
    let mut items = vec![Item::sep()];
    items.push(Item::action("ui.dm44Joints", if joints { "Hide Joints" } else { "Show Joints" }, "joint").with(json!({ "on": !joints })));
    // The vertical History (docked at the left) draws each part as a node of its tree.
    let on = app.preferences.timeline_left;
    let label = if on { "Show History as Rows" } else { "Group History by Part" };
    items.push(Item::action("ui.historyPartTree", label, "box").with(json!({ "on": !on })));
    items
}

/// The joint's owner: the innermost part holding both of its components, else the design (0). Most
/// joints are the main design's; a sub-assembly's own joints sit inside its node.
pub(crate) fn joint_owner(doc: &solidcraft_engine::doc::Document, joint: &solidcraft_engine::doc::joints::Joint) -> u64 {
    let parts_above = |occurrence: u64| -> Vec<u64> {
        let mut out = Vec::new();
        let mut c = doc.occurrences.iter().find(|o| o.id == occurrence).map_or(0, |o| o.component);
        for _ in 0..64 {
            let Some(comp) = doc.components.iter().find(|x| x.id == c) else { break };
            if comp.timeline {
                out.push(comp.id);
            }
            if comp.parent == 0 || comp.parent == comp.id {
                break;
            }
            c = comp.parent;
        }
        out
    };
    let a = parts_above(joint.a.part());
    let b = parts_above(joint.b.part());
    // A joint between a part and something outside it belongs above the part.
    a.into_iter()
        .find(|p| b.contains(p))
        .filter(|p| {
            let ca = doc.occurrences.iter().find(|o| o.id == joint.a.part()).map(|o| o.component);
            let cb = doc.occurrences.iter().find(|o| o.id == joint.b.part()).map(|o| o.component);
            ca != Some(*p) && cb != Some(*p)
        })
        .unwrap_or(0)
}

thread_local! {
    /// A height the rows panel asked for, kept per thread (each test's app is its own).
    static ROWS_HEIGHT: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
}

/// The rows panel asks to be this tall; applied before the next frame lays the panels out.
pub(crate) fn request_rows_height(width: f32, height: f32) {
    ROWS_HEIGHT.with(|h| h.set(Some((width, height))));
}

/// Applies a height the rows panel asked for (outside the panels' own drawing).
pub(crate) fn apply_rows_height(app: &mut SolveApp) {
    apply_pending_dock(app);
    expire_chip_hover(app);
    let Some((width, height)) = ROWS_HEIGHT.with(std::cell::Cell::take) else { return };
    let params = json!({
        "target": {"type": "instance", "id": "timeline-2d"},
        "size": {"width": width, "height": height},
        "thickness_only": true,
    });
    // The panel may be closed or elsewhere by now: nothing to resize then.
    let _ = app.run_panel_command("panel.resize", &params);
}

/// The part property that overrides a part's tag (Properties).
pub(crate) const TAG_PROPERTY: &str = "Tag";

/// The size characters of a tag: 0-9, then A-Z without I, L, O and U.
const SIZES: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A tag's letters from a name (Gabe's tag system): one word gives its first two letters
/// (Bracket: BR), two words their initials (Base Plate: BP), more words the first two initials.
pub(crate) fn tag_letters(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || c == '_' || c == '-').filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let letters: String = match words.as_slice() {
        [] => "PT".to_string(),
        [one] => one.chars().filter(|c| c.is_alphanumeric()).take(2).collect(),
        more => more.iter().take(2).filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).collect(),
    };
    letters.to_uppercase()
}

/// The size character for a part whose largest extent is `size` (model units, mm): one class per
/// doubling, from 4 mm (0) up.
pub(crate) fn size_char(size: f64) -> char {
    let class = if size.is_finite() && size > 0.0 { (size.log2().floor() - 2.0).clamp(0.0, (SIZES.len() - 1) as f64) as usize } else { 0 };
    SIZES[class] as char
}

thread_local! {
    /// Each part's size character once worked out, by design and part: a tag stays as it was first
    /// shown while the part changes or the marker hides its bodies.
    static SIZE_CLASS: std::cell::RefCell<std::collections::HashMap<(u64, u64), char>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The part's size character: its bodies' largest extent, kept once worked out.
fn part_size(app: &SolveApp, part: u64) -> Option<char> {
    let key = (app.session.uid, part);
    if let Some(c) = SIZE_CLASS.with(|m| m.borrow().get(&key).copied()) {
        return Some(c);
    }
    let bodies = crate::browser::bodies_of_component(app, part);
    if bodies.is_empty() {
        return None;
    }
    let world = crate::open_meshing::shown_world(app);
    let bounds = crate::viewport::body_bounds(app, &world)
        .iter()
        .filter(|(name, _)| bodies.contains(name))
        .fold(solidcraft_engine::geom::Aabb3::EMPTY, |a, (_, b)| a.union(b));
    if bounds.is_empty() {
        return None;
    }
    let (lo, hi) = (bounds.min, bounds.max);
    let size = (hi.x - lo.x).max(hi.y - lo.y).max(hi.z - lo.z);
    let c = size_char(size);
    SIZE_CLASS.with(|m| m.borrow_mut().insert(key, c));
    Some(c)
}

/// The part's tag (DM-4.4 build 8): its letters and size character, `×N` when it is placed N
/// times; or the tag its Tag property sets.
pub(crate) fn tag(app: &SolveApp, part: u64) -> String {
    let doc = &app.session.doc;
    let component = doc.components.iter().find(|c| c.id == part);
    if let Some(own) = component.and_then(|c| c.properties.get(TAG_PROPERTY)).map(|t| t.trim()).filter(|t| !t.is_empty()) {
        return own.to_string();
    }
    let name = match component {
        Some(c) => c.name.as_str(),
        None if doc.name.is_empty() => "Design",
        None => doc.name.as_str(),
    };
    let mut tag = tag_letters(name);
    tag.extend(part_size(app, part));
    let placed = if part == 0 { 1 } else { doc.occurrences.iter().filter(|o| o.component == part).count() };
    if placed > 1 {
        tag.push_str(&format!("\u{d7}{placed}"));
    }
    tag
}

/// A placement's tag in the Browser: its part's tag without the count, `|` after it when the
/// placement is a mirror image of the part.
pub(crate) fn placement_tag(app: &SolveApp, component: u64, occurrence: u64) -> String {
    let doc = &app.session.doc;
    let mut tag = tag(app, component);
    if let Some(at) = tag.find('\u{d7}') {
        tag.truncate(at);
    }
    let mirrored = doc.occurrences.iter().find(|o| o.id == occurrence).is_some_and(|o| {
        let m = o.transform;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        det < 0.0
    });
    if mirrored && !tag.ends_with('|') {
        tag.push('|');
    }
    tag
}

/// `ui.dm44 {joints?, part_tree?, rows?, pin?}` (control port, prototype): shows the joints or
/// the part tree; `rows` sets the rows panel's format (1: one bar, labels inline; 2: labels
/// above; 3 or more: that many part rows), animated as a drag's release is; `pin` holds the
/// panel's content at a height (a number) without snapping, or lets it go (null). Returns them.
pub(crate) fn control(app: &mut SolveApp, p: &serde_json::Value) -> serde_json::Value {
    if let Some(on) = p["joints"].as_bool() {
        set_show_joints(on);
    }
    if let Some(on) = p["part_tree"].as_bool() {
        set_part_tree(app, on);
    }
    if let Some(rows) = p["rows"].as_u64() {
        crate::timeline::parts_rows::set_format(app, rows as usize);
    }
    match &p["pin"] {
        serde_json::Value::Null if p.get("pin").is_some() => crate::timeline::parts_rows::pin(None),
        v => {
            if let Some(h) = v.as_f64() {
                crate::timeline::parts_rows::pin(Some(h as f32));
            }
        }
    }
    if let Some(part) = p["push"].as_u64() {
        crate::part_sync::ask_push(app, part);
    }
    let rows = crate::timeline::parts_rows::rows(app);
    let tags: Vec<serde_json::Value> = rows.iter().map(|(part, name, _)| json!({ "part": part, "name": name, "tag": tag(app, *part) })).collect();
    json!({
        "joints": JOINTS.with(std::cell::Cell::get),
        "part_tree": app.preferences.timeline_left,
        "format": crate::timeline::parts_rows::format_state(),
        "tags": tags,
        "sync": crate::part_sync::state(),
    })
}

/// What the part rows and the one bar read once per frame: the part in focus (active, or picked in
/// the Browser), whose chips stay bright while the others' dim, and the part whose Browser row is
/// under the pointer, whose chips light up.
pub(crate) struct Cues {
    focus: Option<u64>,
    lit: Option<u64>,
}

impl Cues {
    pub(crate) fn of(app: &SolveApp, pointer: Option<egui::Pos2>) -> Self {
        let doc = &app.session.doc;
        let parts: Vec<u64> = crate::timeline::parts_rows::rows(app).into_iter().map(|(part, ..)| part).collect();
        let active = doc.part_of(app.session.active_component);
        let picked = match app.tree.picked_components.as_slice() {
            [one] => doc.part_of(*one),
            _ => 0,
        };
        let focus = [active, picked].into_iter().find(|p| *p != 0);
        // A Browser row under the pointer lights its part's chips.
        let over_browser = app.shell.browser.zip(pointer).is_some_and(|(rect, at)| rect.contains(at));
        // The design's own part (0) holds every body, so the parts are searched first.
        let lit = (over_browser && !app.viewport.hover_bodies.is_empty())
            .then(|| {
                parts
                    .iter()
                    .copied()
                    .filter(|part| *part != 0)
                    .find(|part| {
                        let bodies = crate::browser::bodies_of_component(app, *part);
                        app.viewport.hover_bodies.iter().any(|b| bodies.contains(b))
                    })
                    .or_else(|| parts.contains(&0).then_some(0))
            })
            .flatten();
        Cues { focus, lit }
    }

    /// Whether a chip of `part` is drawn lit (its Browser row is under the pointer).
    pub(crate) fn lit(&self, part: u64) -> bool {
        self.lit == Some(part)
    }

    /// Whether `part` is outside the part in focus: its chips and label are dimmed.
    pub(crate) fn dims(&self, part: u64) -> bool {
        self.focus.is_some_and(|f| f != part)
    }

    /// Dims a chip of `part` drawn at `rect` when another part is in focus.
    pub(crate) fn after(&self, p: &egui::Painter, rect: egui::Rect, part: u64) {
        if self.dims(part) {
            let t = solidcraft_theme::Tokens::get();
            p.rect_filled(rect.expand(1.0), 4.0, t.timeline.gamma_multiply(0.62));
        }
    }
}

thread_local! {
    /// The part of the chip under the pointer, and the bodies this lit for it in the view.
    static CHIP_PART: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static CHIP_BODIES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The History reported its hovered chip since the last frame began.
    static CHIP_SEEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// At each frame's start: a chip hover the History did not report last frame (it is hidden,
/// docked elsewhere or narrowed) is taken back.
fn expire_chip_hover(app: &mut SolveApp) {
    if !CHIP_SEEN.with(|c| c.replace(false)) && chip_hover_part().is_some() {
        chip_hover(app, None);
        CHIP_SEEN.with(|c| c.set(false));
    }
}

/// The part whose chip (or label) is under the pointer in the History (its Browser row is lit).
pub(crate) fn chip_hover_part() -> Option<u64> {
    CHIP_PART.with(std::cell::Cell::get)
}

/// A chip of `part` is under the pointer in the History (or none is): its part's row is lit in
/// the Browser and its bodies in the view. Only the bodies this lit are taken back.
pub(crate) fn chip_hover(app: &mut SolveApp, part: Option<u64>) {
    CHIP_SEEN.with(|c| c.set(true));
    // The same part still hovered keeps what it lit; nothing hovered and nothing lit is done.
    if part == chip_hover_part() {
        return;
    }
    let old = CHIP_BODIES.with(|b| std::mem::take(&mut *b.borrow_mut()));
    app.viewport.hover_bodies.retain(|b| !old.contains(b));
    CHIP_PART.with(|c| c.set(part));
    // The design's own part holds every body: only a part of its own lights its bodies.
    let Some(part) = part.filter(|p| *p != 0) else { return };
    let mut added = Vec::new();
    for body in crate::browser::bodies_of_component(app, part) {
        if !app.viewport.hover_bodies.contains(&body) {
            app.viewport.hover_bodies.push(body.clone());
            added.push(body);
        }
    }
    CHIP_BODIES.with(|b| *b.borrow_mut() = added);
}
