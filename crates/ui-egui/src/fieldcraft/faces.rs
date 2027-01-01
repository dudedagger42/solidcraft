//! The faces of a setup as a person sees them: "right side of Bar" in place of a face's lasting name,
//! lit up in the view while the pointer is on its field, and taken by the next click on a face.
use std::sync::{Arc, Weak};

use cad_values::Vec3;
use serde_json::{Map, Value};
use solidcraft_engine::Sel;
use solidcraft_fieldcraft::forms::fields;
use solidcraft_fieldcraft::schema::{self, Field, Kind, Side3};
use solidcraft_fieldcraft::{Design, DisplaySystem, Picks, ROW_NAME, flat_faces};
use solidcraft_viewport::StandardView;

use crate::SolveApp;
use crate::ui_kit::{self, BackingTooltipExt as _};

/// A face of the design: its body and its index there.
pub(super) type Face = (String, usize);

/// What the view has for the panel.
pub(super) struct View {
    /// The faces selected.
    pub picks: Picks,
    /// Out of the left, right, front, back, bottom and top side, as the standard views have them.
    sides: [Vec3; 6],
    /// The value of the field shown where a face was clicked, with its unit.
    pub here: Option<String>,
    /// FieldCraft's logo, for the panel's first line.
    pub logo: Option<egui::TextureId>,
}

/// What the panel wants of the view.
#[derive(Default)]
pub(super) struct Wish {
    /// The faces whose field or row the pointer is on.
    pub lit: Vec<Face>,
    /// Select these faces and nothing else.
    pub select: Option<Vec<Face>>,
}

/// What happened in a face's field.
pub(super) enum Act {
    /// It was clicked with a face in it: show which one.
    Show(usize),
    /// It was clicked with none in it.
    Pick,
    /// The face in this place of its row was taken out.
    TakeOut(usize),
    /// The whole row was.
    Remove,
    /// The row was opened or folded.
    Fold,
    /// Another face was asked for.
    Add,
    /// Another row was asked for.
    AddRow,
}

/// A row of a setup's field that has faces. A field of one face is one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub key: &'static str,
    pub row: usize,
}

/// How a field of a form takes faces.
#[derive(Clone, Copy)]
pub(super) enum Takes {
    One,
    /// Rows with these fields, one of them (the second here) the list of the row's faces: a support, a
    /// load.
    Rows(&'static [Field], &'static Field),
}

fn is_a_face(field: &Field) -> bool {
    matches!(field.kind, Kind::Topology { entity: Side3::Face, .. })
}

/// How `field` takes faces; `None` when it is about something else.
pub(super) fn takes(field: &Field) -> Option<Takes> {
    match field.kind {
        Kind::Rows { fields, .. } => {
            let list = fields.iter().find(|field| matches!(field.kind, Kind::List { item, .. } if is_a_face(item)));
            list.map(|list| Takes::Rows(fields, list))
        }
        _ => is_a_face(field).then_some(Takes::One),
    }
}

/// The kinds a row with these fields can be of.
pub(super) fn kinds(fields: &'static [Field]) -> &'static [schema::Variant] {
    fields.iter().find_map(|field| if let Kind::Variants { variants, .. } = field.kind { Some(variants) } else { None }).unwrap_or_default()
}

/// A row nothing is filled in yet.
pub(super) fn fresh(fields: &[Field]) -> Map<String, Value> {
    match schema::prefill(fields, &Value::Object(Map::new())) {
        Value::Object(row) => row,
        _ => Map::new(),
    }
}

fn in_list(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The names of the faces `field` has in `setup`, row by row.
pub(super) fn named(field: &Field, setup: &Map<String, Value>) -> Vec<Vec<String>> {
    let value = setup.get(field.key);
    match takes(field) {
        None => Vec::new(),
        Some(Takes::One) => vec![value.and_then(Value::as_str).map(str::to_owned).into_iter().collect()],
        Some(Takes::Rows(_, faces)) => value.and_then(Value::as_array).into_iter().flatten().map(|row| in_list(row.get(faces.key))).collect(),
    }
}

/// Row `row` of the list under `key`, with those before it, which are made `fresh` where there are none.
pub(super) fn row_mut<'a>(setup: &'a mut Map<String, Value>, key: &str, row: usize, fields: &[Field]) -> Option<&'a mut Map<String, Value>> {
    let list = setup.entry(key).or_insert_with(|| Value::Array(Vec::new()));
    if !list.is_array() {
        *list = Value::Array(Vec::new());
    }
    let list = list.as_array_mut()?;
    while list.len() <= row {
        list.push(Value::Object(fresh(fields)));
    }
    list.get_mut(row)?.as_object_mut()
}

