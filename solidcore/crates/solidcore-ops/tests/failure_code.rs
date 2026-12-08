//! A failed call's [`FailureCode`]: the kernel's kind and operation of the error it failed
//! with, the same in [`session::take_failure_code`] and in the failure callback, and the same
//! for the same failure whatever its numbers.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)] // test helpers

#[path = "../../solidcore/tests/support/solidcraft_fixes.rs"]
mod solidcraft_fixes;

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use solidcore_ops::session::{self, Failure};
use solidcore_ops::*;

/// A 2 thick wall, 30 x 2 x 10, both its top edges rounded at `radius`: past 1 the two rounds'
/// bands overlap on the 2 wide top.
fn round_wall_top(radius: f64) -> Result<()> {
    all_fixes();
    let b = make_box([0.0; 3], [30.0, 2.0, 10.0]).unwrap();
    let edges = [
        edge_at(&b, [15.0, 0.0, 10.0]),
        edge_at(&b, [15.0, 2.0, 10.0]),
    ];
    blend(&b, Blend::Round, &edges, &[radius], &[], Corners::Filled).map(drop)
}

/// A round larger than the wall's top allows is refused with the size that fits, found from
/// the kernel's failure: its code is that kernel error's kind and operation (a kind the kernel
/// defines, not ops' own), on the call that rounds; the callback is handed the same code the
/// thread takes after the call; two such rounds of other sizes fail with one code; and a round
/// that builds leaves none.
#[test]
fn a_round_too_large_gives_the_kernels_code_to_the_caller_and_the_callback() {
    let seen: Arc<Mutex<Vec<FailureCode>>> = Arc::default();
    let s = Arc::clone(&seen);
    // the callback runs on the calling thread; other tests' calls run on others
    let me = std::thread::current().id();
    session::set_failure_hook(Some(Arc::new(move |f: &Failure<'_>| {
        if std::thread::current().id() == me {
            s.lock().unwrap().push(f.code);
        }
    })));
    let _ = session::take_failure_code();
    let r = round_wall_top(1.5);
    let code = session::take_failure_code();
    let other = round_wall_top(1.8);
    let other_code = session::take_failure_code();
    session::set_failure_hook(None);

    assert!(matches!(r, Err(Error::TooLarge { .. })), "{r:?}");
    assert!(matches!(other, Err(Error::TooLarge { .. })), "{other:?}");
    let code = code.unwrap();
    assert_eq!(code.call, "blend");
    // the kernel's failure the size was found for, not one ops decided
    assert_ne!(code.kind, FailureCode::OPS, "{code}");
    assert!(!code.operation.is_empty());
    assert_eq!(other_code, Some(code), "one failure, one code");
    assert_eq!(seen.lock().unwrap().first(), Some(&code));

    round_wall_top(0.5).unwrap();
    assert_eq!(
        session::take_failure_code(),
        None,
        "a call that builds leaves no code"
    );
}

