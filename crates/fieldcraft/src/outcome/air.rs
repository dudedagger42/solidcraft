//! A flow on the faces of the part it is of: at each point of them the air beside it.
use std::collections::HashMap;

use fieldcraft_library::engine::flow::cell_values;
use fieldcraft_library::engine::results::{Field, with_unit};
use fieldcraft_library::lbm::FluidResult;

use super::{FieldValues, MM_PER_M, Outcome, Reading};
use crate::Design;
use crate::simulations::{AirSide, Shown, settled};

/// How far from a face the air is read, in cells: the first place in the list that is not in the part.
const BESIDE: [f64; 4] = [1.25, 2.0, 2.75, 3.5];
/// The longest side of a triangle, in cells: a flat face has few triangles of its own.
const LONGEST: f64 = 1.5;
/// Halvings of the longest side at most.
const HALVINGS: usize = 14;
const MOST_POINTS: usize = 2_000_000;

/// The points of the faces, each with the direction out of the part.
#[derive(Default)]
struct Faces {
    points: Vec<[f64; 3]>,
    out: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    faces: Vec<u32>,
}

pub(super) fn read(result: &FluidResult, design: &Design, shown: Shown) -> Result<Outcome, String> {
    let shape = design.body(&shown.body).ok_or_else(|| format!("The design has no body called {}.", shown.body))?;
    let cell = result.grid.spacing;
    let mesh = shape.tessellate(cell * MM_PER_M / 10.0).map_err(|e| e.to_string())?;
    let mut faces = Faces::default();
    // Each face has its own points, so an edge does not lean to either side.
    let mut own: HashMap<(u32, u32), u32> = HashMap::new();
    for (triangle, face) in mesh.triangles.iter().zip(&mesh.tri_face) {
        let [Some(a), Some(b), Some(c)] = triangle.map(|v| mesh.positions.get(v as usize).copied()) else { continue };
        let normal = cross(minus(b, a), minus(c, a));
        let corners = [(triangle[0], a), (triangle[1], b), (triangle[2], c)].map(|(vertex, point)| {
            let index = *own.entry((vertex, *face)).or_insert_with(|| {
                faces.points.push(point);
                faces.out.push([0.0; 3]);
                faces.points.len() as u32 - 1
            });
            if let Some(sum) = faces.out.get_mut(index as usize) {
                *sum = plus(*sum, normal);
            }
            index
        });
        faces.triangles.push(corners);
        faces.faces.push(*face);
    }
    faces.out.iter_mut().for_each(|n| *n = unit(*n));
    faces.divide(LONGEST * cell * MM_PER_M);

    let side = match shown.air {
        AirSide::Outside => 1.0,
        AirSide::Inside => -1.0,
    };
    let beside: Vec<Option<usize>> = faces
        .points
        .iter()
        .zip(&faces.out)
        .map(|(p, n)| {
            let at = |cells: &f64| result.grid.cell_at(std::array::from_fn(|k| p[k] / MM_PER_M + side * cells * cell * n[k]));
            BESIDE.iter().filter_map(at).find(|k| !result.solid.get(*k).copied().unwrap_or(true))
        })
        .collect();

    let frames = settled(result);
    let fields = shown
        .fields
        .into_iter()
        .map(|show| {
            let mut sum = vec![0.0; result.grid.len()];
            for frame in &frames {
                let values = cell_values(result, show.field, frame).map_err(|e| e.to_string())?;
                sum.iter_mut().zip(values).for_each(|(sum, v)| *sum += v);
            }
            let values: Vec<Option<f64>> =
                beside.iter().map(|cell| sum.get((*cell)?).map(|v| v / frames.len().max(1) as f64).filter(|v| v.is_finite())).collect();
            let (name, unit) = match show.field {
                Field::Pressure => ("Air pressure", "Pa"),
                _ => ("Air speed beside it", "m/s"),
            };
            let found = || values.iter().zip(&faces.points).filter_map(|(v, p)| Some(Reading { value: (*v)?, at: *p }));
            let none = || "No air was found beside the part. Choose a finer detail.".to_owned();
            Ok(FieldValues {
                id: show.id,
                title: show.title.unwrap_or_else(|| with_unit(name, Some(unit))),
                unit: Some(unit.to_owned()),
                more: show.more,
                signed: false,
                lowest: found().min_by(|a, b| a.value.total_cmp(&b.value)).ok_or_else(none)?,
                highest: found().max_by(|a, b| a.value.total_cmp(&b.value)).ok_or_else(none)?,
                values: values.iter().map(|v| v.map(|v| v as f32)).collect(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let Faces { points, triangles, faces, .. } = faces;
    Ok(Outcome { body: shown.body, positions: points, triangles, faces, fields, numbers: shown.numbers, note: shown.note, warnings: Vec::new() })
}

impl Faces {
    /// Halves sides until none is longer than `longest`. Two triangles at one side halve it alike, so
    /// no gap opens between them.
    fn divide(&mut self, longest: f64) {
        for _ in 0..HALVINGS {
            let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
            let (mut triangles, mut faces) = (Vec::new(), Vec::new());
            for (t, face) in std::mem::take(&mut self.triangles).into_iter().zip(std::mem::take(&mut self.faces)) {
                let cut = [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])].map(|(a, b)| self.middle(&mut middles, a, b, longest));
                let parts: Vec<[u32; 3]> = match cut {
                    [None, None, None] => vec![t],
                    [Some(a), Some(b), Some(c)] => vec![[t[0], a, c], [a, t[1], b], [c, b, t[2]], [a, b, c]],
                    [Some(a), None, None] => vec![[t[0], a, t[2]], [a, t[1], t[2]]],
                    [None, Some(b), None] => vec![[t[0], t[1], b], [t[0], b, t[2]]],
                    [None, None, Some(c)] => vec![[t[0], t[1], c], [c, t[1], t[2]]],
                    [Some(a), Some(b), None] => vec![[a, t[1], b], [t[0], a, b], [t[0], b, t[2]]],
                    [None, Some(b), Some(c)] => vec![[c, b, t[2]], [t[0], t[1], b], [t[0], b, c]],
                    [Some(a), None, Some(c)] => vec![[t[0], a, c], [a, t[1], t[2]], [a, t[2], c]],
                };
                faces.extend(std::iter::repeat_n(face, parts.len()));
                triangles.extend(parts);
            }
            (self.triangles, self.faces) = (triangles, faces);
            if middles.is_empty() || self.points.len() > MOST_POINTS {
                return;
            }
        }
    }

    /// The point in the middle of a side longer than `longest`.
    fn middle(&mut self, middles: &mut HashMap<(u32, u32), u32>, a: u32, b: u32, longest: f64) -> Option<u32> {
        let [p, q] = [a, b].map(|v| self.points.get(v as usize).copied());
        let (p, q) = (p?, q?);
        let side = minus(q, p);
        if dot(side, side) <= longest * longest {
            return None;
        }
        let out = plus(self.out.get(a as usize).copied()?, self.out.get(b as usize).copied()?);
        Some(*middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
            self.points.push(plus(p, q).map(|x| 0.5 * x));
            self.out.push(unit(out));
            self.points.len() as u32 - 1
        }))
    }
}

fn plus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] + b[k])
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let length = dot(a, a).sqrt();
    if length > 0.0 { a.map(|x| x / length) } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangles of a rectangle, cut until every side is short: the area stays, all turn the same
    /// way, and no point lies in the middle of another triangle's side.
    #[test]
    fn dividing_keeps_the_area_and_leaves_no_gap() {
        let mut faces = Faces {
            points: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 3.0, 0.0], [0.0, 3.0, 0.0]],
            out: vec![[0.0, 0.0, 1.0]; 4],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            faces: vec![7, 7],
        };
        faces.divide(1.0);
        let mut area = 0.0;
        let mut sides: HashMap<(u32, u32), i32> = HashMap::new();
        for t in &faces.triangles {
            let [a, b, c] = t.map(|v| faces.points[v as usize]);
            let normal = cross(minus(b, a), minus(c, a));
            assert!(normal[2] > 0.0);
            area += 0.5 * normal[2];
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let side = minus(faces.points[a as usize], faces.points[b as usize]);
                assert!(dot(side, side) <= 1.0 + 1e-12);
                *sides.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        assert!((area - 30.0).abs() < 1e-9 && faces.faces.iter().all(|f| *f == 7) && faces.faces.len() == faces.triangles.len());
        // A side one triangle alone has is on the rectangle's rim.
        let rim = |p: [f64; 3], q: [f64; 3]| (0..2).any(|k| p[k] == q[k] && (p[k] == 0.0 || p[k] == [10.0, 3.0][k]));
        for ((a, b), _) in sides.iter().filter(|(_, times)| **times != 0) {
            assert!(rim(faces.points[*a as usize], faces.points[*b as usize]));
        }
    }
}
