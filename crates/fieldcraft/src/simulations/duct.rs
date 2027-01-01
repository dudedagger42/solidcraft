//! Air through a duct: how much pressure it takes to push it through. The body is the air inside the
//! duct; everything around it is wall.
use std::sync::Arc;

use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field as ResultField, Kind};
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field, Side3};
use fieldcraft_library::geometry::tagged_mesh::TaggedSurface;
use fieldcraft_library::lbm::{FluidResult, Frame};
use serde_json::{Map, Value};

use super::air::{self, Grid, Lattice, Stream};
use super::{AirSide, Show, Shown, Simulation, Step, gone, text};
use crate::{Design, Number};

pub(super) struct Duct;

const STEP: &str = "Duct";
/// The wall around the air, as an obstacle.
const WALL: &str = "Duct_wall";

/// How often the air passes through, and how often its friction reaches the middle: the longer counts,
/// but in fast air friction would take hundreds of passes to get there.
const PASSES: f64 = 3.0;
const DIFFUSIONS: f64 = 3.0;
const MOST_PASSES: f64 = 10.0;
/// The share of itself the pressure drop may still swing by at the end before that is said.
const SWINGS: f64 = 0.2;
/// From this Reynolds number on the air in a duct may be turbulent.
const TURBULENT: f64 = 2300.0;

static FORM: &[Field] = &[
    schema::reference("body", "Air in the duct", Collection::Body)
        .help("A body that fills the inside of the duct: the air itself, not the pipe around it.")
        .req(),
    schema::topology("inlet", "Inlet", Side3::Face, "body").help("The flat end the air enters through.").req(),
    schema::topology("outlet", "Outlet", Side3::Face, "body").help("The flat end the air leaves through, opposite the inlet.").req(),
    schema::above_zero("speed", "Air speed (m/s)", Dim::None).help("The mean speed at the inlet.").def("1").req(),
    air::detail("\"normal\""),
];

/// The duct on its grid.
struct Plan {
    grid: Grid,
    axis: usize,
    forward: bool,
    /// Its length and its largest width, in m.
    length: f64,
    width: f64,
    lattice: Lattice,
}

/// The axis the flat face `name` is square to and where on it the face is, in mm.
fn end(design: &Design, body: &str, name: &str, what: &str, tolerance: f64) -> Result<(usize, f64), String> {
    let shape = design.body(body).ok_or_else(|| format!("The design has no body called {body}."))?;
    let face = shape.face_index(name).ok_or_else(|| format!("{body} has no face called {name}."))?;
    let mesh = shape.tessellate(shape.size().map_err(|e| e.to_string())? * 1e-3).map_err(|e| e.to_string())?;
    let on = mesh.triangles.iter().zip(&mesh.tri_face).filter(|(_, f)| **f == face).flat_map(|(t, _)| t);
    let points: Vec<[f64; 3]> = on.filter_map(|v| mesh.positions.get(*v as usize).copied()).collect();
    let flat = |axis: &usize| points.first().is_some_and(|first| points.iter().all(|p| (p[*axis] - first[*axis]).abs() <= tolerance));
    let axis = (0..3).find(flat).ok_or_else(|| format!("The {what} is not a flat end square to X, Y or Z. Pick a straight end of the duct."))?;
    Ok((axis, points.first().map_or(0.0, |p| p[axis])))
}

