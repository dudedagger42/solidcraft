//! Regions beside a control point spline that runs along a line for a stretch (#45888).

use cad_geom::det::DetMath;
use cad_values::Vec2;

use crate::*;

type Line = ((f64, f64), (f64, f64));

/// The areas of the regions of `lines` and an open control point spline through `controls`, the
/// smallest first, each point turned by `angle`.
fn areas(lines: &[Line], degree: u8, controls: &[(f64, f64)], angle: f64) -> Vec<f64> {
    let turned = |(x, y): (f64, f64)| {
        let (s, c) = angle.det_sin_cos();
        Vec2::new(c * x - s * y, s * x + c * y)
    };
    let mut sk = Sketch::default();
    for (a, b) in lines {
        sk.add_line(turned(*a), turned(*b), None, None, None).unwrap();
    }
    let pts = controls.iter().map(|p| sk.add_point(turned(*p), None).unwrap()).collect();
    sk.add_curve(CurveKind::Spline { pts, control: true, degree, periodic: false, nurbs: None, handles: Vec::new() }, None).unwrap();
    let mut areas: Vec<f64> = find_profiles(&sk).iter().map(|p| p.area).collect();
    areas.sort_by(f64::total_cmp);
    areas
}

fn assert_areas(found: &[f64], wanted: &[f64], what: &str) {
    let same = found.len() == wanted.len() && found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 2e-3);
    assert!(same, "{what}: {found:?}, not {wanted:?}");
}

/// A triangle of 800 mm² with its right angle at the origin.
const TRIANGLE: [Line; 3] = [((0.0, 0.0), (0.0, 40.0)), ((0.0, 0.0), (40.0, 0.0)), ((0.0, 40.0), (40.0, 0.0))];

/// The spline cuts the corner off, and its last four control points lie on a side: both regions
/// are there, however the drawing is turned and whichever curve is drawn first.
#[test]
fn a_spline_that_leaves_a_line_flat_bounds_the_regions_on_both_sides() {
    let flat = [(0.0, 30.0), (0.0, 22.0), (0.0, 10.0), (5.0, 0.0), (12.0, 0.0), (20.0, 0.0), (30.0, 0.0)];
    let mut back = flat;
    back.reverse();
    for angle in [0.0, 0.3, 1.1] {
        for controls in [flat, back] {
            assert_areas(&areas(&TRIANGLE, 5, &controls, angle), &[71.4087, 728.5913], &format!("turned by {angle}"));
        }
    }
    // The sides split where the spline ends.
    let split =
        [((0.0, 0.0), (0.0, 30.0)), ((0.0, 30.0), (0.0, 40.0)), ((0.0, 0.0), (30.0, 0.0)), ((30.0, 0.0), (40.0, 0.0)), ((0.0, 40.0), (40.0, 0.0))];
    assert_areas(&areas(&split, 5, &flat, 0.0), &[71.4087, 728.5913], "split sides");
}

/// The first and the last piece of this cubic lie on the sides from end to end. Its middle runs
/// from one side to the other.
#[test]
fn a_spline_that_lies_on_a_line_for_a_stretch_bounds_the_regions_on_both_sides() {
    let controls = [(0.0, 30.0), (0.0, 25.0), (0.0, 20.0), (0.0, 15.0), (0.0, 10.0), (10.0, 0.0), (15.0, 0.0), (20.0, 0.0), (25.0, 0.0), (30.0, 0.0)];
    for angle in [0.0, 0.3] {
        let found = areas(&TRIANGLE, 3, &controls, angle);
        assert_eq!(found.len(), 2, "turned by {angle}: {found:?}");
        assert!((found.iter().sum::<f64>() - 800.0).abs() < 2e-3, "turned by {angle}: {found:?}");
    }
}

/// A line that only touches a spline parts the area below it in two, as before.
#[test]
fn a_line_that_only_touches_a_spline_parts_the_regions_where_they_touch() {
    let touching =
        [((0.0, 0.0), (40.0, 0.0)), ((40.0, 0.0), (40.0, 40.0)), ((40.0, 40.0), (0.0, 40.0)), ((0.0, 40.0), (0.0, 0.0)), ((0.0, 5.0), (40.0, 5.0))];
    // The arch's lowest point is at (20, 5).
    let arch = [(0.0, 20.0), (10.0, 0.0), (30.0, 0.0), (40.0, 20.0)];
    assert_areas(&areas(&touching, 3, &arch, 0.0), &[90.0, 90.0, 200.0, 1220.0], "arch");
}