/// Puts the face `name` in row `row` of `field`, in the place of the one there when it takes one only.
/// `false` when the row has it already.
pub(super) fn put(field: &Field, setup: &mut Map<String, Value>, row: usize, name: &str) -> bool {
    match takes(field) {
        Some(Takes::One) => {
            setup.insert(field.key.to_owned(), name.into());
        }
        Some(Takes::Rows(fields, faces)) => {
            let Some(row) = row_mut(setup, field.key, row, fields) else { return true };
            let mut list = in_list(row.get(faces.key));
            if list.iter().any(|other| other == name) {
                return false;
            }
            list.push(name.to_owned());
            row.insert(faces.key.to_owned(), list.into());
        }
        None => {}
    }
    true
}

/// Takes the face in place `at` out of row `row` of `field`; nothing when that place is only asked for.
/// Returns whether the row waits for a face now. What belongs to the faces stays.
pub(super) fn take_out(field: &Field, setup: &mut Map<String, Value>, row: usize, at: usize) -> bool {
    let Some(Takes::Rows(_, faces)) = takes(field) else {
        setup.remove(field.key);
        return true;
    };
    let list = setup.get_mut(field.key).and_then(Value::as_array_mut);
    let Some(row) = list.and_then(|list| list.get_mut(row)).and_then(Value::as_object_mut) else { return true };
    let mut left = in_list(row.get(faces.key));
    if at < left.len() {
        left.remove(at);
    }
    let none = left.is_empty();
    if none {
        row.remove(faces.key);
    } else {
        row.insert(faces.key.to_owned(), left.into());
    }
    none
}

/// Takes row `row` out of `field`.
pub(super) fn remove_row(field: &Field, setup: &mut Map<String, Value>, row: usize) {
    if let Some(list) = setup.get_mut(field.key).and_then(Value::as_array_mut) {
        if row < list.len() {
            list.remove(row);
        }
        if list.is_empty() {
            setup.remove(field.key);
        }
    }
}

/// The rows `field` has in `setup`.
pub(super) fn rows(field: &Field, setup: &Map<String, Value>) -> Vec<Map<String, Value>> {
    setup.get(field.key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object).cloned().collect()
}

/// What row `at` of `rows` is called: the name it was given, or its kind and number.
pub(super) fn title(field: &Field, fields: &'static [Field], rows: &[Map<String, Value>], at: usize) -> String {
    let of = |row: &Map<String, Value>| {
        let kind = kinds(fields).iter().find(|kind| row.get("kind").and_then(Value::as_str) == Some(kind.tag));
        kind.map_or(field.label, |kind| kind.label)
    };
    let Some(row) = rows.get(at) else { return field.label.to_owned() };
    match row.get(ROW_NAME).and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => name.to_owned(),
        None => format!("{} {}", of(row), rows.iter().take(at + 1).filter(|other| of(other) == of(row)).count()),
    }
}