fn plan(design: &Design, setup: &Map<String, Value>) -> Result<Plan, String> {
    let body = text(setup, "body");
    let [low, high] = air::extent(design, body)?;
    let tolerance = 1e-6 * (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    let (axis, inlet) = end(design, body, text(setup, "inlet"), "inlet", tolerance)?;
    let (other, outlet) = end(design, body, text(setup, "outlet"), "outlet", tolerance)?;
    let is = |at: f64, end: f64| (at - end).abs() <= tolerance;
    let forward = is(inlet, low[axis]) && is(outlet, high[axis]);
    if axis != other || !(forward || is(inlet, high[axis]) && is(outlet, low[axis])) {
        return Err("The inlet and the outlet must be the two opposite ends of the duct. A duct that turns a corner is not possible yet.".into());
    }
    let length = high[axis] - low[axis];
    let width = (0..3).filter(|k| *k != axis).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    // The two ends are the box's own, so a whole number of cells fits between them.
    let along = (length * air::cells_across(setup) / width).round().max(4.0);
    let cell = length / along;
    let half: [f64; 3] = std::array::from_fn(|k| 0.5 * cell * if k == axis { along } else { ((high[k] - low[k]) / cell).ceil() + 4.0 });
    let middle: [f64; 3] = std::array::from_fn(|k| 0.5 * (low[k] + high[k]));
    let grid = Grid { cell, low: std::array::from_fn(|k| middle[k] - half[k]), high: std::array::from_fn(|k| middle[k] + half[k]) };
    let (length, width) = (length * 1e-3, width * 1e-3);
    Ok(Plan { grid, axis, forward, length, width, lattice: air::lattice(air::speed(setup), width, cell * 1e-3) })
}

/// A box a little larger than the grid with the body cut out of it.
fn wall(design: &Design, body: &str, grid: &Grid) -> Result<TaggedSurface, String> {
    let shape = design.body(body).ok_or_else(|| format!("The design has no body called {body}."))?;
    let mut mesh = shape.tessellate(grid.cell / 10.0).map_err(|e| e.to_string())?;
    // Turned inside out: the body is the hole.
    for triangle in &mut mesh.triangles {
        triangle.swap(1, 2);
    }
    mesh.edges.clear();
    mesh.edge_faces.clear();
    let (first, face) = (mesh.positions.len() as u32, shape.faces().len() as u32);
    let (low, high) = (grid.low.map(|x| x - 2.0 * grid.cell), grid.high.map(|x| x + 2.0 * grid.cell));
    mesh.positions.extend((0..8_usize).map(|corner| std::array::from_fn(|k| if corner >> k & 1 == 0 { low[k] } else { high[k] })));
    for axis in 0..3_usize {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for side in [0_usize, 1] {
            let corner = |du: usize, dv: usize| first + (side << axis | du << u | dv << v) as u32;
            let mut both = [[corner(0, 0), corner(1, 0), corner(1, 1)], [corner(0, 0), corner(1, 1), corner(0, 1)]];
            // Counter-clockwise around +axis, so the low side is the other way round.
            if side == 0 {
                both.iter_mut().for_each(|t| t.swap(1, 2));
            }
            mesh.triangles.extend(both);
            mesh.tri_face.extend([face; 2]);
        }
    }
    Ok(TaggedSurface { name: WALL.into(), file: String::new(), mesh, faces: face + 1, original: None })
}

/// The mean pressure in Pa and the flow in m³/s along the axis over the cells at one end of the box.
fn across(result: &FluidResult, frame: &Frame, axis: usize, high: bool) -> Option<(f64, f64)> {
    let grid = &result.grid;
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let (mut cells, mut pressure, mut flow) = (0_u32, 0.0, 0.0);
    for j in 0..grid.cells[v] {
        for i in 0..grid.cells[u] {
            let mut at = [0; 3];
            (at[axis], at[u], at[v]) = (if high { grid.cells[axis] - 1 } else { 0 }, i, j);
            let k = grid.index(at);
            if result.solid.get(k).copied().unwrap_or(true) {
                continue;
            }
            let (Some(p), Some(velocity)) = (frame.pressure.get(k), frame.velocity.get(k)) else { continue };
            cells += 1;
            pressure += f64::from(*p);
            flow += f64::from(velocity[axis]);
        }
    }
    (cells > 0).then(|| (pressure / f64::from(cells), flow * grid.spacing * grid.spacing))
}

/// How long the run is, in s.
fn seconds(plan: &Plan, speed: f64) -> f64 {
    let pass = plan.length / speed;
    let friction = DIFFUSIONS * 0.25 * plan.width * plan.width / plan.lattice.viscosity();
    friction.clamp(PASSES * pass, MOST_PASSES * pass)
}

/// What the pressure drop is worth.
fn worth(reynolds: f64) -> &'static str {
    if reynolds < TURBULENT {
        "The pressure drop is rough and reads high for a short duct: good for comparing two ducts with the same setup."
    } else {
        "The air in this duct may be turbulent, which these cells cannot follow at the wall: the pressure drop may be too high or too low. Do \
         not choose a fan by it."
    }
}

