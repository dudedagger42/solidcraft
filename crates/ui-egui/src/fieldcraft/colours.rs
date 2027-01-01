//! A result as colours on its body: the body's own display mesh with the solved triangles for faces,
//! so its edges, picks and highlights stay, and a value at each corner for the view's colour ramp.
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use cad_values::Vec3;
use solidcraft_color::{RESULT_EVEN, RESULT_RAINBOW, RESULT_SIGNED, ResultRamp};
use solidcraft_engine::doc::ModelBody;
use solidcraft_engine::geom::{Mesh, Vec3Geom as _};
use solidcraft_fieldcraft::{FieldValues, Outcome};
use solidcraft_viewport::AnalysisMode;

use crate::SolveApp;
use crate::ui_kit::{DetailKey, Details};

/// One field of a result, ready to draw.
pub(super) struct Painted {
    outcome: Arc<Outcome>,
    field: usize,
    /// The body's display mesh it stands in for. Another one: the body changed.
    source: Weak<Mesh>,
    mesh: Arc<Mesh>,
    values: Arc<Vec<f32>>,
}

impl Painted {
    pub fn new(outcome: &Arc<Outcome>, field: usize, body: &Arc<Mesh>) -> Self {
        let (mesh, values) = faces(outcome, field, body);
        Self { outcome: outcome.clone(), field, source: Arc::downgrade(body), mesh: Arc::new(mesh), values: Arc::new(values) }
    }

    pub fn is_of(&self, outcome: &Arc<Outcome>, field: usize, body: &Arc<Mesh>) -> bool {
        Arc::ptr_eq(&self.outcome, outcome) && self.field == field && self.stands_in_for(body)
    }

    fn stands_in_for(&self, body: &Arc<Mesh>) -> bool {
        std::ptr::eq(self.source.as_ptr(), Arc::as_ptr(body))
    }
}

/// `body` with the solved triangles for its own, and the field's value at each corner (NaN where
/// there is none). Corners are shared within a face only, so the edges between faces stay sharp.
fn faces(outcome: &Outcome, field: usize, body: &Mesh) -> (Mesh, Vec<f32>) {
    let given = outcome.fields.get(field).map(|f| f.values.as_slice()).unwrap_or_default();
    let mut mesh = Mesh { positions: Vec::new(), normals: Vec::new(), triangles: Vec::new(), tri_face: Vec::new(), ..body.clone() };
    let mut values = Vec::new();
    let mut corner: HashMap<(u32, u32), u32> = HashMap::new();
    for (triangle, &face) in outcome.triangles.iter().zip(&outcome.faces) {
        let at = |v: u32| outcome.positions.get(v as usize).map(|p| Vec3::new(p[0], p[1], p[2]));
        let [Some(a), Some(b), Some(c)] = triangle.map(at) else { continue };
        // As long as the triangle is large: a corner's normal leans to its larger triangles.
        let normal = (b - a).cross(c - a);
        let corners = [(triangle[0], a), (triangle[1], b), (triangle[2], c)].map(|(vertex, point)| {
            let index = *corner.entry((vertex, face)).or_insert_with(|| {
                mesh.positions.push(point);
                mesh.normals.push(Vec3::ZERO);
                values.push(given.get(vertex as usize).copied().flatten().unwrap_or(f32::NAN));
                mesh.positions.len() as u32 - 1
            });
            if let Some(sum) = mesh.normals.get_mut(index as usize) {
                *sum += normal;
            }
            index
        });
        mesh.triangles.push(corners);
        mesh.tri_face.push(face);
    }
    for normal in &mut mesh.normals {
        *normal = normal.normalized().unwrap_or(Vec3::ZERO);
    }
    (mesh, values)
}

/// The result shown now. None on another design than its own, and under one of the view's own analyses: there is one colour ramp.
fn shown(app: &SolveApp) -> Option<&Painted> {
    let here = app.fieldcraft.open && app.fieldcraft.of == app.session.uid;
    app.fieldcraft.painted.as_ref().filter(|_| here && !app.fieldcraft.plain && app.session.analysis.is_none())
}

/// The result the view is coloured by, and which field of it.
pub(super) fn shown_outcome(app: &SolveApp) -> Option<(&Outcome, &FieldValues)> {
    let painted = shown(app)?;
    Some((&*painted.outcome, painted.outcome.fields.get(painted.field)?))
}

/// The field the view is coloured by.
pub(super) fn shown_field(app: &SolveApp) -> Option<&FieldValues> {
    shown_outcome(app).map(|(_, field)| field)
}

