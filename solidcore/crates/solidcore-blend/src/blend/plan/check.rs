//! The plan's invariants as `BlendPlan::check`: invariants 1, 2 and 6, and the static half
//! of 4.
//!
//! Upstream: none (solidcore's; the blend track, BT-03).
//!
//! Deviations: not ported. Invariants 1 and 2 (BT-03); invariant 6 and the static half of 4
//! come with BT-53 and the first producer that refuses. Invariant 1 measures a rail's
//! distance to its support's surface (a `Face` or `Continued` support), or to the pipe of
//! the track's radius about its edge (`EdgePipe`); a `Blend` support is not measured until
//! a producer writes one. Whether the foot lies inside the trimmed face is the border
//! walker's (BT-08), not this check's.

use super::blend_plan::{BlendPlan, SizeLaw};
use super::event::{EventKind, Resolution, SwitchChoice};
use super::piece::Enclosure;
use super::support::Support;
use super::track::BlendTrack;
use crate::error::blend::PlanDefect;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::query::api_queries::edge_closest_point;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;
use crate::topology::face::p2::surface;
use crate::topology::Brep;

/// Stations along each rail for invariant 1: a check of the certificate the enclosure
/// states, never the certificate.
const STATIONS: u32 = 16;

impl BlendPlan {
    /// Invariants 1, 2 and 6, and the static half of 4. The first defect found, in track
    /// order.
    ///
    /// # Errors
    /// The first [`PlanDefect`] found; a query that fails is
    /// [`PlanDefect::NotRecorded`] by `check`.
    pub fn check(&self, k: &Kernel, b: &mut Brep) -> Result<(), PlanDefect> {
        let tol = b.tolerance();
        for track in &self.tracks {
            rails_on_supports(k, b, track, tol)?;
            pieces_end_in_events(track, tol)?;
        }
        Ok(())
    }
}

fn failed(e: &crate::SolidError) -> PlanDefect {
    PlanDefect::NotRecorded {
        producer: "check",
        why: e.to_string(),
    }
}

/// Invariant 1: every piece's rails lie on its named supports over its whole range.
fn rails_on_supports(k: &Kernel, b: &Brep, track: &BlendTrack, tol: f64) -> Result<(), PlanDefect> {
    for piece in &track.pieces {
        for (side, (rail, support)) in piece.rails.iter().zip(&piece.support).enumerate() {
            let bound = match piece.enclosure {
                Enclosure::Exact => tol,
                Enclosure::Certified { bound } | Enclosure::Bracketed { bound } => {
                    bound.get(side).copied().unwrap_or(tol)
                }
            };
            let [r0, r1] = rail.range;
            for i in 0..=STATIONS {
                let u = r0 + (r1 - r0) * f64::from(i) / f64::from(STATIONS);
                let p = rail.curve.evaluate_point(k, u).map_err(|e| failed(&e))?;
                let distance = distance_to_support(k, b, support, p, track.size)?;
                if distance > bound {
                    return Err(PlanDefect::RailOffSupport {
                        track: track.id.0,
                        piece: piece.id.0,
                        side: u8::from(side == 1),
                        rail_t: u,
                        distance,
                    });
                }
            }
        }
    }
    Ok(())
}

/// How far `p` lies from `support`.
fn distance_to_support(
    k: &Kernel,
    b: &Brep,
    support: &Support,
    p: Point3,
    size: SizeLaw,
) -> Result<f64, PlanDefect> {
    match *support {
        Support::Face { face } | Support::Continued { face, .. } => {
            let Some(s) = surface(b, face).map_err(|e| failed(&e))? else {
                return Err(PlanDefect::NotRecorded {
                    producer: "check",
                    why: "a support face has no surface".into(),
                });
            };
            surface_distance(k, s, p).map_err(|e| failed(&e))
        }
        Support::EdgePipe { edge, .. } => {
            let SizeLaw::Constant(radius) = size else {
                return Ok(0.0);
            };
            let to_edge = edge_closest_point(k, b, edge, p)
                .map_err(|e| failed(&e))?
                .closest
                .distance;
            Ok((to_edge - radius).abs())
        }
        Support::Blend { .. } => Ok(0.0),
    }
}

