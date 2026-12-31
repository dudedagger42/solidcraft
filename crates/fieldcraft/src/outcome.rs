//! A solved study as the view and the panel need it.
use std::collections::HashMap;

use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field, Pick, with_unit};
use fieldcraft_library::render::DisplayMesh;
use serde::{Deserialize, Serialize};

/// FieldCraft keeps metres, the design millimetres.
const MM_PER_M: f64 = 1000.0;

/// In [`Outcome::faces`]: a triangle on no face of the design.
pub const NO_FACE: u32 = u32::MAX;

/// The outer faces of the mesh that was solved, and what was found on them.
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
    pub elements: usize,
    pub nodes: usize,
}

/// One result, in the unit its title names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldValues {
    /// Its name with the unit.
    pub title: String,
    pub unit: Option<String>,
    /// By vertex of [`Outcome::positions`]; `None` where the solve gave none.
    pub values: Vec<Option<f32>>,
    /// Over the whole mesh, inside the body included.
    pub lowest: Reading,
    pub highest: Reading,
}

/// A value and the place it was found, in the design's millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub value: f64,
    pub at: [f64; 3],
}

impl Outcome {
    /// The `fields` of a solved step.
    pub(crate) fn read(session: &Session, step: &str, body: &str, fields: &[Field]) -> Result<Self, String> {
        let result = session.result(step).ok_or("The solve gave no result.")?;
        let units = session.units();
        let place = |label: u32| session.model.node(label).map(|n| n.xyz.map(|x| x * MM_PER_M));
        let mesh = DisplayMesh::from_model(&session.model);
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
        // FieldCraft keeps which face of the design each element's outer face was made on.
        let on = session.model.classification();
        let shape = session.design.as_ref().and_then(|d| d.body(body));
        let mut number: HashMap<u32, u32> = HashMap::new();
        let faces = mesh
            .tris
            .iter()
            .map(|t| {
                let tag = on.elements().get(&t.element).and_then(|tags| tags.faces.get(&t.face).copied());
                let index = |tag: u32| shape?.face_index(on.entity(tag)?.entity.name()?);
                tag.map_or(NO_FACE, |tag| *number.entry(tag).or_insert_with(|| index(tag).unwrap_or(NO_FACE)))
            })
            .collect();
        let positions = labels.iter().map(|l| place(*l)).collect::<Option<Vec<_>>>().ok_or("The mesh names a point it does not have.")?;
        let row: HashMap<u32, usize> = result.nodes().iter().enumerate().map(|(i, l)| (*l, i)).collect();
        let fields = fields
            .iter()
            .map(|&field| {
                let found: Vec<f64> = session
                    .field_values(result, field, Pick::default())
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
                    title: with_unit(field.label(), unit.as_deref()),
                    unit,
                    values: labels.iter().map(|l| row.get(l).and_then(|i| found.get(*i)).filter(|v| v.is_finite()).map(|v| *v as f32)).collect(),
                    lowest: reading(finite().min_by(|a, b| a.0.total_cmp(b.0)))?,
                    highest: reading(finite().max_by(|a, b| a.0.total_cmp(b.0)))?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            body: body.to_owned(),
            positions,
            triangles,
            faces,
            fields,
            elements: session.model.elements().len(),
            nodes: session.model.nodes().len(),
        })
    }
}