/// The mesh and the values to draw `body` with, when a result is shown on it.
pub(crate) fn on(app: &SolveApp, body: &ModelBody) -> Option<(Arc<Mesh>, Arc<Vec<f32>>)> {
    let painted = shown(app).filter(|p| p.outcome.body == body.name && p.stands_in_for(&body.mesh()))?;
    Some((painted.mesh.clone(), painted.values.clone()))
}

/// Changes when what [`on`] gives does.
pub(crate) fn key(app: &SolveApp) -> usize {
    shown(app).map_or(0, |p| Arc::as_ptr(&p.values) as usize)
}

/// The values the colours run between, and the colours. Where the sign says which way, zero is in the
/// middle, so a colour never stands for both a pull and a push.
fn scale(app: &SolveApp, field: &FieldValues) -> (f64, f64, ResultRamp) {
    let (low, high) = (field.lowest.value, field.highest.value);
    let most = low.abs().max(high.abs());
    let (low, high, even) = if field.signed { (-most, most, RESULT_SIGNED) } else { (low, high, RESULT_EVEN) };
    (low, high, if app.fieldcraft.rainbow { RESULT_RAINBOW } else { even })
}

/// How the view colours by the values ([`scale`]), bodies without values in their own colour.
pub(crate) fn mode(app: &SolveApp) -> Option<AnalysisMode> {
    let painted = shown(app)?;
    let field = painted.outcome.fields.get(painted.field)?;
    let (low, high, ramp) = scale(app, field);
    Some(AnalysisMode::Result { low, high, ramp })
}

/// A value of `field` as a person reads it: next to nothing beside its largest is 0, not what rounding
/// left of it.
fn plain(field: &FieldValues, value: f64) -> String {
    let largest = field.lowest.value.abs().max(field.highest.value.abs());
    solidcraft_fieldcraft::forms::words::number(if value.abs() < 1e-5 * largest { 0.0 } else { value })
}

/// [`plain`] with its unit; empty where the field has none, as a mode's shape: its size means nothing.
pub(super) fn with_unit(field: &FieldValues, value: f64) -> String {
    field.unit.as_deref().map(|unit| format!("{} {unit}", plain(field, value))).unwrap_or_default()
}

/// What the colours stand for.
pub(crate) fn legend(app: &SolveApp) -> Option<Details> {
    let painted = shown(app)?;
    let field = painted.outcome.fields.get(painted.field)?;
    let (low, high, ramp) = scale(app, field);
    let step = (high - low) / (ramp.len() - 1) as f64;
    let row = |colour: [f32; 3], value: f64| {
        let [r, g, b] = colour.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
        DetailKey {
            colour: egui::Color32::from_rgb(r, g, b),
            pattern: false,
            label: String::new(),
            value: plain(field, value),
            numeric: true,
            pattern_colour: None,
        }
    };
    Some(Details {
        caption: Some(field.title.clone()),
        key: ramp.iter().enumerate().rev().map(|(i, colour)| row(*colour, low + i as f64 * step)).collect(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use solidcraft_fieldcraft::{FieldValues, Reading};

    use super::*;

    /// Two triangles on two faces that share an edge: the shared corners are doubled, one normal
    /// each, and the values follow them.
    #[test]
    fn a_result_keeps_the_faces_and_sharp_edges_of_its_body() {
        let reading = |value| Reading { value, at: [0.0; 3] };
        let outcome = Outcome {
            body: "Bar".into(),
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            triangles: vec![[0, 1, 2], [0, 3, 1]],
            faces: vec![4, 2],
            fields: vec![FieldValues {
                id: "stress".into(),
                title: "Stress (MPa)".into(),
                unit: Some("MPa".into()),
                more: false,
                signed: false,
                values: vec![Some(1.0), Some(2.0), None, Some(3.0)],
                lowest: reading(1.0),
                highest: reading(3.0),
            }],
            numbers: Vec::new(),
            note: None,
            warnings: Vec::new(),
        };
        let body = Mesh { edges: vec![vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)]], ..Mesh::default() };
        let (mesh, values) = faces(&outcome, 0, &body);
        assert_eq!((mesh.tri_face.as_slice(), mesh.positions.len(), mesh.edges.len()), (&[4, 2][..], 6, 1));
        let normal = |t: usize| mesh.normals[mesh.triangles[t][0] as usize];
        assert_eq!((normal(0), normal(1)), (Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0)));
        assert_eq!(values[..2], [1.0, 2.0]);
        assert!(values[2].is_nan());
        assert_eq!(values[3..], [1.0, 3.0, 2.0]);
    }
}
