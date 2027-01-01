//! Air through a duct: how much pressure it takes to push it through. The body is the air inside the
//! duct; everything around it is wall.
use std::collections::BTreeSet;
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
/// Up to here the friction of turbulent air is known well enough from the formula used.
const TEXTBOOK_TO: f64 = 1e5;
/// How fast the air may be for its cells: its speed times a cell's size over its viscosity. Measured
/// with FieldCraft 10a40a6d in a duct of 16 x 16 x 120 mm: at 27 it still ran, at 31 and more its numbers
/// ran away; at 20 it ran in this and four other ducts.
const MOST_IN_A_CELL: f64 = 20.0;
/// The finest detail there is, in cells across.
const FINEST: f64 = 32.0;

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

/// Whether the face made of `triangles` has an opening in it, as the end of a pipe has.
fn has_opening(triangles: &[[u32; 3]]) -> bool {
    let corners: BTreeSet<u32> = triangles.iter().flatten().copied().collect();
    let edges: BTreeSet<[u32; 2]> = triangles.iter().flat_map(|[a, b, c]| [[a, b], [b, c], [c, a]].map(|[p, q]| [*p.min(q), *p.max(q)])).collect();
    // Euler: a face without an opening has one corner more than edges less triangles, each opening takes one.
    corners.len() + triangles.len() <= edges.len()
}

/// Why a body with an opening in its end is not solved: most likely the pipe was picked, not its air. The
/// gap of a duct with a core in it has too few cells.
fn pipe_itself(design: &Design, setup: &Map<String, Value>) -> Option<String> {
    let body = text(setup, "body");
    let shape = design.body(body)?;
    let face = shape.face_index(text(setup, "inlet"))?;
    let mesh = shape.tessellate(shape.size().ok()? * 1e-3).ok()?;
    let end: Vec<[u32; 3]> = mesh.triangles.iter().zip(&mesh.tri_face).filter(|(_, f)| **f == face).map(|(t, _)| *t).collect();
    has_opening(&end).then(|| {
        format!(
            "{body} is hollow: its inlet end has an opening, like a pipe. Pick a body that fills the inside of the duct instead: the air, not \
             the wall. A duct with a core in it is not possible yet."
        )
    })
}

/// A straight duct of one cross-section: its length, the cross-section's area and rim, and its smaller
/// width over its larger one. In m.
struct Straight {
    length: f64,
    area: f64,
    rim: f64,
    slim: f64,
}

/// The body as a straight duct along `axis`; `None` where its cross-section changes or it is not straight.
fn straight(design: &Design, body: &str, axis: usize) -> Option<Straight> {
    let [low, high] = air::extent(design, body).ok()?;
    let shape = design.body(body)?;
    let mesh = shape.tessellate(shape.size().ok()? * 1e-3).ok()?;
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let (mut volume, mut ends, mut walls) = (0.0_f64, 0.0_f64, 0.0_f64);
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|at| mesh.positions.get(at as usize).copied().unwrap_or_default());
        let (p, q): ([f64; 3], [f64; 3]) = (std::array::from_fn(|k| b[k] - a[k]), std::array::from_fn(|k| c[k] - a[k]));
        // Twice its area, outwards.
        let out: [f64; 3] = std::array::from_fn(|k| p[(k + 1) % 3] * q[(k + 2) % 3] - p[(k + 2) % 3] * q[(k + 1) % 3]);
        volume += (0..3).map(|k| a[k] * out[k]).sum::<f64>() / 6.0;
        ends += 0.5 * out[axis].abs();
        walls += 0.5 * (out[u] * out[u] + out[v] * out[v]).sqrt();
    }
    let length = high[axis] - low[axis];
    let area = volume / length;
    // Walls that lean face along the axis too, and add to what its two ends have.
    if (ends / (2.0 * area) - 1.0).abs() > 0.01 {
        return None;
    }
    let (a, b) = (high[u] - low[u], high[v] - low[v]);
    Some(Straight { length: length * 1e-3, area: area * 1e-6, rim: walls / length * 1e-3, slim: a.min(b) / a.max(b) })
}

