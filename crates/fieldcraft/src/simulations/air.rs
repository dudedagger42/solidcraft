//! What the simulations of moving air share: the air, the grid it is solved on, the solve, and how
//! its last part is averaged. The solver is FieldCraft's lattice Boltzmann solver on the processor.
use fieldcraft_library::lbm::{FluidResult, Frame};
use serde_json::{Map, Value, json};

use super::{Step, text};
use crate::Design;
use crate::schema::{self, Field};

/// Air at 20 °C, in kg/m³ and Pa·s.
pub(super) const DENSITY: f64 = 1.204;
const VISCOSITY: f64 = 1.81e-5;

/// The fastest air, in m/s: beyond it air is no longer nearly incompressible.
const FASTEST: f64 = 100.0;
/// The air's speed on the lattice, in cells a step: slow enough for the sound to outrun it.
const LATTICE_SPEED: (f64, f64) = (0.05, 0.11);
/// The least viscosity the lattice is stable with, in its own units.
const LATTICE_VISCOSITY: f64 = 4e-5;
/// The share of the run at its end that results are averaged over: air behind a blunt part swings.
const SETTLED: f64 = 0.2;

/// How long the air is brought up to its speed, in periods of the sound that runs to and fro in the
/// box. An air that starts at once, or over a part of a period, leaves that sound ringing, at many
/// times the pressure of the flow. FieldCraft measured what is left (its manual, boundary conditions,
/// "Raising the inlet"): 7.0 times the dynamic pressure after a rise of one period, 0.05 after 2.5.
const RISE: f64 = 2.5;
/// The whole run in rises at least, so that the results are read well after the rise.
const RUN: f64 = 1.4;
/// Saved moments: five of them in the part the results are averaged over, which is about a period.
const FRAMES: u32 = 20;

/// From how many times the real viscosity on a result has little to do with the real air.
const FAR_OFF: f64 = 5.0;

const DETAIL: &[(&str, &str, f64)] = &[
    ("quick", "Quick: 12 cells across, rough", 12.0),
    ("normal", "Normal: 16 cells across", 16.0),
    ("fine", "Fine: 24 cells across", 24.0),
    ("finest", "Finest: 32 cells across", 32.0),
];
const DETAIL_CHOICES: &[(&str, &str)] =
    &[(DETAIL[0].0, DETAIL[0].1), (DETAIL[1].0, DETAIL[1].1), (DETAIL[2].0, DETAIL[2].1), (DETAIL[3].0, DETAIL[3].1)];

/// The choice of detail; `default` is one of [`DETAIL`]'s as JSON text.
pub(super) const fn detail(default: &'static str) -> Field {
    schema::choice("detail", "Detail", DETAIL_CHOICES)
        .help(
            "How many cells the air is divided in across the part. Normal takes about three times as long as quick, fine sixteen times and \
             finest fifty times.",
        )
        .def(default)
        .req()
}

pub(super) fn cells_across(setup: &Map<String, Value>) -> f64 {
    DETAIL.iter().find(|(id, ..)| *id == text(setup, "detail")).map_or(DETAIL[0].2, |d| d.2)
}

/// The setup's speed in m/s.
pub(super) fn speed(setup: &Map<String, Value>) -> f64 {
    setup.get("speed").and_then(Value::as_f64).unwrap_or_default()
}

pub(super) fn too_fast(setup: &Map<String, Value>) -> Option<String> {
    (speed(setup) > FASTEST).then(|| format!("The air speed is at most {FASTEST} m/s: faster air is compressed, which is not calculated here."))
}

