//! Air past a cube and through a square duct, against the textbook.
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Map, Value, json};
use solidcraft_fieldcraft::{Design, Outcome, Study, Task, find, hand_over};

const DENSITY: f64 = 1.204;
const VISCOSITY: f64 = 1.81e-5;

fn block(size: [f64; 3]) -> Arc<Design> {
    solidcraft_engine_app::install();
    let mut session = solidcraft_engine::Session::default();
    session.execute("solid.box", &json!({"length": size[0], "width": size[1], "height": size[2], "body_name": "Part"})).unwrap();
    hand_over(&session.doc, &session.model).unwrap()
}

/// The lowest and the highest of the body's faces along X, by name and place.
fn ends(design: &Design) -> [(String, f64); 2] {
    let shape = design.body("Part").unwrap();
    let mut at: Vec<(String, f64)> = shape.faces().iter().map(|f| (f.name.clone(), shape.face_centre(&f.name).unwrap()[0])).collect();
    at.sort_by(|a, b| a.1.total_cmp(&b.1));
    [at[0].clone(), at[at.len() - 1].clone()]
}

fn study(simulation: &str, setup: Value) -> Study {
    let mut study = Study::new("study-1", find(simulation).unwrap());
    study.setup.insert("body".into(), json!("Part"));
    study.setup.extend(serde_json::from_value::<Map<String, Value>>(setup).unwrap());
    study
}

fn solve(design: &Design, simulation: &str, setup: Value) -> Outcome {
    let study = study(simulation, setup);
    assert_eq!(study.missing(design), Vec::<String>::new());
    let started = Instant::now();
    let outcome = Task::new(study, design).unwrap().solve().unwrap();
    println!("{simulation}: {} points, {:.1} s", outcome.positions.len(), started.elapsed().as_secs_f64());
    for n in &outcome.numbers {
        println!("  {}: {:.6} {}", n.label, n.value, n.unit.as_deref().unwrap_or_default());
    }
    outcome
}

fn number(outcome: &Outcome, id: &str) -> f64 {
    outcome.numbers.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("{id}")).value
}

/// A cube of 20 mm in air of 1 m/s. The air stops at the middle of the front, where it presses with
/// its whole dynamic pressure; behind it sucks. The drag coefficient of a cube is about 1.05, and the
/// box of air, of which the cube fills a sixteenth, makes it larger.
#[test]
fn air_presses_on_the_front_of_a_cube_and_pulls_at_its_back() {
    a_cube_in_the_wind("normal");
}

/// The rough look keeps the same limits: it is not to be wrong, only less exact.
#[test]
fn a_quick_look_at_a_cube_keeps_the_same_limits() {
    a_cube_in_the_wind("quick");
}

fn a_cube_in_the_wind(detail: &str) {
    let design = block([20.0; 3]);
    let [front, back] = ends(&design);
    let outcome = solve(&design, "airflow", json!({"direction": "+x", "speed": 1, "detail": detail}));
    let pressure = &outcome.fields[0];
    assert_eq!((pressure.id.as_str(), pressure.unit.as_deref()), ("pressure", Some("Pa")));
    let dynamic = 0.5 * DENSITY;
    let stops = pressure.highest.value / dynamic;
    println!("{detail}: the front takes {stops:.3} times the dynamic pressure");
    assert!((0.8..1.35).contains(&stops), "{stops} times the dynamic pressure");
    assert!((pressure.highest.at[0] - front.1).abs() < 0.1, "{:?}", pressure.highest);
    let middle = |x: f64| [x, outcome_middle(&outcome, 1), outcome_middle(&outcome, 2)];
    assert!(outcome.nearest(pressure, middle(back.1)).unwrap().0.value < 0.0);
    let drag = number(&outcome, "drag") / (dynamic * 0.02 * 0.02);
    println!("{detail}: drag coefficient {drag:.3}");
    assert!((0.7..1.8).contains(&drag), "drag coefficient {drag}");
    assert!((1.0..2.5).contains(&number(&outcome, "fastest_air")));
}

fn outcome_middle(outcome: &Outcome, axis: usize) -> f64 {
    let (low, high) = outcome.positions.iter().fold((f64::MAX, f64::MIN), |(low, high), p| (low.min(p[axis]), high.max(p[axis])));
    0.5 * (low + high)
}