impl Simulation for Duct {
    fn id(&self) -> &'static str {
        "duct"
    }

    fn name(&self) -> &'static str {
        "Duct"
    }

    fn about(&self) -> &'static str {
        "How much pressure it takes to push air through a straight duct"
    }

    fn form(&self) -> &'static [Field] {
        FORM
    }

    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String> {
        let mut out = gone(design, setup, &[("inlet", text(setup, "inlet")), ("outlet", text(setup, "outlet"))]);
        if out.is_empty() && text(setup, "inlet") == text(setup, "outlet") {
            out.push("The inlet and the outlet are the same face. Pick the other end for one of them.".into());
        }
        out.extend(air::too_fast(setup));
        out
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn surfaces(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Arc<TaggedSurface>>, String> {
        Ok(vec![Arc::new(wall(design, text(setup, "body"), &plan(design, setup)?.grid)?)])
    }

    fn steps(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let plan = plan(design, setup)?;
        let speed = air::speed(setup);
        let seconds = seconds(&plan, speed);
        let stream = Stream { axis: plan.axis, forward: plan.forward, speed, sides: "wall", outflow: "uniform" };
        Ok(air::steps(STEP, WALL, &plan.grid, &stream, &plan.lattice, seconds))
    }

    fn results(&self, session: &Session, setup: &Map<String, Value>) -> Result<Shown, String> {
        let Some(Kind::Fluid(result)) = session.result(STEP).map(|result| result.kind()) else { return Err("The solve gave no flow.".into()) };
        let design = session.design.as_deref().ok_or("The design is gone.")?;
        let plan = plan(design, setup)?;
        let narrow = "The duct is too narrow for these cells. Choose a finer detail.";
        let last = result.frames.last().ok_or("The solve gave no flow.")?;
        across(result, last, plan.axis, false).and(across(result, last, plan.axis, true)).ok_or(narrow)?;
        let at = |frame: &Frame, inlet: bool| across(result, frame, plan.axis, inlet != plan.forward).unwrap_or_default();
        let drop_at = |f: &Frame| at(f, true).0 - at(f, false).0;
        let (drop, swing) = (air::mean(result, drop_at), air::swing(result, drop_at));
        let flow = air::mean(result, |f| at(f, true).1).abs();
        let number = |id: &str, label: &str, value: f64, unit: &str| Number { id: id.into(), label: label.into(), value, unit: Some(unit.into()) };
        let mut note = plan.lattice.warning().unwrap_or_default();
        if !note.is_empty() {
            note.push(' ');
        }
        note.push_str(worth(air::reynolds(air::speed(setup), plan.width)));
        if swing > SWINGS * drop.abs() {
            note.push_str(&format!(" It still swung by {swing:.3} Pa at the end, so it is uncertain by about that much."));
        }
        Ok(Shown {
            step: STEP,
            body: text(setup, "body").to_owned(),
            fields: vec![Show::new("pressure", ResultField::Pressure), Show::new("speed", ResultField::Velocity)],
            numbers: vec![
                number("pressure_drop", "Pressure drop", drop, "Pa"),
                number("air_flow", "Air through it", flow * 3600.0, "m³/h"),
                number("fastest_air", "Fastest air", air::fastest(result), "m/s"),
            ],
            note: Some(note),
            air: AirSide::Inside,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_duct_takes_no_more_than_ten_passes() {
        let plan = |length: f64, width: f64, speed: f64| {
            let cell = width / 16.0;
            let grid = Grid { cell: cell * 1e3, low: [0.0; 3], high: [1.0; 3] };
            Plan { grid, axis: 0, forward: true, length, width, lattice: air::lattice(speed, width, cell) }
        };
        let passes = |length: f64, width: f64, speed: f64| seconds(&plan(length, width, speed), speed) * speed / length;
        assert!((passes(0.06, 0.01, 0.03) - 3.0).abs() < 1e-9);
        assert!((passes(0.3, 0.1, 5.0) - 10.0).abs() < 1e-9);
        assert!(worth(20.0).contains("reads high") && !worth(5000.0).contains("reads high"));
    }
}