/// The distance from `p` to the surface `s`, over its natural domain grown by half on each
/// side: a rail's end on the face's edge, or past it by a tolerance, still finds its foot.
fn surface_distance(k: &Kernel, s: &Surface, p: Point3) -> crate::Result<f64> {
    let mut domain = s.natural_uv_domain_with_nurb(k)?;
    domain.expand_relative(0.5);
    let drop = s.drop_point::<NoObject>(
        k,
        p,
        &domain,
        &DropPointOptions {
            want_solutions: true,
            ..DropPointOptions::default()
        },
    )?;
    drop.solutions
        .as_slice()
        .iter()
        .map(|solution| solution.start.solution_value)
        .reduce(f64::min)
        .filter(|_| drop.success)
        .ok_or_else(|| {
            crate::SolidError::invalid_input("blend::plan::check", "no foot on a support")
        })
}

/// Invariant 2: every piece ends in an event; pieces are contiguous; a stop has a refusal.
fn pieces_end_in_events(track: &BlendTrack, tol: f64) -> Result<(), PlanDefect> {
    let length = track
        .chain
        .closed
        .then(|| track.chain.edges.last().map(|e| e.t1))
        .flatten();
    let same = |a: f64, b: f64| {
        (a - b).abs() <= tol || length.is_some_and(|l| ((a - b).abs() - l).abs() <= tol)
    };
    for (i, piece) in track.pieces.iter().enumerate() {
        let [e0, e1] = piece.ends;
        let (Some(a), Some(z)) = (track.event(e0), track.event(e1)) else {
            return Err(PlanDefect::PieceWithoutEvent {
                track: track.id.0,
                piece: piece.id.0,
                end: u8::from(track.event(e0).is_some()),
            });
        };
        for (end, (event, t)) in [(a, piece.spine.t0), (z, piece.spine.t1)]
            .into_iter()
            .enumerate()
        {
            if !same(event.at.t, t) {
                return Err(PlanDefect::PieceWithoutEvent {
                    track: track.id.0,
                    piece: piece.id.0,
                    end: u8::from(end == 1),
                });
            }
        }
        if let Some(next) = track.pieces.get(i + 1) {
            let gap = next.spine.t0 - piece.spine.t1;
            if gap.abs() > tol {
                return Err(PlanDefect::GapBetweenPieces {
                    track: track.id.0,
                    after_piece: piece.id.0,
                    gap,
                });
            }
        }
    }
    if let (Some(l), Some(first), Some(last)) = (length, track.pieces.first(), track.pieces.last())
    {
        // a closed track's pieces go all the way round
        let gap = first.spine.t0 + (l - last.spine.t1);
        if gap.abs() > tol {
            return Err(PlanDefect::GapBetweenPieces {
                track: track.id.0,
                after_piece: last.id.0,
                gap,
            });
        }
    }
    let span = track
        .pieces
        .first()
        .zip(track.pieces.last())
        .map(|(first, last)| [first.spine.t0, last.spine.t1]);
    for e in &track.events {
        let stops = matches!(
            e.kind,
            EventKind::Fold { .. }
                | EventKind::Collapse { .. }
                | EventKind::Switch {
                    choice: SwitchChoice::Stop,
                    ..
                }
        );
        let at_end = span.is_none_or(|[a, z]| same(e.at.t, a) || same(e.at.t, z));
        if stops && e.resolution == Resolution::Continues && !at_end {
            return Err(PlanDefect::EventWithoutResolution {
                track: track.id.0,
                event: e.id.0,
            });
        }
    }
    Ok(())
}