/// The lowest and the highest corner of a body, in mm.
pub(super) fn extent(design: &Design, body: &str) -> Result<[[f64; 3]; 2], String> {
    let shape = design.body(body).ok_or_else(|| format!("The design has no body called {body}."))?;
    let tolerance = shape.size().map_err(|e| e.to_string())? * 1e-3;
    let mesh = shape.tessellate(tolerance).map_err(|e| e.to_string())?;
    let start = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    let [low, high] = mesh
        .positions
        .iter()
        .fold(start, |[low, high], p| [0, 1].map(|side| std::array::from_fn(|k| if side == 0 { low[k].min(p[k]) } else { high[k].max(p[k]) })));
    if (0..3).all(|k| high[k] > low[k]) { Ok([low, high]) } else { Err(format!("{body} has no size.")) }
}

/// How much the air's speed counts against its friction, for something `size` m large.
pub(super) fn reynolds(speed: f64, size: f64) -> f64 {
    speed * size * DENSITY / VISCOSITY
}

/// The solver's warning in plain words where it is one that a quick check gives as a rule; any other as
/// it is. `None` for one that says nothing about this solve.
pub(super) fn plainly(warning: &str) -> Option<String> {
    let says = |part: &str| warning.contains(part);
    if says("uses its elastic constants alone") {
        // Every stress solve says it; that yielding is not calculated is in the result's own note.
        return None;
    }
    let plain = if says("curved more tightly than they resolve") {
        "At tight curves, such as fillets and small holes, the pieces are too coarse to follow the shape: the stress there can be higher than shown. A finer detail is safer.".into()
    } else if says("wall links kept") {
        "Some of the walls were followed only roughly: the numbers right beside them are less exact.".into()
    } else if says("regularized collision went unstable") {
        "The cells are coarse for air this fast, so pressure waves may linger in the air around it. A finer detail or slower air is safer.".into()
    } else if says("lattice Mach number") || says("largest local Mach number") || says("the density varies by") {
        "The air was calculated a little too compressible, as this quick look does with fast air: pressures may be off by some percent.".into()
    } else if says("sampled fields exceed") {
        "Somewhere the air goes faster than this way of calculating is meant for. Do not rely on the numbers without another check.".into()
    } else {
        warning.to_owned()
    };
    Some(plain)
}

/// How the lattice runs.
pub(super) struct Lattice {
    /// The time a step takes, in s.
    step: f64,
    /// A cell's size, in m.
    cell: f64,
    viscosity: f64,
    /// How much more viscous the air had to be taken than it is; 1 when it was not.
    thicker: f64,
}

/// For air of `speed` m/s past something `size` m large on cells of `cell` m. Fast air around a large
/// part needs finer cells than there are: it is then taken more viscous.
pub(super) fn lattice(speed: f64, size: f64, cell: f64) -> Lattice {
    let air = VISCOSITY / DENSITY;
    let reynolds = reynolds(speed, size);
    let on_lattice = (LATTICE_VISCOSITY * reynolds * cell / size).clamp(LATTICE_SPEED.0, LATTICE_SPEED.1);
    let step = on_lattice * cell / speed;
    let viscosity = air.max(LATTICE_VISCOSITY * cell * cell / step);
    Lattice { step, cell, viscosity, thicker: viscosity / air }
}

impl Lattice {
    /// The viscosity solved with, in m²/s.
    pub fn viscosity(&self) -> f64 {
        self.viscosity
    }

    /// The period of the slowest sound in a box `length` m long, in s: a tube the air enters with a
    /// given speed at one end and leaves at a given pressure at the other.
    pub fn period(&self, length: f64, speed: f64) -> f64 {
        let sound = self.cell / self.step / 3.0_f64.sqrt();
        4.0 * (length - 0.5 * self.cell) / sound / (1.0 - (speed / sound) * (speed / sound))
    }

    /// What to say when the air had to be taken more viscous.
    pub fn warning(&self) -> Option<String> {
        (self.thicker > 1.01).then(|| {
            let far = if self.thicker > FAR_OFF { " That is far from the real air: the result says little about it." } else { "" };
            format!("The cells are too coarse for air this fast: it was calculated as if the air were {:.1} times as viscous.{far}", self.thicker)
        })
    }
}