impl Straight {
    /// The pressure in Pa that a textbook has for air of `speed` m/s that enters evenly and runs along
    /// smooth walls. Slow air: Muzychka and Yovanovich, J. Fluids Eng. 131 (2009) 111105, with the friction
    /// of a rectangle by Shah and London, Laminar Flow Forced Convection in Ducts (1978). Turbulent air:
    /// Blasius's friction factor.
    fn textbook(&self, speed: f64) -> Option<f64> {
        let across = air::reynolds(speed, 4.0 * self.area / self.rim);
        let friction = if across < TURBULENT {
            let side = self.area.sqrt();
            let reynolds = air::reynolds(speed, side);
            let s = self.slim;
            let long = 24.0 * (1.0 - s * (1.3553 - s * (1.9467 - s * (1.7012 - s * (0.9564 - s * 0.2537))))) * (1.0 + s) / (2.0 * s.sqrt());
            let entry = 3.44 / (self.length / side / reynolds).sqrt();
            (entry * entry + long * long).sqrt() / reynolds
        } else if across <= TEXTBOOK_TO {
            0.0791 / across.sqrt().sqrt()
        } else {
            return None;
        };
        Some(friction * self.rim * self.length / self.area * 0.5 * air::DENSITY * speed * speed)
    }
}

/// `value` with two digits, `down` to say what is still possible.
fn short(value: f64, down: bool) -> String {
    let places = (0..6_usize).find(|n| value * (0..*n).fold(1.0, |ten: f64, _| ten * 10.0) >= 10.0).unwrap_or(6);
    let scale = (0..places).fold(1.0, |ten: f64, _| ten * 10.0);
    let value = if down { (value * scale * (1.0 + 1e-9)).floor() } else { (value * scale).round() } / scale;
    format!("{value:.places$}")
}

/// Why air of `speed` cannot be solved on the plan's cells, with what is possible and what a textbook
/// has; `None` where it can.
fn beyond_the_cells(plan: &Plan, duct: Option<&Straight>, speed: f64) -> Option<String> {
    let in_a_cell = air::reynolds(speed, plan.grid.cell * 1e-3);
    if in_a_cell <= MOST_IN_A_CELL {
        return None;
    }
    let here = speed * MOST_IN_A_CELL / in_a_cell;
    let finest = here * plan.grid.cell * 1e-3 * FINEST / plan.width;
    let why = if air::reynolds(speed, plan.width) < TURBULENT {
        "these cells are too coarse for it"
    } else {
        "it may be turbulent, which is not calculated here"
    };
    let mut out =
        format!("Air of {speed} m/s is too fast to calculate in this duct: {why}. At this detail up to {} m/s is possible", short(here, true));
    if finest > 1.1 * here {
        out.push_str(&format!(", with Finest up to {} m/s", short(finest, true)));
    }
    out.push('.');
    if let Some(drop) = duct.and_then(|duct| duct.textbook(speed)) {
        out.push_str(&format!(
            " Nothing was simulated. By a textbook formula the pressure drop is about {} Pa for a smooth straight duct of this size at {speed} \
             m/s, without what is lost where the air enters and leaves it.",
            short(drop, false)
        ));
    }
    Some(out)
}

