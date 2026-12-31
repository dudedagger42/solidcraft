//! Air that blows past a part: where it presses and how fast it goes there.
use fieldcraft_library::engine::Session;
use fieldcraft_library::engine::results::{Field as ResultField, Kind};
use fieldcraft_library::engine::schema::{self, Collection, Dim, Field};
use serde_json::{Map, Value};

use super::air::{self, DENSITY, Grid, Lattice, Stream};
use super::{AirSide, Show, Shown, Simulation, Step, gone, text};
use crate::{Design, Number};

pub(super) struct Airflow;

const STEP: &str = "Airflow";

const DIRECTIONS: &[(&str, &str)] =
    &[("+x", "Along X"), ("-x", "Against X"), ("+y", "Along Y"), ("-y", "Against Y"), ("+z", "Along Z"), ("-z", "Against Z")];

/// The air around the part, in sizes of the part: before it, behind it and at each side.
const BEFORE: f64 = 1.5;
const BEHIND: f64 = 4.0;
const BESIDE: f64 = 1.5;
/// How often the air passes through the whole box.
const PASSES: f64 = 1.5;
/// How far the pressure of all the air may still swing at the end, in dynamic pressures. Above it
/// there is sound left in the box and the pressures are not shown.
const STILL: f64 = 0.6;

static FORM: &[Field] = &[
    schema::reference("body", "Body", Collection::Body).req(),
    schema::choice("direction", "The air blows", DIRECTIONS).def("\"+x\"").req(),
    schema::above_zero("speed", "Air speed (m/s)", Dim::None).help("Before it reaches the part. 10 m/s is 36 km/h.").def("10").req(),
    air::detail("\"quick\""),
];

fn direction(setup: &Map<String, Value>) -> (usize, bool) {
    let chosen = text(setup, "direction");
    let axis = ["x", "y", "z"].iter().position(|axis| chosen.ends_with(axis)).unwrap_or(0);
    (axis, !chosen.starts_with('-'))
}