/// The box of air: its cells' size and its corners, in mm.
pub(super) struct Grid {
    pub cell: f64,
    pub low: [f64; 3],
    pub high: [f64; 3],
}

/// The air enters the box at one end of `axis` with `speed` m/s, `forward` along it or against it, and
/// leaves at the other.
pub(super) struct Stream {
    pub axis: usize,
    pub forward: bool,
    pub speed: f64,
    /// The box's four other sides: `slip` for open air, `wall` for a duct.
    pub sides: &'static str,
    /// How the air leaves: `convective` where eddies reach the end.
    pub outflow: &'static str,
}

/// How long the air takes to its speed and how long the whole run is, in s, when it is to blow for
/// `seconds` at its speed. While it rises it goes half as far.
fn run(grid: &Grid, stream: &Stream, lattice: &Lattice, seconds: f64) -> (f64, f64) {
    let length = (grid.high[stream.axis] - grid.low[stream.axis]) * 1e-3;
    let rise = RISE * lattice.period(length, stream.speed);
    (rise, (seconds + 0.5 * rise).max(RUN * rise))
}

/// The commands that solve `stream` around the surface `obstacle`: as much air passes as in `seconds`
/// at its speed, or more.
pub(super) fn steps(name: &str, obstacle: &str, grid: &Grid, stream: &Stream, lattice: &Lattice, seconds: f64) -> Vec<Step> {
    let of = |value: f64, unit: &str| json!({"value": value, "unit": unit});
    let mm = |corner: [f64; 3]| corner.map(|x| of(x, "mm"));
    let along: [f64; 3] = std::array::from_fn(|k| {
        if k != stream.axis {
            0.0
        } else if stream.forward {
            stream.speed
        } else {
            -stream.speed
        }
    });
    let enters = json!({"type": "velocity", "velocity": along.map(|v| of(v, "m/s")), "profile": "uniform"});
    let leaves = json!({"type": "pressure", "pressure": 0, "outflow": stream.outflow});
    let mut faces = Map::new();
    for (axis, letter) in ["x", "y", "z"].iter().enumerate() {
        for (end, first) in [("min", true), ("max", false)] {
            let condition = if axis != stream.axis {
                json!({"type": stream.sides})
            } else if first == stream.forward {
                enters.clone()
            } else {
                leaves.clone()
            };
            faces.insert(format!("{letter}_{end}"), condition);
        }
    }
    let viscosity = lattice.viscosity * DENSITY;
    let (rise, end) = run(grid, stream, lattice, seconds);
    vec![
        (
            "model.material.create",
            json!({"name": "Air", "density": of(DENSITY, "kg/m^3"), "fluid": {"type": "newtonian", "viscosity": of(viscosity, "Pa·s")}}),
        ),
        (
            "model.fluid_domain.create",
            json!({
                "name": "Air", "material": "Air", "min": mm(grid.low), "max": mm(grid.high), "spacing": of(grid.cell, "mm"),
                "faces": faces, "obstacles": [obstacle],
            }),
        ),
        (
            "model.step.create",
            json!({"name": name, "procedure": {
                "type": "fluid", "domain": "Air", "end_time": of(end, "s"), "time_step": of(lattice.step, "s"), "frames": FRAMES,
                "collision": "hrr", "sigma": 0.99, "walls": "interpolated", "turbulence": {"type": "vreman", "constant": 0.18, "prandtl": 0.9},
                "inlet_ramp": of(rise, "s"),
            }}),
        ),
        ("solve.fluid", json!({"step": name, "backend": "cpu"})),
    ]
}

/// The saved moments of the run's last part.
pub(crate) fn settled(result: &FluidResult) -> Vec<&Frame> {
    let end = result.frames.last().map_or(0.0, |f| f.time);
    result.frames.iter().filter(|f| f.time >= (1.0 - SETTLED) * end * (1.0 - 1e-9)).collect()
}

