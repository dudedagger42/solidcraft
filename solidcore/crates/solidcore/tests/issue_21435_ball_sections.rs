//! #21435: the refusals before a round or chamfer is built solve the ball's sections along each
//! blended edge. Where every section along the edge is one section moved along it (a straight
//! edge between planes, a rim between coaxial faces), the regularity check does not search
//! between its 32 stations for a lower margin, and the break-through check reuses the cut
//! check's sections at the same stations. The counts are of `ball_section_at`'s solves.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use solidcore::blend::fillet_executive::session::FilletSession;
use solidcore::boolean::api_brep::{boolean_difference, boolean_union};
use solidcore::geom::attribute::{AttributeStore, ObjectKey};
use solidcore::mass::integrator::properties::{brep_volume, PropertyAttributes};
use solidcore::math::Point3;
use solidcore::primitive::api_primitives::{create_box, create_cylinder};
use solidcore::query::api_queries::edge_closest_point;
use solidcore::topology::EdgeId;
use solidcore::{Brep, Kernel};

fn pick(k: &Kernel, b: &Brep, q: Point3) -> EdgeId {
    b.edges()
        .ids()
        .filter_map(|e| {
            edge_closest_point(k, b, e, q)
                .ok()
                .map(|c| (e, c.closest.distance))
        })
        .filter(|&(_, d)| d <= 0.1)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("edge")
        .0
}

fn volume(k: &Kernel, b: &mut Brep) -> f64 {
    let store = AttributeStore::default();
    let attrs = PropertyAttributes {
        store: &store,
        key_of: &|_| ObjectKey(0),
    };
    brep_volume(k, b, 1e-7, &attrs).unwrap()
}

/// Blends the edges through `at` by `r` (`xsect` 1 a round, 0 a chamfer): the ball sections
/// solved, and the volume built.
fn blend(k: &mut Kernel, mut b: Brep, at: &[Point3], r: f64, xsect: u32) -> (u64, f64) {
    let edges: Vec<EdgeId> = at.iter().map(|&q| pick(k, &b, q)).collect();
    k.work_counters.reset();
    let mut session = FilletSession::new(k, &mut b).unwrap();
    session
        .prepare_constant_radius_edges(k, &edges, r, xsect, 2, 0.0)
        .unwrap();
    let done = session.do_fillet(k);
    assert!(done.is_ok(), "{done:?}: {}", session.error_info().comment);
    drop(session);
    let sections = k.work_counters.ball_sections();
    let v = volume(k, &mut b);
    eprintln!(
        "{} edges r {r} xsect {xsect}: {sections} ball sections, volume {v:.17e}",
        at.len()
    );
    (sections, v)
}

fn block(k: &mut Kernel) -> Brep {
    create_box(k, Point3::ZERO, 40.0, 30.0, 20.0).unwrap()
}

/// A 40 x 30 x 20 block's top front edge rounded r 2 and chamfered 2: a straight edge between
/// planes. The ball's regularity is judged at the 32 stations and the cut check solves the same
/// 32; the search for the least margin between them (84 more) does not run, as every section
/// is the first moved along the edge. 148 on main.
#[test]
fn a_block_edge_skips_the_search_between_its_stations() {
    for (xsect, lost) in [(1, (1.0 - std::f64::consts::PI / 4.0) * 4.0), (0, 2.0)] {
        let mut k = Kernel::default();
        let b = block(&mut k);
        let (sections, v) = blend(&mut k, b, &[Point3::new(20.0, 0.0, 20.0)], 2.0, xsect);
        let want = 24000.0 - 40.0 * lost;
        assert!(
            (v - want).abs() <= 1e-9 * want,
            "xsect {xsect}: {v} vs {want}"
        );
        assert_eq!(sections, 2 * 32, "xsect {xsect}");
    }
}

/// A cylinder r 5, h 10, its top rim rounded r 1: a circle between a plane square to its axis
/// and a coaxial cylinder, every section the first turned about the axis.
#[test]
fn a_cylinder_rim_skips_the_search_between_its_stations() {
    let mut k = Kernel::default();
    let b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
    let (sections, v) = blend(&mut k, b, &[Point3::new(0.0, 5.0, 10.0)], 1.0, 1);
    // Pappus: the corner's area (1 - pi/4) at its centroid's radius 5 - (10 - 3 pi)/(12 - 3 pi)
    let pi = std::f64::consts::PI;
    let rho = 5.0 - (10.0 - 3.0 * pi) / (12.0 - 3.0 * pi);
    let want = pi * 250.0 - (1.0 - pi / 4.0) * 2.0 * pi * rho;
    assert!((v - want).abs() <= 1e-7 * want, "{v} vs {want}");
    assert_eq!(sections, 2 * 32);
}

