#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, clippy::float_arithmetic, clippy::disallowed_methods)]
mod common;
use common::all_fixes;
use solidcore_ops::sweep::{loft_to_point, Curve};
use solidcore_ops::{blend_ordered, Blend, BlendOptions, Body, ChamferCorner, Corners, Order};

fn edges(body: &Body, pairs: &[([f64; 3], [f64; 3])]) -> (Order, Vec<usize>) {
    let (record, order) = body.to_record().unwrap();
    let at = |i: u32, p: [f64; 3]| {
        let q = record.vertices[i as usize].point;
        (q[0] - p[0]).abs() + (q[1] - p[1]).abs() + (q[2] - p[2]).abs() < 1e-6
    };
    let picked = pairs.iter().map(|&(a, b)| {
        record.edges.iter().position(|e| { let [s, t] = e.vertices; (at(s, a) && at(t, b)) || (at(s, b) && at(t, a)) }).unwrap()
    }).collect();
    (order, picked)
}

fn octa() -> Body {
    let sq = [[10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], [0.0, -10.0]];
    let section: Vec<Curve> = (0..4).map(|i| { let (a, b) = (sq[i], sq[(i + 1) % 4]); Curve::Line { start: [a[0], a[1], 0.0], end: [b[0], b[1], 0.0] } }).collect();
    let up = loft_to_point(&section, [0.0, 0.0, 10.0]).unwrap();
    let down = loft_to_point(&section, [0.0, 0.0, -10.0]).unwrap();
    solidcore_ops::boolean::union_all(vec![up, down]).unwrap()
}

#[test]
fn probe_octahedron_one_call_chamfer_corners() {
    all_fixes();
    let v = [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [-10.0, 0.0, 0.0], [0.0, -10.0, 0.0]];
    let mut pairs = vec![];
    for i in 0..4 { pairs.push((v[i], v[(i + 1) % 4])); pairs.push((v[i], [0.0, 0.0, 10.0])); pairs.push((v[i], [0.0, 0.0, -10.0])); }
    let d = 6.0_f64.sqrt();
    for corner in [None, Some(ChamferCorner::Mitre), Some(ChamferCorner::Facet)] {
        let b = octa();
        eprintln!("PROBE octa V0 {}", b.volume(1e-10).unwrap());
        let (order, e) = edges(&b, &pairs);
        let opts = match corner { Some(c) => BlendOptions { chamfer_corner: c, ..BlendOptions::default() }, None => BlendOptions::default() };
        let r = blend_ordered(&b, &order, Blend::Chamfer, &e, &[d], &[], Corners::Filled, opts);
        match r {
            Ok(_) => eprintln!("PROBE {corner:?}: built V {} counts {:?} valid {}", b.volume(1e-10).unwrap(), b.counts().unwrap(), b.check(solidcore_ops::CheckLevel::All).unwrap().is_valid()),
            Err(err) => eprintln!("PROBE {corner:?}: refused {err:?}"),
        }
    }
}