/// How large what a row does is: "5000 N, −Z", "2 MPa". `None` for a row without a size.
pub(super) fn size(fields: &'static [Field], row: &Map<String, Value>, units: &DisplaySystem) -> Option<String> {
    let kind = kinds(fields).iter().find(|kind| row.get("kind").and_then(Value::as_str) == Some(kind.tag));
    let sized = |field: &&Field| matches!(field.kind, Kind::Number { .. } | Kind::Vector { .. });
    let field = kind.map_or(fields, |kind| kind.fields).iter().find(sized)?;
    let value = row.get(field.key)?;
    let plain = |x: f64| x.to_string().replace('-', "−");
    let parts: Vec<f64> =
        value.as_array().map_or_else(|| value.as_f64().into_iter().collect(), |list| list.iter().filter_map(Value::as_f64).collect());
    let mut acting = parts.iter().zip(["X", "Y", "Z"]).filter(|(part, _)| **part != 0.0);
    let (number, along) = match (value.is_array(), acting.next(), acting.next()) {
        (true, Some((part, axis)), None) => (plain(part.abs()), format!(", {}{axis}", if *part < 0.0 { "−" } else { "+" })),
        (true, ..) => (format!("({})", parts.iter().map(|part| plain(*part)).collect::<Vec<_>>().join(", ")), String::new()),
        (false, ..) => (plain(*parts.first()?), String::new()),
    };
    Some(match field.unit_label(units) {
        Some(unit) => format!("{number} {unit}{along}"),
        None => format!("{}: {number}{along}", field.label),
    })
}

/// The face called `name` of `body`. Two faces of one name are none: which is meant is not known.
pub(super) fn index_of(design: &Design, body: &str, name: &str) -> Option<usize> {
    let mut called = design.body(body).into_iter().flat_map(|shape| shape.faces().iter().enumerate()).filter(|(_, face)| face.name == name);
    called.next().filter(|_| called.next().is_none()).map(|(index, _)| index)
}

/// The places of these faces of `body`, those that are still there.
pub(super) fn places(design: &Design, body: &str, names: &[String]) -> Vec<Face> {
    names.iter().filter_map(|name| Some((body.to_owned(), index_of(design, body, name)?))).collect()
}

/// Where a row acts: its one face in words, or how many there are.
pub(super) fn whereabouts(known: &mut Known, design: &Arc<Design>, view: &View, body: &str, names: &[String]) -> String {
    match names {
        [] => tr!("fieldcraft.click_a_face").to_owned(),
        [name] => index_of(design, body, name).map_or_else(|| tr!("fieldcraft.face_gone").to_owned(), |index| known.words(design, body, index, view)),
        _ => tr!("fieldcraft.faces_of", count = &names.len().to_string(), body = body),
    }
}

/// A row in one line: what it is, and what is said of it. Opened, its fields are under it.
pub(super) fn headline(ui: &mut egui::Ui, (title, says): (&str, &str), open: bool, handle: &str) -> (bool, Option<Act>) {
    let draw = |ui: &mut egui::Ui| {
        let text = if says.is_empty() { title.to_owned() } else { format!("{title} · {says}") };
        let tip = if open { tr!("fieldcraft.fold_row") } else { tr!("fieldcraft.open_row") };
        let line =
            ui_kit::selection_field(ui, &text, ui_kit::Selection { active: open, filled: true }).backing_on_hover_text(format!("{text}\n{tip}"));
        line.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &text));
        crate::scenario::publish_target(handle, line.rect);
        let t = solidcraft_theme::Tokens::get();
        let at = egui::pos2(line.rect.right() - t.space_24 / 2.0, line.rect.center().y);
        let square = egui::Rect::from_center_size(at, egui::Vec2::splat(t.space_16));
        let out = ui_kit::icon_button_at(ui, square, "close", tr!("fieldcraft.remove_row")).clicked();
        crate::scenario::publish_target(&format!("{handle}:remove"), square);
        let act = if out { Some(Act::Remove) } else { line.clicked().then_some(Act::Fold) };
        (line.contains_pointer(), act)
    };
    ui.push_id(handle, draw).inner
}

