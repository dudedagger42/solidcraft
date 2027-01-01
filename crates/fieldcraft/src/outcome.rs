//! A solved study as the view and the panel need it.
mod air;

use std::collections::HashMap;

use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field, Kind, Pick, with_unit};
use fieldcraft_library::render::DisplayMesh;
use serde::{Deserialize, Serialize};

use crate::simulations::Shown;

/// FieldCraft keeps metres, the design millimetres.
const MM_PER_M: f64 = 1000.0;

/// In [`Outcome::faces`]: a triangle on no face of the design.
pub const NO_FACE: u32 = u32::MAX;

/// The outside of what was solved, and what was found on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// The body it is of, by name.
    pub body: String,
    /// Vertices in the design's millimetres.
    pub positions: Vec<[f64; 3]>,
    /// Counter-clockwise seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// By triangle: the face of the body it lies on, as the design numbers them; [`NO_FACE`] for none.
    pub faces: Vec<u32>,
    /// What can be shown, the default first.
    pub fields: Vec<FieldValues>,
    /// What it answers beside the fields.
    pub numbers: Vec<Number>,
    /// What to know before trusting it.
    pub note: Option<String>,
    /// What the solver doubts about this solve.
    pub warnings: Vec<String>,
}

/// A number with its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Number {
    /// For a program: `heat_supplied`.
    pub id: String,
    /// For a person.
    pub label: String,
    pub value: f64,
    pub unit: Option<String>,
}

/// One result, in the unit its title names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldValues {
    /// For a program: `stress`.
    pub id: String,
    /// Its name with the unit.
    pub title: String,
    pub unit: Option<String>,
    /// For a closer look: listed after the results most people want.
    pub more: bool,
    /// Its sign says which way: along an axis or against it, pulled or pressed.
    pub signed: bool,
    /// By vertex of [`Outcome::positions`]; `None` where the solve gave none.
    pub values: Vec<Option<f32>>,
    /// Over everything solved: a mesh has points inside the body too, a grid's result is on its outside.
    pub lowest: Reading,
    pub highest: Reading,
}

/// A value and the place it was found, in the design's millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub value: f64,
    pub at: [f64; 3],
}

/// Whether the sign of `field`, of a stress solve, says which way.
fn signed(field: Field) -> bool {
    matches!(
        field,
        Field::DisplacementX
            | Field::DisplacementY
            | Field::DisplacementZ
            | Field::MaxPrincipal
            | Field::MidPrincipal
            | Field::MinPrincipal
            | Field::StressXx
            | Field::StressYy
            | Field::StressZz
            | Field::StressXy
            | Field::StressXz
            | Field::StressYz
    )
}

impl Outcome {
    /// What `shown` names of a solved step.
    pub(crate) fn read(session: &Session, shown: Shown) -> Result<Self, String> {
        let result = session.result(shown.step).ok_or("The solve gave no result.")?;
        if let Kind::Fluid(flow) = result.kind() {
            return air::read(flow, session.design.as_deref().ok_or("The design is gone.")?, shown);
        }
        let units = session.units();
        let shape = session.design.as_ref().and_then(|d| d.body(&shown.body));
        let index = |name: &str| shape.and_then(|s| s.face_index(name)).unwrap_or(NO_FACE);
        // A grid's result is on points of the body's surface, any other on the nodes of the mesh.
        let grid = result.grid();
        let own;
        let mesh = match grid {
            Some(grid) => &grid.display,
            None => {
                own = DisplayMesh::from_model(&session.model);
                &own
            }
        };
        let place = |label: u32| match grid {
            Some(grid) => grid.index(label).and_then(|i| grid.display.nodes.get(i)).map(|n| [n.p.x, n.p.y, n.p.z].map(|x| x * MM_PER_M)),
            None => session.model.node(label).map(|n| n.xyz.map(|x| x * MM_PER_M)),
        };
        let mut vertex: HashMap<u32, u32> = HashMap::new();
        let mut labels: Vec<u32> = Vec::new();
        let triangles: Vec<[u32; 3]> = mesh
            .tris
            .iter()
            .map(|t| {
                t.nodes.map(|label| {
                    *vertex.entry(label).or_insert_with(|| {
                        labels.push(label);
                        labels.len() as u32 - 1
                    })
                })
            })
            .collect();
        let faces = match grid {
            Some(grid) => {
                let named: Vec<u32> = grid.faces.iter().map(|face| index(&face.name)).collect();
                grid.tri_face.iter().map(|face| named.get(*face as usize).copied().unwrap_or(NO_FACE)).collect()
            }
            None => {
                // FieldCraft keeps which face of the design each element's outer face was made on.
                let on = session.model.classification();
                let mut number: HashMap<u32, u32> = HashMap::new();
                let of = |tag: u32| on.entity(tag).and_then(|e| e.entity.name()).map_or(NO_FACE, index);
                mesh.tris
                    .iter()
                    .map(|t| {
                        let tag = on.elements().get(&t.element).and_then(|tags| tags.faces.get(&t.face).copied());
                        tag.map_or(NO_FACE, |tag| *number.entry(tag).or_insert_with(|| of(tag)))
                    })
                    .collect()
            }
        };
        let positions = labels.iter().map(|l| place(*l)).collect::<Option<Vec<_>>>().ok_or("The result names a point it does not have.")?;
        let row: HashMap<u32, usize> = result.nodes().iter().enumerate().map(|(i, l)| (*l, i)).collect();
        let fields = shown
            .fields
            .into_iter()
            .map(|show| {
                let field = show.field;
                let found: Vec<f64> = session
                    .field_values(result, field, Pick { mode: show.mode, frame: None })
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|v| field.shown(result, v, units))
                    .collect();
                let reading = |best: Option<(&f64, &u32)>| {
                    best.and_then(|(v, l)| Some(Reading { value: *v, at: place(*l)? })).ok_or_else(|| format!("{} has no values.", field.label()))
                };
                let finite = || found.iter().zip(result.nodes()).filter(|(v, _)| v.is_finite());
                let unit = field.unit(result, units);
                Ok(FieldValues {
                    id: show.id,
                    title: show.title.unwrap_or_else(|| with_unit(field.label(), unit.as_deref())),
                    unit,
                    more: show.more,
                    signed: signed(field),
                    values: labels.iter().map(|l| row.get(l).and_then(|i| found.get(*i)).filter(|v| v.is_finite()).map(|v| *v as f32)).collect(),
                    lowest: reading(finite().min_by(|a, b| a.0.total_cmp(b.0)))?,
                    highest: reading(finite().max_by(|a, b| a.0.total_cmp(b.0)))?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self { body: shown.body, positions, triangles, faces, fields, numbers: shown.numbers, note: shown.note, warnings: Vec::new() })
    }

    /// The values of `field` at the point of the outside nearest to `at`: that point, how far it is
    /// from `at`, and the value there.
    pub fn nearest(&self, field: &FieldValues, at: [f64; 3]) -> Option<(Reading, f64)> {
        let away = |p: &[f64; 3]| (0..3).map(|k| (p[k] - at[k]) * (p[k] - at[k])).sum::<f64>();
        let with_value = self.positions.iter().zip(&field.values).filter_map(|(p, v)| Some((p, f64::from((*v)?))));
        let (p, value) = with_value.min_by(|a, b| away(a.0).total_cmp(&away(b.0)))?;
        Some((Reading { value, at: *p }, away(p).sqrt()))
    }
}
