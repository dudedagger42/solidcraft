//! The faces of a setup as a person sees them: "right side of Bar" in place of a face's lasting name,
//! lit up in the view while the pointer is on its field, and taken by the next click on a face.
use std::sync::{Arc, Weak};

use cad_values::Vec3;
use solidcraft_engine::Sel;
use solidcraft_fieldcraft::forms::fields;
use solidcraft_fieldcraft::schema::{Field, Kind, Side3};
use solidcraft_fieldcraft::{Design, Picks, flat_faces};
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
    /// FieldCraft's logo, for the panel's first line.
    pub logo: Option<egui::TextureId>,
}

/// What the panel wants of the view.
#[derive(Default)]
pub(super) struct Wish {
    /// The face whose field the pointer is on.
    pub lit: Option<Face>,
    /// Select this face, or nothing.
    pub select: Option<Option<Face>>,
}

/// What happened in a face's field.
pub(super) enum Act {
    /// It was clicked with a face in it: show which one.
    Show(usize),
    /// It was clicked with none in it.
    Pick,
    /// Its tick was taken away.
    TakeOut,
}

pub(super) fn names_a_face(field: &Field) -> bool {
    matches!(field.kind, Kind::Topology { entity: Side3::Face, .. })
}

pub(super) fn view(app: &SolveApp) -> View {
    let out_of = |side| {
        let mut camera = app.cam;
        camera.set_view(side);
        camera.basis().2
    };
    let sides =
        [StandardView::Left, StandardView::Right, StandardView::Front, StandardView::Back, StandardView::Bottom, StandardView::Top].map(out_of);
    View { picks: super::picks(app), sides, logo: crate::built_in_tools::tool_logo(app, super::ID) }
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

/// The field of the setup's face `name`, which is on `body`. `waiting`: the next face clicked in the
/// view goes in it. Also the face the pointer is on.
pub(super) fn row(
    ui: &mut egui::Ui,
    style: &fields::Style,
    (field, help): (&Field, &str),
    (body, name): (&str, &str),
    waiting: bool,
    (known, design, view): (&mut Known, &Arc<Design>, &View),
) -> (Option<usize>, Option<Act>) {
    let mut called = design.body(body).into_iter().flat_map(|shape| shape.faces().iter().enumerate()).filter(|(_, face)| face.name == name);
    // Two faces of one name are none: which is meant is not known.
    let index = called.next().filter(|_| called.next().is_none()).map(|(index, _)| index);
    let (text, tip) = match index {
        Some(index) => {
            let words = known.words(design, body, index, view);
            let tip = format!("{words}\n{name}");
            (words, tip)
        }
        None if name.is_empty() => {
            let text = if waiting { tr!("fieldcraft.click_a_face") } else { tr!("fieldcraft.no_face") };
            (text.to_owned(), tr!("fieldcraft.no_face_tip").to_owned())
        }
        None => (tr!("fieldcraft.face_gone").to_owned(), name.to_owned()),
    };
    let filled = !name.is_empty();
    let draw = |ui: &mut egui::Ui| {
        let chip = ui_kit::selection_field(ui, &text, ui_kit::Selection { active: waiting, filled }).backing_on_hover_text(tip);
        chip.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), field.label);
            info.current_text_value = Some(text.clone());
            info
        });
        crate::scenario::publish_target(&format!("fieldcraft:setup:{}", field.key), chip.rect);
        let t = solidcraft_theme::Tokens::get();
        let mut given = filled;
        if filled {
            let at = egui::pos2(chip.rect.right() - t.space_24 / 2.0, chip.rect.center().y);
            let square = egui::Rect::from_center_size(at, egui::Vec2::splat(t.space_14));
            ui_kit::checkbox_at(ui, square, tr!("fieldcraft.take_out"), &mut given);
            crate::scenario::publish_target(&format!("fieldcraft:setup:{}:given", field.key), square);
        }
        let act = match index {
            _ if given != filled => Some(Act::TakeOut),
            Some(index) if chip.clicked() => Some(Act::Show(index)),
            _ if chip.clicked() => Some(Act::Pick),
            _ => None,
        };
        (index.filter(|_| chip.contains_pointer()), act)
    };
    fields::row(ui, style, field.label, field.required, help, |ui| ui.push_id(field.key, draw).inner)
}

/// Does what the panel wants of the view.
pub(super) fn grant(app: &mut SolveApp, ctx: &egui::Context, wish: Wish) {
    if let Some(face) = wish.select {
        app.session.selection = face.and_then(|face| in_view(app, &face)).into_iter().collect();
        ctx.request_repaint();
    }
    let lit: Vec<Sel> = wish.lit.and_then(|face| in_view(app, &face)).into_iter().collect();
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
