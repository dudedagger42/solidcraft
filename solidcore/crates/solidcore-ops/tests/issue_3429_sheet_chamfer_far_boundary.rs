//! core#3429: a chamfer on a corner of an open square tube that shares its sheet body with a
//! separate circular tube, whose closed rims the chamfer does not touch.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

mod common;

use common::*;
use solidcore::kernel::Kernel;
use solidcore::topology::brep::validation::{check_brep, CheckLevel};
use solidcore_ops::sweep::{extrude, Curve, DraftCorner};
use solidcore_ops::{blend, chamfer_sides_facing, Blend, Body, ChamferSecond, Corners};
use std::f64::consts::{FRAC_PI_2, SQRT_2, TAU};

const Z: [f64; 3] = [0.0, 0.0, 1.0];

fn line(a: [f64; 2], b: [f64; 2]) -> Curve {
    Curve::Line {
        start: [a[0], a[1], 0.0],
        end: [b[0], b[1], 0.0],
    }
}

fn arc(center: [f64; 2], radius: f64, start: f64, end: f64) -> Curve {
    Curve::Arc {
        center: [center[0], center[1], 0.0],
        axis: Z,
        reference: [1.0, 0.0, 0.0],
        radius,
        start,
        end,
    }
}

fn walls(profile: &[Curve]) -> Body {
    extrude(profile, Z, 10.0, 0.0, DraftCorner::default(), false).unwrap()
}

fn sheet(with_circle: bool) -> Body {
    let p = [[0.0, 0.0], [80.0, 0.0], [80.0, 80.0], [0.0, 80.0]];
    let square: Vec<Curve> = (0..4).map(|i| line(p[i], p[(i + 1) % 4])).collect();
    let b = walls(&square);
    if !with_circle {
        return b;
    }
    let tube = walls(&[arc([35.0, 35.0], 15.0, 0.0, TAU)]);
    solidcore_ops::stitch::sew(&[&b, &tube], 1e-6).unwrap().body
}

fn faces(b: &Body) -> usize {
    kernel_copy(b).1.face_list().len()
}

fn level2_clean(b: &Body) {
    let (mut k, mut brep): (Kernel, _) = kernel_copy(b);
    let check = check_brep(&mut k, &mut brep, CheckLevel::Level2).unwrap();
    assert!(check.lines().is_empty(), "{:?}", check.lines());
}

fn chamfered(b: &Body, before: usize, area: f64, d: f64, how: &str) {
    assert_eq!(faces(b), before + 1, "{how} {d}");
    level2_clean(b);
    let (_, order) = b.to_record().unwrap();
    let bevel = b
        .planar_face_areas(&order)
        .unwrap()
        .into_iter()
        .find(|(n, _)| n[0].abs() > 0.5 && n[1].abs() > 0.5)
        .unwrap_or_else(|| panic!("{how} {d}: no bevel"))
        .1;
    assert!(rel(bevel, d * SQRT_2 * 10.0) < 1e-6, "{how} {d}: {bevel}");
    let want = area - 2.0 * d * 10.0 + d * SQRT_2 * 10.0;
    assert!(rel(b.area(1e-8).unwrap(), want) < 1e-6, "{how} {d}");
}

#[test]
fn a_corner_of_a_two_shell_sheet_chamfers_beside_a_closed_rim() {
    let input = sheet(true);
    let before = faces(&input);
    let area = input.area(1e-8).unwrap();
    for d in [2.0, 5.0, 9.0, 20.0] {
        let b = sheet(true);
        let e = edge_at(&b, [0.0, 0.0, 5.0]);
        blend(&b, Blend::Chamfer, &[e], &[d], &[], Corners::Filled)
            .unwrap_or_else(|error| panic!("equal {d}: {error}"));
        chamfered(&b, before, area, d, "equal");

        let b = sheet(true);
        let e = edge_at(&b, [0.0, 0.0, 5.0]);
        chamfer_sides_facing(&b, &[e], d, ChamferSecond::Distance(d), [1.0, 0.0, 0.0])
            .unwrap_or_else(|error| panic!("two distances {d}: {error}"));
        chamfered(&b, before, area, d, "two distances");
    }
    let b = sheet(true);
    let e = edge_at(&b, [0.0, 0.0, 5.0]);
    blend(&b, Blend::Round, &[e], &[5.0], &[], Corners::Filled).unwrap();
    assert_eq!(faces(&b), before + 1);
    level2_clean(&b);
}

#[test]
fn an_oversize_chamfer_on_the_two_shell_sheet_refuses_with_a_size() {
    let b = sheet(true);
    let e = edge_at(&b, [0.0, 0.0, 5.0]);
    let error = blend(&b, Blend::Chamfer, &[e], &[85.0], &[], Corners::Filled)
        .unwrap_err()
        .to_string();
    eprintln!("{error}");
    assert!(!error.contains("1005"), "{error}");
}

#[test]
fn the_square_tube_alone_still_chamfers() {
    let input = sheet(false);
    let before = faces(&input);
    let area = input.area(1e-8).unwrap();
    for d in [2.0, 5.0, 9.0, 20.0] {
        let b = sheet(false);
        let e = edge_at(&b, [0.0, 0.0, 5.0]);
        blend(&b, Blend::Chamfer, &[e], &[d], &[], Corners::Filled).unwrap();
        chamfered(&b, before, area, d, "square");
    }
}

#[test]
fn a_one_shell_sheet_with_an_arc_rim_chamfers() {
    let chain = [
        line([0.0, 80.0], [0.0, 0.0]),
        line([0.0, 0.0], [80.0, 0.0]),
        arc([80.0, 40.0], 40.0, -FRAC_PI_2, FRAC_PI_2),
    ];
    let input = walls(&chain);
    let before = faces(&input);
    let area = input.area(1e-8).unwrap();
    for d in [2.0, 5.0, 9.0, 20.0] {
        let b = walls(&chain);
        let e = edge_at(&b, [0.0, 0.0, 5.0]);
        blend(&b, Blend::Chamfer, &[e], &[d], &[], Corners::Filled)
            .unwrap_or_else(|error| panic!("arc rim {d}: {error}"));
        chamfered(&b, before, area, d, "arc rim");
    }
}