/// Gives the faces of `field` the names `new` says; those it says nothing of keep theirs.
pub(super) fn rename(field: &Field, setup: &mut Map<String, Value>, new: impl Fn(&str) -> Option<String>) {
    let change = |name: &mut Value| {
        if let Some(new) = name.as_str().and_then(&new) {
            *name = new.into();
        }
    };
    match takes(field) {
        None => {}
        Some(Takes::One) => setup.get_mut(field.key).into_iter().for_each(change),
        Some(Takes::Rows(_, faces)) => {
            let rows = setup.get_mut(field.key).and_then(Value::as_array_mut).into_iter().flatten();
            rows.filter_map(|row| row.get_mut(faces.key)?.as_array_mut()).flatten().for_each(change);
        }
    }
}

/// Whether a face of `body` is the same in two states of a design that is the same but for its rebuild. A name that
/// follows the history says so by itself; one worked out from the shape only where the face is where it was.
pub(super) fn is_same((before, then): (&Design, usize), (after, now): (&Design, usize), body: &str) -> bool {
    let exact = |design: &Design, index: usize| design.body(body).and_then(|body| body.faces().get(index)).is_some_and(|face| face.exact);
    if exact(before, then) && exact(after, now) {
        return true;
    }
    is_in_the_same_place((before, then), (after, now), body)
}

pub(super) fn is_in_the_same_place((before, then): (&Design, usize), (after, now): (&Design, usize), body: &str) -> bool {
    place(before, body, then).zip(place(after, body, now)).is_some_and(|(then, now)| then.is_at(&now))
}

/// Where a face is and which way it looks.
struct Place {
    low: [f64; 3],
    high: [f64; 3],
    /// Its area times the direction it looks in on the whole, and its area.
    out: [f64; 3],
    area: f64,
    /// How far its points may be off.
    off: f64,
}

fn place(design: &Design, body: &str, index: usize) -> Option<Place> {
    let shape = design.body(body)?;
    let off = (shape.size().ok()? * 1e-4).max(1e-4);
    let mesh = shape.tessellate(off).ok()?;
    let mut place = Place { low: [f64::INFINITY; 3], high: [f64::NEG_INFINITY; 3], out: [0.0; 3], area: 0.0, off };
    for (triangle, _) in mesh.triangles.iter().zip(&mesh.tri_face).filter(|(_, face)| **face as usize == index) {
        let [a, b, c] = triangle.map(|at| mesh.positions.get(at as usize).copied().unwrap_or_default());
        for p in [a, b, c] {
            place.low = std::array::from_fn(|k| place.low[k].min(p[k]));
            place.high = std::array::from_fn(|k| place.high[k].max(p[k]));
        }
        let (p, q): ([f64; 3], [f64; 3]) = (std::array::from_fn(|k| b[k] - a[k]), std::array::from_fn(|k| c[k] - a[k]));
        let out: [f64; 3] = std::array::from_fn(|k| 0.5 * (p[(k + 1) % 3] * q[(k + 2) % 3] - p[(k + 2) % 3] * q[(k + 1) % 3]));
        place.out = std::array::from_fn(|k| place.out[k] + out[k]);
        place.area += out.iter().map(|o| o * o).sum::<f64>().sqrt();
    }
    (place.area > 0.0).then_some(place)
}

impl Place {
    fn is_at(&self, other: &Self) -> bool {
        let off = 3.0 * self.off.max(other.off);
        let near = |a: [f64; 3], b: [f64; 3], off: f64| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= off);
        let share = 0.02 * self.area.max(other.area);
        near(self.low, other.low, off)
            && near(self.high, other.high, off)
            && near(self.out, other.out, share)
            && (self.area - other.area).abs() <= share
    }
}