/// A boss r 5 on a 30 x 30 x 5 plate, its root rounded r 1: a concave circle between the
/// plate's top and the coaxial boss. No cut or break-through check runs for a concave edge:
/// the 32 stations and one more section. 117 on main.
#[test]
fn a_boss_root_skips_the_search_between_its_stations() {
    let mut k = Kernel::default();
    let plate = create_box(&mut k, Point3::new(-15.0, -15.0, 0.0), 30.0, 30.0, 5.0).unwrap();
    let boss = create_cylinder(&mut k, Point3::new(0.0, 0.0, 5.0), 5.0, 5.0).unwrap();
    let b = boolean_union(&mut k, plate, boss).unwrap();
    let (sections, _) = blend(&mut k, b, &[Point3::new(5.0, 0.0, 5.0)], 1.0, 1);
    assert_eq!(sections, 32 + 1);
}

/// The block over a pocket cut up from below to 5 under its top: the pocket's faces share no
/// edge with the blended faces, so the break-through check judges the round's sections too. It
/// reuses the cut check's 32 (the same stations, solved from the same guesses), solving only
/// its own stations between the band's events.
#[test]
fn the_break_through_check_reuses_the_cut_check_s_sections() {
    let mut k = Kernel::default();
    let b = block(&mut k);
    let pocket = create_box(&mut k, Point3::new(5.0, 5.0, -1.0), 30.0, 20.0, 16.0).unwrap();
    let b = boolean_difference(&mut k, b, pocket).unwrap();
    let (sections, v) = blend(&mut k, b, &[Point3::new(20.0, 0.0, 20.0)], 2.0, 1);
    let want = 24000.0 - 30.0 * 20.0 * 15.0 - 40.0 * (1.0 - std::f64::consts::PI / 4.0) * 4.0;
    assert!((v - want).abs() <= 1e-9 * want, "{v} vs {want}");
    // the regularity's 32, the cut check's 32 and 2 of the break-through check's own; 182 on
    // main (116, 32 and 34)
    assert_eq!(sections, 32 + 32 + 2);
}

/// A 40 x 40 x 10 plate with 3 x 3 holes r 2, every top rim rounded 0.5: 64 sections a rim.
/// 148 a rim on main.
#[test]
fn hole_rims_skip_the_search_between_their_stations() {
    let n = 3;
    let mut k = Kernel::default();
    let mut b = create_box(&mut k, Point3::ZERO, 40.0, 40.0, 10.0).unwrap();
    let mut rims = Vec::new();
    for i in 0..n {
        for j in 0..n {
            let (x, y) = (8.0 + 12.0 * f64::from(i), 8.0 + 12.0 * f64::from(j));
            let hole = create_cylinder(&mut k, Point3::new(x, y, -1.0), 2.0, 12.0).unwrap();
            b = boolean_difference(&mut k, b, hole).unwrap();
            rims.push(Point3::new(x + 2.0, y, 10.0));
        }
    }
    let (sections, _) = blend(&mut k, b, &rims, 0.5, 1);
    assert_eq!(sections, 2 * 32 * rims.len() as u64);
}

/// Not a check: the time of the blends above and of 25 hole rims, for the pull request
/// (`--ignored --nocapture`).
#[test]
#[ignore = "timing harness"]
fn timings() {
    let time = |name: &str, f: &mut dyn FnMut()| {
        let runs = 5;
        let mut best = f64::MAX;
        for _ in 0..runs {
            let t0 = std::time::Instant::now();
            f();
            best = best.min(t0.elapsed().as_secs_f64());
        }
        eprintln!("timing {name}: best of {runs} {:.1} ms", best * 1e3);
    };
    time("block edge round r2", &mut || {
        let mut k = Kernel::default();
        let b = block(&mut k);
        blend(&mut k, b, &[Point3::new(20.0, 0.0, 20.0)], 2.0, 1);
    });
    time("block edge chamfer 2", &mut || {
        let mut k = Kernel::default();
        let b = block(&mut k);
        blend(&mut k, b, &[Point3::new(20.0, 0.0, 20.0)], 2.0, 0);
    });
    time("cylinder rim round r1", &mut || {
        let mut k = Kernel::default();
        let b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        blend(&mut k, b, &[Point3::new(0.0, 5.0, 10.0)], 1.0, 1);
    });
    let plate = |k: &mut Kernel| {
        let mut b = create_box(k, Point3::ZERO, 100.0, 100.0, 10.0).unwrap();
        let mut rims = Vec::new();
        for i in 0..5 {
            for j in 0..5 {
                let (x, y) = (10.0 + 20.0 * f64::from(i), 10.0 + 20.0 * f64::from(j));
                let hole = create_cylinder(k, Point3::new(x, y, -1.0), 3.0, 12.0).unwrap();
                b = boolean_difference(k, b, hole).unwrap();
                rims.push(Point3::new(x + 3.0, y, 10.0));
            }
        }
        (b, rims)
    };
    for (name, xsect) in [("25 hole rims round r1", 1), ("25 hole rims chamfer 1", 0)] {
        let runs = 3;
        let mut best = f64::MAX;
        for _ in 0..runs {
            let mut k = Kernel::default();
            let (b, rims) = plate(&mut k);
            let t0 = std::time::Instant::now();
            blend(&mut k, b, &rims, 1.0, xsect);
            best = best.min(t0.elapsed().as_secs_f64());
        }
        eprintln!(
            "timing {name}: best of {runs} {:.1} ms (blend only)",
            best * 1e3
        );
    }
}