/// The mean of `value` over [`settled`].
pub(super) fn mean(result: &FluidResult, value: impl Fn(&Frame) -> f64) -> f64 {
    let frames = settled(result);
    frames.iter().map(|f| value(f)).sum::<f64>() / frames.len().max(1) as f64
}

/// How far `value` still swings over [`settled`], from its lowest to its highest.
pub(super) fn swing(result: &FluidResult, value: impl Fn(&Frame) -> f64) -> f64 {
    let range = settled(result).into_iter().map(value).fold((f64::MAX, f64::MIN), |(low, high), v| (low.min(v), high.max(v)));
    (range.1 - range.0).max(0.0)
}

/// The mean pressure of all the air in the box, in Pa. Sound in the box moves it; the flow hardly does.
pub(super) fn level(result: &FluidResult, frame: &Frame) -> f64 {
    let air = || frame.pressure.iter().zip(&result.solid).filter(|(_, solid)| !**solid).map(|(p, _)| f64::from(*p));
    air().sum::<f64>() / air().count().max(1) as f64
}

/// The fastest air anywhere, in m/s. Not in the cells the air enters and leaves by: eddies that meet
/// the end make false peaks there.
pub(super) fn fastest(result: &FluidResult) -> f64 {
    let speed = |v: &[f32; 3]| v.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
    let counts: Vec<bool> = result.solid.iter().enumerate().map(|(k, solid)| !solid && !result.in_open_layer(k)).collect();
    mean(result, |f| f.velocity.iter().zip(&counts).filter(|(_, counts)| **counts).map(|(v, _)| speed(v)).fold(0.0, f64::max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_warning_stays_as_it_is() {
        assert!(plainly("lattice Mach number 0.190: the error may be visible").unwrap().starts_with("The air was"));
        assert_eq!(plainly("material `Steel`: a linear solve uses its elastic constants alone"), None);
        let tight = "198 cells hold surface that is curved more tightly than they resolve: the stress there is not resolved (more levels of `refine`, or smaller cells)";
        assert!(!plainly(tight).unwrap().contains('`'));
        assert_eq!(plainly("something else").unwrap(), "something else");
    }

    #[test]
    fn the_results_are_read_after_the_rise() {
        for (speed, size) in [(0.03, 0.01), (1.0, 0.02), (10.0, 0.1), (100.0, 0.5)] {
            let cell = size / 16.0;
            let grid = Grid { cell: cell * 1e3, low: [0.0; 3], high: [6.5 * size * 1e3; 3] };
            let stream = Stream { axis: 0, forward: true, speed, sides: "slip", outflow: "convective" };
            let lattice = lattice(speed, size, cell);
            let (rise, end) = run(&grid, &stream, &lattice, 1.5 * 6.5 * size / speed);
            assert!(rise < (1.0 - SETTLED) * end, "{speed} m/s: {rise} of {end} s");
            // The part averaged over is at least half a period, so a rest of sound mostly cancels.
            assert!(SETTLED * end > 0.5 * rise / RISE, "{speed} m/s");
        }
    }

    #[test]
    fn slow_air_is_solved_as_it_is_and_fast_air_says_it_is_not() {
        let slow = lattice(0.03, 0.01, 0.001);
        assert!(slow.thicker == 1.0 && slow.warning().is_none());
        let fast = lattice(10.0, 0.1, 0.1 / 16.0);
        assert!(fast.thicker > 1.01 && fast.warning().is_some_and(|w| w.contains("viscous")));
        let farther = lattice(30.0, 0.5, 0.5 / 16.0);
        assert!(farther.warning().is_some_and(|w| w.contains("says little")), "{} times", farther.thicker);
        // Never faster on the lattice than its limit.
        assert!(10.0 * fast.step * 16.0 / 0.1 <= LATTICE_SPEED.1 + 1e-12);
    }
}