/// Takes every face out of `field`. What belongs to them stays: a force on one body's faces is as good
/// for those of another.
pub(super) fn clear(field: &Field, setup: &mut Map<String, Value>) {
    let Some(takes) = takes(field) else { return };
    let Takes::Rows(fields, faces) = takes else {
        setup.remove(field.key);
        return;
    };
    let Some(list) = setup.get_mut(field.key).and_then(Value::as_array_mut) else { return };
    let bare = fresh(fields);
    for row in list.iter_mut().filter_map(Value::as_object_mut) {
        row.remove(faces.key);
    }
    list.retain(|row| row.as_object().is_some_and(|row| *row != bare));
    if list.is_empty() {
        setup.remove(field.key);
    }
}

pub(super) fn view(app: &SolveApp) -> View {
    let out_of = |side| {
        let mut camera = app.cam;
        camera.set_view(side);
        camera.basis().2
    };
    let sides =
        [StandardView::Left, StandardView::Right, StandardView::Front, StandardView::Back, StandardView::Bottom, StandardView::Top].map(out_of);
    let here = super::clicked(app).map(|(field, reading)| super::colours::with_unit(field, reading.value));
    View { picks: super::picks(app), sides, here, logo: crate::built_in_tools::tool_logo(app, super::ID) }
}

/// Which way the faces of the body asked about last look.
#[derive(Default)]
pub(super) struct Known {
    of: Option<(Weak<Design>, String)>,
    normals: Vec<Option<[f64; 3]>>,
}

impl Known {
    /// Face `index` of `body` in words: the side it is, when it is the only face there.
    fn words(&mut self, design: &Arc<Design>, body: &str, index: usize, view: &View) -> String {
        if !self.of.as_ref().is_some_and(|(of, name)| std::ptr::eq(of.as_ptr(), Arc::as_ptr(design)) && name == body) {
            self.normals = flat_faces(design, body);
            self.of = Some((Arc::downgrade(design), body.to_owned()));
        }
        let looks = |normal: &[f64; 3], side: &Vec3| normal[0] * side.x + normal[1] * side.y + normal[2] * side.z > 0.99;
        let normal = self.normals.get(index).copied().flatten();
        let side = normal.and_then(|normal| view.sides.iter().position(|side| looks(&normal, side)));
        let alone = |side: &usize| view.sides.get(*side).is_some_and(|side| self.normals.iter().flatten().filter(|n| looks(n, side)).count() == 1);
        match side.filter(alone) {
            Some(0) => tr!("fieldcraft.side_left", body = body),
            Some(1) => tr!("fieldcraft.side_right", body = body),
            Some(2) => tr!("fieldcraft.side_front", body = body),
            Some(3) => tr!("fieldcraft.side_back", body = body),
            Some(4) => tr!("fieldcraft.side_bottom", body = body),
            Some(5) => tr!("fieldcraft.side_top", body = body),
            _ => tr!("fieldcraft.side_none", body = body),
        }
    }
}

/// A face's field: what is said of it, and what it does.
pub(super) struct Chip<'a> {
    pub label: &'a str,
    pub help: &'a str,
    pub required: bool,
    /// For scripts and tests.
    pub handle: String,
    /// Which face of its row it has.
    pub at: usize,
    /// The next face clicked in the view goes in it.
    pub waiting: bool,
    /// It can be taken away with no face in it, too: the row has others.
    pub spare: bool,
}

