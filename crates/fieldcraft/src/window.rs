//! What the window's form asks for beside the study: the design's names, the faces picked in the
//! view and the units.
use fieldcraft_library::geometry::FaceSurface;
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

/// Which way each face of `body` looks, by face index: out of the body, and only for a flat one.
pub fn flat_faces(design: &Design, body: &str) -> Vec<Option<[f64; 3]>> {
    let surfaces = design.body(body).and_then(|shape| shape.face_surfaces().ok()).unwrap_or_default();
    let normal = |surface: Option<FaceSurface>| match surface {
        Some(FaceSurface::Plane { normal, .. }) => Some(normal),
        _ => None,
    };
    surfaces.into_iter().map(normal).collect()
}

/// The names of the design's bodies.
pub fn body_names(design: &Design) -> Vec<String> {
    design.bodies.iter().map(|b| b.name.clone()).collect()
}

/// The units a study's numbers are shown in and its result is given in.
pub fn units(study: &Study) -> DisplaySystem {
    DisplaySystem::from_label(&study.units).unwrap_or_default()
}
