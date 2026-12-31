//! What the window's form asks for beside the study: the design's names, the faces picked in the
//! view and the units.
use fieldcraft_library::model::geometry::Entity;
use fieldcraft_library::model::{DisplaySystem, GeometryRef};

use crate::{Design, Study};

/// The faces picked in the view, as a form's Pick takes them.
pub type Picks = Vec<GeometryRef>;

/// Face `index` of the body `body`, by its lasting name. `None` when the handed-over design has no
/// such body: FieldCraft numbers the pieces of a split body anew.
pub fn picked_face(design: &Design, body: &str, index: usize) -> Option<GeometryRef> {
    let face = design.body(body)?.faces().get(index)?;
    Some(GeometryRef { body: body.to_owned(), entity: Entity::Face(face.name.clone()) })
}

/// The names of the design's bodies.
pub fn body_names(design: &Design) -> Vec<String> {
    design.bodies.iter().map(|b| b.name.clone()).collect()
}

/// The units a study's numbers are shown in and its result is given in.
pub fn units(study: &Study) -> DisplaySystem {
    DisplaySystem::from_label(&study.units).unwrap_or_default()
}
