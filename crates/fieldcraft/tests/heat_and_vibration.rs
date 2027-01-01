//! Parts made in SolidCraft against the textbook: a straight fin, a plate and a finned heatsink that
//! get heat, and a bar that rings.
use std::sync::Arc;
use std::time::Instant;

use cad_geom::det::DetMath as _;
use serde_json::{Map, Value, json};
use solidcraft_fieldcraft::{Design, Outcome, Study, Task, find, hand_over};

const AIR: f64 = 20.0;
/// AA6063-T6's and Cu-ETP's, in W/(m·K).
const ALUMINIUM: f64 = 201.0;
const COPPER: f64 = 390.0;

/// A design of boxes joined to one body: each its size and its lowest corner, in mm.
fn part(boxes: &[([f64; 3], [f64; 3])]) -> Arc<Design> {
    solidcraft_engine_app::install();
    let mut session = solidcraft_engine::Session::default();
    for (i, (size, corner)) in boxes.iter().enumerate() {
        let mut params = json!({"length": size[0], "width": size[1], "height": size[2], "corner": corner});
        if i == 0 {
            params["body_name"] = json!("Part");
        } else {
            params["operation"] = json!("join");
            params["targets"] = json!(["Part"]);
        }
        session.execute("solid.box", &params).unwrap();
    }
    hand_over(&session.doc, &session.model).unwrap()
}

/// The name of the one face whose middle is at `x`, `y` or `z` (`axis`) = `at`.
fn face(design: &Design, axis: usize, at: f64) -> String {
    let shape = design.body("Part").unwrap();
    let on = |f: &&solidcraft_fieldcraft::Face| (shape.face_centre(&f.name).unwrap()[axis] - at).abs() < 1e-6;
    let mut found = shape.faces().iter().filter(on);
    let name = found.next().expect("a face there").name.clone();
    assert!(found.next().is_none(), "one face at {at}");
    name
}

fn solve(design: &Design, simulation: &str, setup: Value) -> Outcome {
    let mut study = Study::new("study-1", find(simulation).unwrap());
    let fields: Map<String, Value> = serde_json::from_value(setup).unwrap();
    study.setup.insert("body".into(), json!("Part"));
    study.setup.extend(fields);
    assert_eq!(study.missing(design), Vec::<String>::new());
    let started = Instant::now();
    let outcome = Task::new(study, design).unwrap().solve().unwrap();
    println!("{simulation}: {} points on the outside, {:.2} s", outcome.positions.len(), started.elapsed().as_secs_f64());
    outcome
}

fn number(outcome: &Outcome, id: &str) -> f64 {
    outcome.numbers.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("{id}")).value
}

fn near(what: &str, found: f64, expected: f64, share: f64) {
    println!("{what}: {found:.4}, expected {expected:.4}");
    assert!((found - expected).abs() <= share * expected.abs(), "{what}: {found}, not {expected}");
}

/// Heat into the end of a fin 50 mm long, 50 wide and 2 thick: the root and the tip are as warm as the
/// closed solution of a fin cooled on its sides and its tip has them (Incropera, section 3.6).
#[test]
fn a_straight_fin_is_as_warm_as_the_textbook_has_it() {
    let (length, width, thick, h, power) = (0.05, 0.05, 0.002, 10.0, 2.0);
    let design = part(&[([50.0, 50.0, 2.0], [0.0; 3])]);
    let outcome = solve(&design, "heat", json!({"heated": face(&design, 0, 0.0), "power": power, "air": AIR, "coefficient": h, "size": 3}));
    let (around, across) = (2.0 * (width + thick), width * thick);
    let m = f64::sqrt(h * around / (ALUMINIUM * across));
    let (sh, ch, tip) = ((m * length).det_sinh(), (m * length).det_cosh(), h / (m * ALUMINIUM));
    let root = power * (ch + tip * sh) / ((h * around * ALUMINIUM * across).sqrt() * (sh + tip * ch));
    let [temperature] = &outcome.fields[..] else { panic!("one field") };
    assert_eq!((temperature.id.as_str(), temperature.unit.as_deref()), ("temperature", Some("°C")));
    near("root above the air", temperature.highest.value - AIR, root, 0.005);
    near("tip above the air", temperature.lowest.value - AIR, root / (ch + tip * sh), 0.005);
    assert!(temperature.highest.at[0] < 1.0 && temperature.lowest.at[0] > 49.0, "{temperature:?}");
    near("heat supplied", number(&outcome, "heat_supplied"), power, 1e-6);
}