/// Slow air through a square duct: the drop of a duct long enough is 28.45 μ U L / D² (its friction
/// factor times the Reynolds number is 56.9), and what goes in is the speed times the area. The ends
/// read high, as the setup's note says.
#[test]
fn a_square_duct_takes_the_pressure_the_textbook_has() {
    let design = block([60.0, 10.0, 10.0]);
    let [inlet, outlet] = ends(&design).map(|end| end.0);
    let speed = 0.03;
    let there = solve(&design, "duct", json!({"inlet": inlet, "outlet": outlet, "speed": speed, "detail": "normal"}));
    let expected = 28.45 * VISCOSITY * speed * 0.06 / (0.01 * 0.01);
    let share = number(&there, "pressure_drop") / expected;
    assert!((1.0..1.45).contains(&share), "{share} times the textbook's {expected} Pa");
    let flow = number(&there, "air_flow") / (speed * 0.01 * 0.01 * 3600.0);
    assert!((flow - 1.0).abs() < 0.05, "{flow} times the speed times the area");
    assert_eq!(there.fields[0].id, "pressure");
    // The other way round it takes the same.
    let back = solve(&design, "duct", json!({"inlet": outlet, "outlet": inlet, "speed": speed, "detail": "normal"}));
    let both = number(&back, "pressure_drop") / number(&there, "pressure_drop");
    assert!((both - 1.0).abs() < 0.01, "{both}");
}

/// As fast as the cells allow, in a short duct: it solves, and the textbook's drop stands beside it.
#[test]
fn a_duct_at_the_fastest_its_cells_allow_solves() {
    let design = block([30.0, 20.0, 20.0]);
    let [inlet, outlet] = ends(&design).map(|end| end.0);
    let there = solve(&design, "duct", json!({"inlet": inlet, "outlet": outlet, "speed": 0.18, "detail": "quick"}));
    let textbook = number(&there, "textbook_pressure_drop");
    assert!((textbook / 0.02235 - 1.0).abs() < 0.01, "{textbook} Pa");
    let share = number(&there, "pressure_drop") / textbook;
    assert!((1.0..1.6).contains(&share), "{share} times the textbook's {textbook} Pa");
}

/// Who picks the pipe itself is told what to pick.
#[test]
fn the_pipe_itself_is_not_the_air_in_it() {
    solidcraft_engine_app::install();
    let mut session = solidcraft_engine::Session::default();
    session.execute("solid.box", &json!({"length": 60, "width": 20, "height": 20, "body_name": "Part"})).unwrap();
    let inside = json!({"length": 60, "width": 16, "height": 16, "corner": [0, 2, 2], "operation": "cut", "targets": ["Part"]});
    session.execute("solid.box", &inside).unwrap();
    let pipe = hand_over(&session.doc, &session.model).unwrap();
    let [inlet, outlet] = ends(&pipe).map(|end| end.0);
    let why = Task::new(study("duct", json!({"inlet": inlet, "outlet": outlet, "speed": 0.1})), &pipe).unwrap().solve().unwrap_err();
    assert!(why.contains("is hollow") && why.contains("fills the inside"), "{why}");
}

#[test]
fn what_air_cannot_do_is_said() {
    let design = block([60.0, 10.0, 10.0]);
    let [inlet, outlet] = ends(&design).map(|end| end.0);
    let fast = Task::new(study("duct", json!({"inlet": inlet, "outlet": outlet, "speed": 5})), &design).unwrap().solve().unwrap_err();
    assert!(fast.contains("too fast to calculate") && fast.contains("textbook"), "{fast}");
    let too_fast = study("airflow", json!({"speed": 300})).missing(&design).join(" ");
    assert!(too_fast.contains("100 m/s"), "{too_fast}");
    let same = study("duct", json!({"inlet": inlet, "outlet": inlet})).missing(&design).join(" ");
    assert!(same.contains("the same face"), "{same}");
    let side = design.body("Part").unwrap().faces().iter().map(|f| f.name.clone()).find(|name| ![&inlet, &outlet].contains(&name)).unwrap();
    let bend = study("duct", json!({"inlet": inlet, "outlet": side}));
    assert_eq!(bend.missing(&design), Vec::<String>::new());
    let why = Task::new(bend, &design).unwrap().solve().unwrap_err();
    assert!(why.contains("opposite ends"), "{why}");
}