/// The field of the setup's face `name`, which is on `body`. Also the face the pointer is on.
pub(super) fn row(
    ui: &mut egui::Ui,
    style: &fields::Style,
    look: &Chip<'_>,
    (body, name): (&str, &str),
    (known, design, view): (&mut Known, &Arc<Design>, &View),
) -> (Option<usize>, Option<Act>) {
    let index = index_of(design, body, name);
    let (text, tip) = match index {
        Some(index) => {
            let words = known.words(design, body, index, view);
            let tip = format!("{words}\n{name}");
            (words, tip)
        }
        None if name.is_empty() => {
            let text = if look.waiting { tr!("fieldcraft.click_a_face") } else { tr!("fieldcraft.no_face") };
            (text.to_owned(), tr!("fieldcraft.no_face_tip").to_owned())
        }
        None => (tr!("fieldcraft.face_gone").to_owned(), name.to_owned()),
    };
    let filled = !name.is_empty();
    let draw = |ui: &mut egui::Ui| {
        let chip = ui_kit::selection_field(ui, &text, ui_kit::Selection { active: look.waiting, filled }).backing_on_hover_text(tip);
        chip.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), look.label);
            info.current_text_value = Some(text.clone());
            info
        });
        crate::scenario::publish_target(&look.handle, chip.rect);
        let t = solidcraft_theme::Tokens::get();
        let mut out = false;
        if filled || look.spare {
            let at = egui::pos2(chip.rect.right() - t.space_24 / 2.0, chip.rect.center().y);
            let square = egui::Rect::from_center_size(at, egui::Vec2::splat(t.space_16));
            out = ui_kit::icon_button_at(ui, square, "close", tr!("fieldcraft.take_out")).clicked();
            crate::scenario::publish_target(&format!("{}:remove", look.handle), square);
        }
        let act = match index {
            _ if out => Some(Act::TakeOut(look.at)),
            Some(index) if chip.clicked() => Some(Act::Show(index)),
            _ if chip.clicked() => Some(Act::Pick),
            _ => None,
        };
        (index.filter(|_| chip.contains_pointer()), act)
    };
    // The first one has the label, the others are in line with it.
    if look.at == 0 {
        return fields::row(ui, style, look.label, look.required, look.help, |ui| ui.push_id(&look.handle, draw).inner);
    }
    let line = |ui: &mut egui::Ui| {
        ui.add_space(style.label_width + ui.spacing().item_spacing.x);
        ui.push_id(&look.handle, draw).inner
    };
    ui.horizontal(line).inner
}

/// A small button under the fields: another face, another row. Returns whether it was clicked.
pub(super) fn add_button(ui: &mut egui::Ui, style: &fields::Style, (label, tip): (&str, &str), handle: &str) -> bool {
    let draw = |ui: &mut egui::Ui| {
        ui.add_space(style.label_width + ui.spacing().item_spacing.x);
        let add = ui_kit::button(ui, label, ui_kit::Button::Small).backing_on_hover_text(tip);
        crate::scenario::publish_target(handle, add.rect);
        add.clicked()
    };
    ui.horizontal(|ui| ui.push_id(handle, draw).inner).inner
}

/// Selects these faces in the view, and nothing else.
pub(super) fn select(app: &mut SolveApp, ctx: &egui::Context, faces: &[Face]) {
    app.session.selection = faces.iter().filter_map(|face| in_view(app, face)).collect();
    app.fieldcraft.selected.clone_from(&app.session.selection);
    ctx.request_repaint();
}

/// Does what the panel wants of the view.
pub(super) fn grant(app: &mut SolveApp, ctx: &egui::Context, wish: Wish) {
    if let Some(faces) = wish.select {
        select(app, ctx, &faces);
    }
    let lit: Vec<Sel> = wish.lit.iter().filter_map(|face| in_view(app, face)).collect();
    app.fieldcraft.panel_drawn = true;
    if app.fieldcraft.lit != lit {
        app.fieldcraft.lit = lit;
        // The view may have been drawn before the panel.
        ctx.request_repaint();
    }
}

fn in_view(app: &SolveApp, (body, index): &Face) -> Option<Sel> {
    let mesh = app.session.world_state().ok()?.body(body)?.mesh();
    let on = mesh.tri_face.iter().position(|face| *face as usize == *index)?;
    let point = *mesh.positions.get(mesh.triangles.get(on)?[0] as usize)?;
    Some(Sel::Face { body: body.clone(), index: *index, point })
}