/// How long the run is, in s.
fn seconds(plan: &Plan, speed: f64) -> f64 {
    let pass = plan.length / speed;
    let friction = DIFFUSIONS * 0.25 * plan.width * plan.width / plan.lattice.viscosity();
    friction.clamp(PASSES * pass, MOST_PASSES * pass)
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
        // Before anything is solved: it would run for a while and then away.
        let duct = straight(design, text(setup, "body"), plan.axis);
        if let Some(why) = pipe_itself(design, setup).or_else(|| beyond_the_cells(&plan, duct.as_ref(), speed)) {
            return Err(why);
        }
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
        let mut note = "The pressure drop is rough and reads high, by 15 to 45 % in the ducts it was tried on: good for comparing two ducts with \
                        the same setup. For a smooth straight duct go by the textbook formula's."
            .to_owned();
        if swing > SWINGS * drop.abs() {
            note.push_str(&format!(" It still swung by {swing:.3} Pa at the end, so it is uncertain by about that much."));
        }
        let mut numbers = vec![
            number("pressure_drop", "Pressure drop", drop, "Pa"),
            number("air_flow", "Air through it", flow * 3600.0, "m³/h"),
            number("fastest_air", "Fastest air", air::fastest(result), "m/s"),
        ];
        if let Some(drop) = straight(design, text(setup, "body"), plan.axis).and_then(|duct| duct.textbook(air::speed(setup))) {
            numbers.push(number("textbook_pressure_drop", "Pressure drop by a textbook formula, not simulated", drop, "Pa"));
        }
        Ok(Shown {
            step: STEP,
            body: text(setup, "body").to_owned(),
            fields: vec![Show::new("pressure", ResultField::Pressure), Show::new("speed", ResultField::Velocity)],
            numbers,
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
    }

    /// A duct of 16 x 16 x 120 mm at normal detail.
    fn small(speed: f64) -> (Plan, Straight) {
        let (length, width, cell) = (0.12, 0.016, 0.001);
        let grid = Grid { cell: cell * 1e3, low: [0.0; 3], high: [1.0; 3] };
        let plan = Plan { grid, axis: 0, forward: true, length, width, lattice: air::lattice(speed, width, cell) };
        (plan, Straight { length, area: width * width, rim: 4.0 * width, slim: 1.0 })
    }

    #[test]
    fn air_too_fast_for_the_cells_is_refused_with_what_is_possible() {
        let says = |speed: f64| {
            let (plan, duct) = small(speed);
            beyond_the_cells(&plan, Some(&duct), speed)
        };
        assert!(says(0.1).is_none() && says(0.3).is_none());
        let slow = says(1.0).unwrap();
        assert!(
            slow.contains("too coarse") && slow.contains("up to 0.30 m/s") && slow.contains("up to 0.60 m/s") && slow.contains("0.74 Pa"),
            "{slow}"
        );
        let fast = says(5.0).unwrap();
        assert!(fast.contains("turbulent") && fast.contains("4.2 Pa"), "{fast}");
        let (plan, _) = small(1.0);
        assert!(!beyond_the_cells(&plan, None, 1.0).unwrap().contains("textbook"));
    }

    #[test]
    fn an_end_with_an_opening_is_told_from_a_whole_one() {
        assert!(!has_opening(&[[0, 1, 2], [0, 2, 3]]));
        // A square frame: corners 0 to 3 outside, 4 to 7 inside.
        let frame: Vec<[u32; 3]> = (0..4_u32).flat_map(|k| [[k, (k + 1) % 4, k + 4], [(k + 1) % 4, (k + 1) % 4 + 4, k + 4]]).collect();
        assert!(has_opening(&frame));
    }

    #[test]
    fn the_textbook_has_the_drop_of_long_ducts_and_of_turbulent_air() {
        let (viscosity, speed, width, length) = (1.81e-5, 0.03, 0.01, 10.0);
        let near = |duct: &Straight, speed: f64, expected: f64| {
            let drop = duct.textbook(speed).unwrap();
            assert!((drop / expected - 1.0).abs() < 0.01, "{drop} and {expected} Pa");
        };
        let laminar = viscosity * speed * length / (width * width);
        near(&Straight { length, area: width * width, rim: 4.0 * width, slim: 1.0 }, speed, 28.45 * laminar);
        let pi = std::f64::consts::PI;
        near(&Straight { length, area: 0.25 * pi * width * width, rim: pi * width, slim: 1.0 }, speed, 32.0 * laminar);
        let duct = small(10.0).1;
        // By hand: Reynolds number 10643, friction factor 0.3164 / 10643^0.25 = 0.03115, times 7.5 lengths and 60.2 Pa.
        near(&duct, 10.0, 14.07);
        assert!(duct.textbook(100.0).is_none());
    }
}