/// The box of air, the part's largest size in m, and how the lattice runs.
fn plan(design: &Design, setup: &Map<String, Value>) -> Result<(Grid, f64, Lattice), String> {
    let [low, high] = air::extent(design, text(setup, "body"))?;
    let size = (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    let cell = size / air::cells_across(setup);
    let (axis, forward) = direction(setup);
    let before = |k: usize| {
        if k != axis {
            BESIDE
        } else if forward {
            BEFORE
        } else {
            BEHIND
        }
    };
    let behind = |k: usize| {
        if k != axis {
            BESIDE
        } else if forward {
            BEHIND
        } else {
            BEFORE
        }
    };
    let start: [f64; 3] = std::array::from_fn(|k| low[k] - before(k) * size);
    // Whole cells along each axis.
    let end = std::array::from_fn(|k| start[k] + ((high[k] + behind(k) * size - start[k]) / cell - 1e-6).ceil() * cell);
    let size = size * 1e-3;
    Ok((Grid { cell, low: start, high: end }, size, air::lattice(air::speed(setup), size, cell * 1e-3)))
}

impl Simulation for Airflow {
    fn id(&self) -> &'static str {
        "airflow"
    }

    fn name(&self) -> &'static str {
        "Airflow"
    }

    fn about(&self) -> &'static str {
        "How air flows past a part and where it presses on it. A quick look, not a wind tunnel"
    }

    fn form(&self) -> &'static [Field] {
        FORM
    }

    fn missing(&self, design: &Design, setup: &Map<String, Value>) -> Vec<String> {
        let mut out = gone(design, setup, &[]);
        out.extend(air::too_fast(setup));
        out
    }

    fn bodies(&self, setup: &Map<String, Value>) -> Vec<String> {
        vec![text(setup, "body").to_owned()]
    }

    fn steps(&self, design: &Design, setup: &Map<String, Value>) -> Result<Vec<Step>, String> {
        let (grid, _, lattice) = plan(design, setup)?;
        let (axis, forward) = direction(setup);
        let speed = air::speed(setup);
        let seconds = PASSES * (grid.high[axis] - grid.low[axis]) * 1e-3 / speed;
        let stream = Stream { axis, forward, speed, sides: "slip", outflow: "convective" };
        Ok(air::steps(STEP, text(setup, "body"), &grid, &stream, &lattice, seconds))
    }

    fn results(&self, session: &Session, setup: &Map<String, Value>) -> Result<Shown, String> {
        let Some(Kind::Fluid(result)) = session.result(STEP).map(|result| result.kind()) else { return Err("The solve gave no airflow.".into()) };
        let body = text(setup, "body");
        let (axis, forward) = direction(setup);
        // The push along the air on all the part's faces, over the last part of the run.
        let from = 0.8 * result.history_times.last().copied().unwrap_or_default();
        let late: Vec<usize> = result.history_times.iter().enumerate().filter(|(_, t)| **t >= from).map(|(i, _)| i).collect();
        let faces = result.forces.iter().filter(|f| f.body.as_deref() == Some(body));
        let sum: f64 = faces.flat_map(|f| late.iter().filter_map(|i| f.force.get(*i))).map(|force| force[axis]).sum();
        let drag = sum / late.len().max(1) as f64 * if forward { 1.0 } else { -1.0 };

        let design = session.design.as_deref().ok_or("The design is gone.")?;
        let (_, size, lattice) = plan(design, setup)?;
        let speed = air::speed(setup);
        let number = |id: &str, label: &str, value: f64, unit: &str| Number { id: id.into(), label: label.into(), value, unit: Some(unit.into()) };
        let mut note = lattice.warning().unwrap_or_default();
        if !note.is_empty() {
            note.push(' ');
        }
        note.push_str("The drag is rough: good for comparing two shapes with the same setup, not as a figure for one.");
        let mut fields = vec![Show::new("pressure", ResultField::Pressure), Show::new("speed", ResultField::Velocity)];
        let swing = air::swing(result, |frame| air::level(result, frame));
        if swing > STILL * 0.5 * DENSITY * speed * speed {
            fields.remove(0);
            note.push_str(&format!(" The air pressure is not shown: it still swung by {swing:.2} Pa at the end, so it would be wrong."));
        }
        Ok(Shown {
            step: STEP,
            body: body.to_owned(),
            fields,
            numbers: vec![
                number("drag", "Drag, rough", drag, "N"),
                number("fastest_air", "Fastest air", air::fastest(result), "m/s"),
                number("dynamic_pressure", "Pressure of the oncoming air", 0.5 * DENSITY * speed * speed, "Pa"),
                Number { unit: None, ..number("reynolds", "Reynolds number of the real air", air::reynolds(speed, size), "") },
            ],
            note: Some(note),
            air: AirSide::Outside,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The start leaves no sound in the box; brought up over two thirds of a period, as it once was, it
    /// leaves the pressure swinging by many times that of the flow.
    #[test]
    #[ignore = "solves the air twice, some minutes"]
    fn the_start_leaves_no_sound_in_the_box() {
        solidcraft_engine_app::install();
        let mut made = solidcraft_engine::Session::default();
        made.execute("solid.box", &json!({"length": 20, "width": 20, "height": 20, "body_name": "Part"})).unwrap();
        let design = crate::hand_over(&made.doc, &made.model).unwrap();
        let mut study = crate::Study::new("study-1", &Airflow);
        study.setup.extend([("body".to_owned(), json!("Part")), ("speed".to_owned(), json!(1)), ("detail".to_owned(), json!("normal"))]);
        let dynamic = 0.5 * DENSITY;
        let swing = |short: bool| {
            let mut session = Session::default();
            session.design = Some(design.clone());
            for (command, mut params) in crate::simulations::steps(&study, &design).unwrap() {
                if short && command == "model.step.create" {
                    // A cube's box is 6.5 cubes long.
                    let seconds = PASSES * 6.5 * 0.02;
                    params["procedure"]["end_time"]["value"] = json!(seconds);
                    params["procedure"]["inlet_ramp"]["value"] = json!(0.15 * seconds);
                }
                session.execute(command, &params).unwrap();
            }
            let Some(Kind::Fluid(result)) = session.result(STEP).map(|result| result.kind()) else { panic!("no flow") };
            for frame in &result.frames {
                println!("short {short}: {:.4} s, {:.3} dynamic pressures", frame.time, air::level(result, frame) / dynamic);
            }
            air::swing(result, |frame| air::level(result, frame)) / dynamic
        };
        let (short, now) = (swing(true), swing(false));
        println!("the pressure of all the air swings by {short:.3} after a short rise, by {now:.3} now");
        assert!(short > 5.0 && now < STILL, "{short} {now}");
    }
}
