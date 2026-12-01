//! A chord round on a closed edge is one smooth ring: across its own seam its surface meets
//! itself in position and in normal (#20446). Its skin was interpolated as an open strip, so the
//! two seam sides took their u tangents from two independent end conditions and met at a kink
//! (6.9e-5 rad on the stand-in), which a shell's offset of the round opened into a gap of the
//! wall times the kink.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)] // test

mod common;

use common::edge_at;
use solidcore_ops::blend::{blend, Blend, Corners};
use solidcore_ops::boolean::boolean;
use solidcore_ops::face_surface::FaceSurface;
use solidcore_ops::{make_cylinder, Body, BooleanOp};
use solidcore_record::brep::Surface;

/// A pipe r 20 along x from -120 to 120 with a branch r 8 up the z axis to z = 75, united.
fn pipe_with_branch() -> Body {
    let pipe = make_cylinder([0.0; 3], 20.0, 240.0).unwrap();
    pipe.transform(&[
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [-120.0, 0.0, 0.0, 1.0],
    ])
    .unwrap();
    let branch = make_cylinder([0.0; 3], 8.0, 75.0).unwrap();
    boolean(pipe, branch, BooleanOp::Union).unwrap().unwrap()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    length(cross(a, b)).atan2(d)
}

#[test]
fn a_closed_chord_round_is_smooth_across_its_seam() {
    common::all_fixes();
    let body = pipe_with_branch();
    // the junction passes through (8, 0, 20), on top of the pipe beside the branch
    let junction = edge_at(&body, [8.0, 0.0, 20.0]);
    blend(&body, Blend::Chord, &[junction], &[3.0], &[], Corners::Filled).unwrap();
    let (record, _) = body.to_record().unwrap();
    let rings: Vec<usize> = record
        .faces
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            matches!(
                f.surface,
                Surface::Spline { .. } | Surface::RationalSpline { .. }
            )
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(rings.len(), 1, "one skinned chord face");
    let ring = FaceSurface::of(&record, rings[0]).unwrap();
    let [[u0, u1], [v0, v1]] = ring.domain();
    let h = 1e-6 * (u1 - u0);
    let mut worst_gap: f64 = 0.0;
    let mut worst_kink: f64 = 0.0;
    for i in 1..8 {
        let v = v0 + (v1 - v0) * f64::from(i) / 8.0;
        let start = ring.point([u0, v]).unwrap();
        let end = ring.point([u1, v]).unwrap();
        let su_start = sub(ring.point([u0 + h, v]).unwrap(), start);
        let su_end = sub(end, ring.point([u1 - h, v]).unwrap());
        let kink = angle(ring.normal([u0, v]).unwrap(), ring.normal([u1, v]).unwrap());
        eprintln!(
            "v {v:.4}: gap {:.3e} kink {kink:.3e} S_u angle {:.3e} |S_u| {:.9} {:.9}",
            length(sub(start, end)),
            angle(su_start, su_end),
            length(su_start) / h,
            length(su_end) / h
        );
        worst_gap = worst_gap.max(length(sub(start, end)));
        worst_kink = worst_kink.max(kink);
    }
    assert!(worst_gap <= 1e-9, "the ring opens by {worst_gap:e} at its seam");
    assert!(
        worst_kink <= 1e-9,
        "the ring kinks by {worst_kink:e} rad at its seam"
    );
}