/// The split-invariance suite's rows that fail (blend track DESIGN.md 3.1; their bodies and
/// picks as `tangent_rollover.rs` builds them): a blend's failure reaches the caller with the
/// kernel's kind, never as a bare status.
#[allow(clippy::disallowed_methods)] // the split planes' axes, not ops geometry
mod split_rows {
    use solidcore_ops::blend::{tangent_chain, Blend, Corners};
    use solidcore_ops::boolean::boolean;
    use solidcore_ops::split::{split_faces, Tool};
    use solidcore_ops::{
        blend_with, make_box, make_cylinder, session, BlendOptions, Body, BooleanOp, Error,
        FailureCode,
    };
    use solidcore_record::brep::Surface as RecordSurface;

    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];
    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    #[derive(Clone, Copy, Debug)]
    enum Base {
        Box,
        CylRim,
        LBlock,
        BossFoot,
        Corner3,
        TwoEdges,
    }

    /// The face through the first point split by the plane through the second, of the normal.
    type Split = ([f64; 3], [f64; 3], [f64; 3]);

    const TOP: [f64; 3] = [20.0, 15.0, 20.0];
    const FRONT: [f64; 3] = [20.0, 0.0, 5.0];
    const SIDE: [f64; 3] = [0.0, 15.0, 10.0];
    const DISC: [f64; 3] = [0.0, 0.0, 20.0];
    const FLOOR: [f64; 3] = [20.0, 10.0, 10.0];
    const WALL: [f64; 3] = [20.0, 20.0, 20.0];
    const BOSS: [f64; 3] = [30.0, 40.0, 20.0];
    const BOX_E: &[[f64; 3]] = &[[20.0, 0.0, 20.0]];
    const RIM_E: &[[f64; 3]] = &[[0.0, 15.0, 20.0]];
    const RIM_E2: &[[f64; 3]] = &[
        [0.0, 15.0, 20.0],
        [14.772_116_295_183_121, 2.604_722_665_003_955, 20.0],
    ];
    const L_E: &[[f64; 3]] = &[[20.0, 20.0, 10.0]];
    const FOOT_E: &[[f64; 3]] = &[[30.0, 40.0, 10.0]];
    const C3_TOP: &[[f64; 3]] = &[
        [20.0, 0.0, 20.0],
        [0.0, 15.0, 20.0],
        [0.0, 0.0, 10.0],
        [0.0, 1.0, 20.0],
    ];
    const C3_FRONT: &[[f64; 3]] = &[
        [20.0, 0.0, 20.0],
        [0.0, 15.0, 20.0],
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 19.0],
    ];
    const TWO_E: &[[f64; 3]] = &[[20.0, 0.0, 20.0], [20.0, 30.0, 20.0]];

    /// A row: its id, base, splits, picks, and whether it is run as a round as well.
    type Row = (
        &'static str,
        Base,
        &'static [Split],
        &'static [[f64; 3]],
        bool,
    );

    /// The 28 rows: 13 transforms as a round and as an equal chamfer, and the two
    /// chamfer-only rows.
    #[rustfmt::skip]
    const ROWS: &[Row] = {
        use Base::{BossFoot, Box as Bx, Corner3, CylRim, LBlock, TwoEdges};
        &[
        ("box-2strips", Bx, &[(TOP, [0.0, 1.0, 0.0], Y), (TOP, [0.0, 2.5, 0.0], Y)], BOX_E, true),
        ("box-3strips", Bx, &[(TOP, [0.0, 1.0, 0.0], Y), (TOP, [0.0, 2.0, 0.0], Y), (TOP, [0.0, 3.0, 0.0], Y)], BOX_E, true),
        ("lblock-2strips-floor", LBlock, &[(FLOOR, [0.0, 19.0, 0.0], Y), (FLOOR, [0.0, 17.5, 0.0], Y)], L_E, true),
        ("lblock-3strips-floor", LBlock, &[(FLOOR, [0.0, 19.0, 0.0], Y), (FLOOR, [0.0, 18.0, 0.0], Y), (FLOOR, [0.0, 17.0, 0.0], Y)], L_E, true),
        ("lblock-2strips-wall", LBlock, &[(WALL, [0.0, 0.0, 11.0], Z), (WALL, [0.0, 0.0, 12.5], Z)], L_E, true),
        ("bossfoot-2strips-cyl", BossFoot, &[(BOSS, [0.0, 0.0, 11.0], Z), (BOSS, [0.0, 0.0, 12.0], Z)], FOOT_E, true),
        ("bossfoot-3strips-cyl", BossFoot, &[(BOSS, [0.0, 0.0, 11.0], Z), (BOSS, [0.0, 0.0, 11.8], Z), (BOSS, [0.0, 0.0, 12.5], Z)], FOOT_E, true),
        ("box-slant", Bx, &[(TOP, [0.0, 2.0, 0.0], [-0.1, 1.0, 0.0])], BOX_E, true),
        ("cylrim-slant-side", CylRim, &[(SIDE, [0.0, 0.0, 17.0], [-0.05, 0.0, 1.0])], RIM_E, true),
        ("bossfoot-slant-cyl", BossFoot, &[(BOSS, [30.0, 30.0, 13.0], [0.05, 0.0, 1.0])], FOOT_E, true),
        ("twoedges-slant-both", TwoEdges, &[(TOP, [0.0, 2.0, 0.0], [-0.65, 1.0, 0.0])], TWO_E, true),
        ("corner3-corner-strip-top", Corner3, &[(TOP, [0.0, 2.0, 0.0], Y)], C3_TOP, true),
        ("corner3-corner-strip-front", Corner3, &[(FRONT, [0.0, 0.0, 18.0], Z)], C3_FRONT, true),
        ("cylrim-across-top", CylRim, &[(DISC, [5.0, 0.0, 0.0], X)], RIM_E2, false),
        ("cylrim-across-top-1pick", CylRim, &[(DISC, [5.0, 0.0, 0.0], X)], RIM_E, false),
        ]
    };

    fn union(a: Body, b: Body) -> Body {
        boolean(a, b, BooleanOp::Union).unwrap().unwrap()
    }

    fn base_body(base: Base) -> Body {
        match base {
            Base::Box | Base::Corner3 | Base::TwoEdges => {
                make_box([0.0; 3], [40.0, 30.0, 20.0]).unwrap()
            }
            Base::CylRim => make_cylinder([0.0; 3], 15.0, 20.0).unwrap(),
            Base::LBlock => union(
                make_box([0.0; 3], [40.0, 30.0, 10.0]).unwrap(),
                make_box([0.0, 20.0, 10.0], [40.0, 10.0, 20.0]).unwrap(),
            ),
            Base::BossFoot => union(
                make_box([0.0; 3], [60.0, 60.0, 10.0]).unwrap(),
                make_cylinder([30.0, 30.0, 10.0], 10.0, 15.0).unwrap(),
            ),
        }
    }

    const fn size_of(base: Base) -> f64 {
        match base {
            Base::Box | Base::LBlock | Base::Corner3 => 4.0,
            Base::CylRim | Base::BossFoot => 3.0,
            Base::TwoEdges => 6.0,
        }
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    }

    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    fn split_by(b: &Body, &(face_at, origin, normal): &Split) -> Body {
        let (_, order) = b.to_record().unwrap();
        let face = b.face_at(&order, face_at, 1e-5).unwrap().unwrap();
        let n = unit(normal);
        let u = unit(cross(n, if n[0].abs() < 0.9 { X } else { Y }));
        let tool = Tool {
            surface: RecordSurface::Plane {
                origin,
                u_axis: u,
                v_axis: cross(n, u),
            },
            domain: [[-500.0, 500.0], [-500.0, 500.0]],
        };
        split_faces(b, &order, &[face], &[tool]).unwrap().unwrap().0
    }

    /// Each row as a round (where it has one) and as an equal chamfer: what the ops call gave
    /// and the thread's failure code after it.
    fn run(
        &(id, base, splits, picks, round): &Row,
    ) -> Vec<(String, Result<(), Error>, Option<FailureCode>)> {
        let kinds: &[(Blend, &str)] = if round {
            &[(Blend::Round, "round"), (Blend::Chamfer, "chamfer")]
        } else {
            &[(Blend::Chamfer, "chamfer")]
        };
        kinds
            .iter()
            .map(|&(kind, name)| {
                let mut b = base_body(base);
                for s in splits {
                    b = split_by(&b, s);
                }
                let picked = solidcore_ops::pick::edges(&b, picks, 1e-4)
                    .unwrap()
                    .unwrap();
                let edges = tangent_chain(&b, None, &picked, &[], 2f64.to_radians())
                    .unwrap()
                    .members;
                let _ = session::take_failure_code();
                let r = blend_with(
                    &b,
                    kind,
                    &edges,
                    &[size_of(base)],
                    &[],
                    Corners::Filled,
                    BlendOptions::default(),
                )
                .map(drop);
                (format!("{id}-{name}"), r, session::take_failure_code())
            })
            .collect()
    }

    /// Each row's outcome today, by variant name (`built` where it builds), sorted by id.
    const OUTCOMES: &[(&str, &str)] = &[
        ("bossfoot-2strips-cyl-chamfer", "TooLarge"),
        ("bossfoot-2strips-cyl-round", "TooLarge"),
        ("bossfoot-3strips-cyl-chamfer", "TooLarge"),
        ("bossfoot-3strips-cyl-round", "TooLarge"),
        ("bossfoot-slant-cyl-chamfer", "TooLarge"),
        ("bossfoot-slant-cyl-round", "TooLarge"),
        ("box-2strips-chamfer", "BlendFailed"),
        ("box-2strips-round", "BlendFailed"),
        ("box-3strips-chamfer", "BlendFailed"),
        ("box-3strips-round", "BlendFailed"),
        ("box-slant-chamfer", "built"),
        ("box-slant-round", "built"),
        ("corner3-corner-strip-front-chamfer", "BlendFailed"),
        ("corner3-corner-strip-front-round", "TooLarge"),
        ("corner3-corner-strip-top-chamfer", "BlendFailed"),
        ("corner3-corner-strip-top-round", "TooLarge"),
        ("cylrim-across-top-1pick-chamfer", "BlendFailed"),
        ("cylrim-across-top-chamfer", "BlendFailed"),
        ("cylrim-slant-side-chamfer", "TooLarge"),
        ("cylrim-slant-side-round", "TooLarge"),
        ("lblock-2strips-floor-chamfer", "TooLarge"),
        ("lblock-2strips-floor-round", "TooLarge"),
        ("lblock-2strips-wall-chamfer", "TooLarge"),
        ("lblock-2strips-wall-round", "TooLarge"),
        ("lblock-3strips-floor-chamfer", "TooLarge"),
        ("lblock-3strips-floor-round", "TooLarge"),
        ("twoedges-slant-both-chamfer", "built"),
        ("twoedges-slant-both-round", "built"),
    ];

    /// None of the 28 rows fails with a bare [`Error::Status`], and each that fails leaves the
    /// kernel's kind of its failure (not ops' own, 0) in its failure code.
    #[test]
    fn the_split_rows_that_fail_keep_the_kernels_kind() {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(6));
        let all: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    std::thread::Builder::new()
                        .stack_size(64 << 20)
                        .spawn_scoped(scope, || {
                            session::set_thread_fixes(
                                super::solidcraft_fixes::solidcraft_fix_names(),
                            )
                            .unwrap();
                            let mut done = Vec::new();
                            while let Some(row) =
                                ROWS.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                            {
                                done.extend(run(row));
                            }
                            done
                        })
                        .unwrap()
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap())
                .collect()
        });
        assert_eq!(all.len(), 28);
        let mut got: Vec<(String, &str)> = all
            .iter()
            .map(|(id, r, _)| (id.clone(), r.as_ref().err().map_or("built", Error::name)))
            .collect();
        got.sort();
        let want: Vec<(String, &str)> = OUTCOMES
            .iter()
            .map(|&(id, o)| (id.to_string(), o))
            .collect();
        assert_eq!(got, want, "a row's outcome moved");
        let wrong: Vec<String> = all
            .iter()
            .filter_map(|(id, r, code)| match (r, code) {
                (Ok(()), _) => None,
                (Err(e @ Error::Status(_)), _) => Some(format!("{id}: bare {e:?}")),
                (Err(_), Some(c)) if c.kind != FailureCode::OPS => None,
                (Err(e), c) => Some(format!("{id}: {e:?} with code {c:?}")),
            })
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