/// A copper plate is so much the same warmth all through that what enters leaves over its cooled area:
/// the rise is P / (h A). Half the cooling doubles it and twice the cooling halves it.
#[test]
fn a_plate_gives_off_what_it_gets() {
    let (h, power) = (25.0, 14.0);
    let design = part(&[([100.0, 100.0, 10.0], [0.0; 3])]);
    let setup = json!({"heated": face(&design, 2, 0.0), "material": "Cu-ETP-R240", "power": power, "air": AIR, "cooling": "light_fan"});
    let outcome = solve(&design, "heat", setup);
    let cooled = 0.1 * 0.1 + 4.0 * 0.1 * 0.01;
    let rise = power / (h * cooled);
    // The coldest corner is on the cooled side, the warmest point in the middle of the heated one. The
    // heat goes through the plate and also outwards, to its cooled edges: with as good as the same rise r
    // everywhere, T = -A (x² + y²) + 2 A z² - q z / k with A = h r / (k a) solves the plate of side a and
    // thickness t exactly.
    let (side, thick) = (0.1_f64, 0.01_f64);
    let outwards = h * rise / (COPPER * side) * (side * side / 2.0 - 2.0 * thick * thick);
    let across = outwards + power / (side * side) * thick / COPPER;
    let [temperature] = &outcome.fields[..] else { panic!("one field") };
    let (low, high) = (temperature.lowest.value - AIR, temperature.highest.value - AIR);
    println!("{low:.4} to {high:.4}, expected {rise:.4} between them");
    assert!(low < rise && rise < high, "{low} {high}");
    near("from the warmest to the coldest point", high - low, across, 0.02);
    near("heat supplied", number(&outcome, "heat_supplied"), power, 1e-6);
    assert_eq!(number(&outcome, "cooling_coefficient"), h);
    near("half the cooling", number(&outcome, "hottest_with_half_the_cooling") - AIR, 2.0 * rise, 0.01);
    near("twice the cooling", number(&outcome, "hottest_with_twice_the_cooling") - AIR, 0.5 * rise, 0.01);
}

/// Two faces with a heat of their own: what both put in leaves over the faces that are left.
#[test]
fn two_heated_faces_put_in_both_their_heats() {
    let h = 25.0;
    let design = part(&[([60.0, 60.0, 60.0], [0.0; 3])]);
    let heated = json!([{"faces": [face(&design, 0, 0.0)], "power": 9}, {"faces": [face(&design, 2, 0.0)], "power": 3}]);
    let outcome = solve(&design, "heat", json!({"heated": heated, "material": "Cu-ETP-R240", "air": AIR, "coefficient": h}));
    near("heat supplied", number(&outcome, "heat_supplied"), 12.0, 1e-6);
    let rise = 12.0 / (h * 4.0 * 0.06 * 0.06);
    near("hottest above the air", outcome.fields[0].highest.value - AIR, rise, 0.02);
    near("coldest above the air", outcome.fields[0].lowest.value - AIR, rise, 0.02);
    // The face with more heat is the warmer one.
    assert!(outcome.fields[0].highest.at[0] < 1.0, "{:?}", outcome.fields[0].highest);
}

/// A base of 50 x 50 x 5 mm with eight fins of 25 x 2 mm and 10 W under it, in still air: as warm as
/// the fins' efficiency has it.
#[test]
fn a_finned_heatsink_is_as_warm_as_its_fins_efficiency_has_it() {
    let (fins, h, power) = (8, 10.0, 10.0);
    let mut boxes = vec![([50.0, 50.0, 5.0], [0.0; 3])];
    boxes.extend((0..fins).map(|i| ([50.0, 2.0, 25.0], [0.0, f64::from(i) * 48.0 / 7.0, 5.0])));
    let design = part(&boxes);
    let outcome = solve(&design, "heat", json!({"heated": face(&design, 2, 0.0), "power": power, "air": AIR}));
    let (tall, thick, wide, base) = (0.025, 0.002, 0.05, 0.005);
    let m = f64::sqrt(2.0 * h * (wide + thick) / (ALUMINIUM * wide * thick));
    let longer = m * (tall + thick / 2.0);
    let fin = 2.0 * (wide + thick) * tall + wide * thick;
    let bare = wide * wide - f64::from(fins) * wide * thick + 4.0 * wide * base;
    let rise = power / (h * (f64::from(fins) * fin * longer.det_tanh() / longer + bare));
    near("hottest above the air", outcome.fields[0].highest.value - AIR, rise, 0.02);
    near("heat supplied", number(&outcome, "heat_supplied"), power, 1e-6);
}

/// A steel bar of 200 x 10 x 10 mm held at one end: its lowest frequency is that of the slender beam,
/// 1.8751² / 2π · √(E I / (ρ A L⁴)). It is square, so it rings alike both ways.
#[test]
fn a_held_bar_rings_at_the_frequency_of_the_beam() {
    let design = part(&[([200.0, 10.0, 10.0], [0.0; 3])]);
    let outcome = solve(&design, "vibration", json!({"fixed": face(&design, 0, 0.0), "modes": 3}));
    let (young, density, side, length) = (210e9_f64, 7850.0, 0.01_f64, 0.2_f64);
    let beam = 1.875_104_f64.det_powi(2) / std::f64::consts::TAU * (young / density).sqrt() * side / 12.0_f64.sqrt() / length.det_powi(2);
    near("first", number(&outcome, "frequency_1"), beam, 0.01);
    near("second", number(&outcome, "frequency_2"), beam, 0.01);
    assert_eq!(outcome.fields.len(), 3);
    // The free end moves most.
    assert!((outcome.fields[0].highest.at[0] - 200.0).abs() < 1e-6, "{:?}", outcome.fields[0].highest);
    assert!(outcome.fields[0].title.starts_with("Mode 1: "), "{}", outcome.fields[0].title);
}

#[test]
fn heat_with_nothing_to_go_in_or_no_face_is_said() {
    let design = part(&[([10.0, 10.0, 10.0], [0.0; 3])]);
    let mut study = Study::new("study-1", find("heat").unwrap());
    study.setup.insert("body".into(), json!("Part"));
    study.setup.insert("heated".into(), json!("F9:gone"));
    study.setup.insert("power".into(), json!(0));
    assert_eq!(study.missing(&design).len(), 1, "{:?}", study.missing(&design));
    study.setup.insert("power".into(), json!(5));
    let missing = study.missing(&design);
    assert!(missing.len() == 1 && missing[0].contains("F9:gone"), "{missing:?}");
}
