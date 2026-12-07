//! The corner's class: the one value every blended vertex has, saying what is built there.
//!
//! Upstream: none (solidcore's; the blend track's contract, step 0). The fork's
//! `SmBlendCorner` names a corner by a tag ([`BlendCorner`]) on the old corner object
//! ([`FilletCornerKind`]); this is the sum of both, with the corners nobody builds named.
//!
//! | Rust                               | What it stands for today                                        |
//! |------------------------------------|-----------------------------------------------------------------|
//! | [`CornerClass`]                    | `FilletCorner::blend` and `FilletCorner::kind` together         |
//! | [`CornerClass::from_tag`]          | a corner whose `blend` is set                                   |
//! | [`CornerClass::Legacy`]            | a corner whose `blend` is `None`                                |
//! | [`CornerClass::Unbuilt`]           | `FilletCorner::create`'s `None` and `Unsupported` exits         |
//! | [`CornerClass::as_blend_corner`]   | the tag again (`m_eEvent`, `m_eTurn`, `m_eEnd`)                 |
//! | [`SetbackDecline`]                 | the exits of `blend_corner::setback::classify_setback` that take no Setback |
//!
//! Deviations: not ported. Types only: nothing here reads a body.

use crate::blend::blend_corner::event::{BlendCorner, BlendCornerEvent, BlendEnd, BlendTurn};
use crate::blend::ids::FilletCornerKind;
use crate::topology::{EdgeId, FaceId};

/// What is built at a blended vertex. Total: every blended vertex has exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerClass {
    /// One blend ends at the vertex.
    End(BlendEnd),
    /// Two blends continue each other G1, on a shared section.
    Join(JoinKind),
    /// Two blends of one convexity turn at the side edge(s) between their faces.
    Turn {
        /// Mitred or Swept.
        mode: BlendTurn,
        /// Which edges the turn has to work with.
        shape: TurnShape,
    },
    /// Rounds that one ball touches, every edge at the vertex blended.
    Ball(BallKind),
    /// Chamfers at a vertex where every edge is chamfered, closed by their planes.
    Chamfer(ChamferKind),
    /// A convex and a concave blend continuing each other G1 across a tangent seam.
    Mixed,
    /// A convex and a concave round sharing a face, with no crossing to mitre on: one is
    /// built first and the other rolls over its surface.
    RollOver {
        /// The arm of the region (its index in the region's `tracks`) whose blend is built
        /// first: the convex round's.
        first: u8,
        /// Ledge or cusp.
        kind: RollOverKind,
    },
    /// Three or more blends, every edge at the vertex blended, each set back and the hole
    /// between them filled.
    Setback {
        /// The fill's order (1: G1, 2: G2).
        order: u8,
        /// Which fill.
        fill: SetbackFillKind,
        /// Why the corner is set back.
        why: SetbackWhy,
    },
    /// Built by an old corner, uncertified. A list that only shrinks.
    Legacy {
        /// The old corner.
        kind: FilletCornerKind,
        /// The exit `classify_setback` took, where it ran and took no Setback.
        declined: Option<SetbackDecline>,
    },
    /// Not built, with its name.
    Unbuilt(Unbuilt),
}

/// How two blends join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JoinKind {
    /// Two blended edges continuing each other.
    Plain,
    /// One closed blended edge meeting itself.
    Closed,
    /// The section continues across a tangent rim, on the continued supports.
    Cliff {
        /// The two pieces of the original rim that meet at the contact.
        rim: [EdgeId; 2],
        /// The cliff face both pieces bound.
        cliff: FaceId,
    },
    /// The Join flanks a tighter corner cylinder, bridged by the exact tight-corner patch.
    TightCorner,
}

/// The edges a Turn has to work with at its vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnShape {
    /// Two blended edges alone, their faces touching tangentially there: both blends shrink
    /// to the vertex, which is the mitre.
    TwoEdges,
    /// Two blended edges and the side edge between their faces.
    ThreeEdges,
    /// Two blended edges among four: the turn ends on the end face between its side edges.
    EndFaceBetween,
    /// One closed blended edge meeting itself at an angle.
    Closed,
}

/// Which ball.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BallKind {
    /// The common ball's sphere between the rounds.
    Sphere,
    /// Three rounds among four edges, the fourth a tangent seam the ball rolls on across: a
    /// torus and the sphere.
    Support,
}

/// How chamfers close at a vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChamferKind {
    /// Each chamfer plane run on to the mitre lines; no corner face.
    Mitre,
    /// The corner cut off by the plane through the chamfers' crossings.
    Facet,
    /// Four or more chamfers whose crossings are in no one plane: a patch of bilinear
    /// quadrilaterals round their centroid.
    Patch,
}

/// The two configurations of the Roll-over: a convex round B1 and a concave round B2 that
/// share a face T at a vertex V, B1 built first and B2 in a second pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RollOverKind {
    /// The ledge: B1 ends square on its end face E, a plane, at a cliff. The second pass
    /// rounds B2's remainder and B1's end arc on E, its overflow at the cliff trimmed at the
    /// creases.
    Ledge,
    /// The cusp: B1 runs tangentially into B2, so their common face T narrows to zero width
    /// at V (the blend corner's Mixed ring). B1 ends on B2's other face E; the second pass
    /// rounds B2's remainder and B1's end on E as one tangent chain, its ball rolling off T
    /// onto B1's surface. Nothing overflows: no cliff.
    Cusp,
}

/// Which fill closes a Setback's hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetbackFillKind {
    /// Edges of one convexity between planes.
    Convex,
    /// Convex and concave edges between planes: the order-2 fill, a saddle.
    Saddle,
    /// Beside a curved face: the G1 fill of constant circular rounds.
    CurvedG1,
    /// The hole is left open for the caller: spring curves, no fill.
    Open,
}

/// Why a corner where every edge is blended is set back. Where several hold, the first in
/// this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetbackWhy {
    /// A setback was asked at the vertex.
    Asked,
    /// The blends' sections are curvature continuous.
    G2,
    /// Rounds of unequal radii, which no one ball touches.
    UnequalRadii,
    /// Four or more rounds that no one ball touches.
    FourOrMore,
    /// Convex and concave edges, which no one ball touches.
    MixedConvexity,
}

/// The exits of `classify_setback` that take no Setback, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetbackDecline {
    /// Fewer than three edges, or an edge at the vertex that is not blended.
    NotAllBlended,
    /// A blend that is no constant round or curvature-continuous section (a chamfer, a
    /// variable radius).
    NotConstantRound,
    /// A blend whose two offsets differ.
    TwoOffsets,
    /// An edge with no curve.
    EdgeWithoutCurve,
    /// Two edges tangent at the vertex.
    TangentEdges,
    /// A face that is neither a plane nor a natural quadric.
    FaceNotPlaneOrQuadric,
    /// A curved edge between planes.
    CurvedEdgeBetweenPlanes,
    /// Beside a curved face, a section that is not circular.
    CurvedFaceNeedsCircular,
    /// Sections of more than one kind, with no setback asked.
    MixedSections,
    /// An open hole asked beside a curved face.
    OpenBesideCurvedFace,
    /// Three rounds of one radius with no setback asked: the Ball's.
    EqualRounds,
    /// An ease asked beside a curved face, whose fill is G1 only.
    EaseBesideCurvedFace,
    /// Convex and concave edges with a G1 fill, or beside a curved face.
    MixedConvexity,
}

/// The blended vertices nobody builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unbuilt {
    /// Two blended edges among five or more.
    TwoBlendsOfFiveOrMore,
    /// Three or more blended edges and others not blended (other than three of four).
    PartlyBlended,
    /// Two blended edges beside an edge whose faces fold back on each other.
    KnifeEdgeBesideTwo,
    /// The blended edges are alone at the vertex and neither continue each other nor
    /// shrink to it: two edges, or one closed edge meeting itself.
    TwoEdgesNotSmooth,
    /// One closed blended edge at a vertex of four or more edges.
    ClosedEdgeAmongFour,
    /// A convex and a concave blend of which one is a sheet's edge, bounding no material.
    BlendedSheetEdge,
    /// A convex and a concave blend among four edges that are not the Mixed corner.
    MixedOfFourEdges,
    /// A convex and a concave blend among three edges, leaving the vertex along one
    /// tangent: their rails cross before the corner.
    MixedRailsCross,
}

impl CornerClass {
    /// The class of a corner the blend corner built, as far as its tag and the numbers of
    /// blended edges (`blended`) and of edges (`edges`) at its vertex name it. `None` for a
    /// tag with no event. A Chamfer comes out as [`ChamferKind::Mitre`] and a Setback as
    /// order 1, [`SetbackFillKind::Convex`], [`SetbackWhy::Asked`]: the tag holds neither,
    /// and a caller that reads the corner sets them.
    #[must_use]
    pub const fn from_tag(corner: BlendCorner, blended: usize, edges: usize) -> Option<Self> {
        Some(match corner.event {
            BlendCornerEvent::None => return None,
            BlendCornerEvent::End => Self::End(corner.end),
            BlendCornerEvent::Join => Self::Join(if blended == 1 {
                JoinKind::Closed
            } else {
                JoinKind::Plain
            }),
            BlendCornerEvent::CliffJoin { rim, cliff } => {
                Self::Join(JoinKind::Cliff { rim, cliff })
            }
            BlendCornerEvent::TightCornerJoin => Self::Join(JoinKind::TightCorner),
            BlendCornerEvent::Turn => Self::Turn {
                mode: corner.turn,
                shape: match (blended, edges) {
                    (1, _) => TurnShape::Closed,
                    (_, 0..=2) => TurnShape::TwoEdges,
                    (_, 3) => TurnShape::ThreeEdges,
                    _ => TurnShape::EndFaceBetween,
                },
            },
            BlendCornerEvent::Ball => Self::Ball(BallKind::Sphere),
            BlendCornerEvent::SupportBall => Self::Ball(BallKind::Support),
            BlendCornerEvent::Setback => Self::Setback {
                order: 1,
                fill: SetbackFillKind::Convex,
                why: SetbackWhy::Asked,
            },
            BlendCornerEvent::Mixed => Self::Mixed,
            BlendCornerEvent::Chamfer => Self::Chamfer(ChamferKind::Mitre),
        })
    }

    /// The blend corner's tag of this class: its event, a Turn's mode, an End's kind. The
    /// classes the blend corner does not build (`RollOver`, `Legacy`, `Unbuilt`) have no
    /// event ([`BlendCornerEvent::None`]).
    #[must_use]
    pub const fn as_blend_corner(self) -> BlendCorner {
        let (event, turn, end) = match self {
            Self::End(end) => (BlendCornerEvent::End, BlendTurn::Mitre, end),
            Self::Join(JoinKind::Plain | JoinKind::Closed) => (
                BlendCornerEvent::Join,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Join(JoinKind::Cliff { rim, cliff }) => (
                BlendCornerEvent::CliffJoin { rim, cliff },
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Join(JoinKind::TightCorner) => (
                BlendCornerEvent::TightCornerJoin,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Turn { mode, .. } => (BlendCornerEvent::Turn, mode, BlendEnd::OnEndFace),
            Self::Ball(BallKind::Sphere) => (
                BlendCornerEvent::Ball,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Ball(BallKind::Support) => (
                BlendCornerEvent::SupportBall,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Chamfer(_) => (
                BlendCornerEvent::Chamfer,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Mixed => (
                BlendCornerEvent::Mixed,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::Setback { .. } => (
                BlendCornerEvent::Setback,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
            Self::RollOver { .. } | Self::Legacy { .. } | Self::Unbuilt(_) => (
                BlendCornerEvent::None,
                BlendTurn::Mitre,
                BlendEnd::OnEndFace,
            ),
        };
        BlendCorner { event, turn, end }
    }

    /// The old corner that builds this class, for `Legacy`.
    #[must_use]
    pub const fn legacy_kind(self) -> Option<FilletCornerKind> {
        match self {
            Self::Legacy { kind, .. } => Some(kind),
            _ => None,
        }
    }

    /// Whether anything is built at the vertex: every class but `Unbuilt`.
    #[must_use]
    pub const fn is_built(self) -> bool {
        !matches!(self, Self::Unbuilt(_))
    }

    /// The class's name without what it carries: the key a count by class uses.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::End(_) => "End",
            Self::Join(_) => "Join",
            Self::Turn { .. } => "Turn",
            Self::Ball(_) => "Ball",
            Self::Chamfer(_) => "Chamfer",
            Self::Mixed => "Mixed",
            Self::RollOver { .. } => "RollOver",
            Self::Setback { .. } => "Setback",
            Self::Legacy { .. } => "Legacy",
            Self::Unbuilt(_) => "Unbuilt",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Each list is checked against a match with no wildcard, so a new variant fails the
    // build here until it is mapped.
    fn events() -> Vec<BlendCornerEvent> {
        let all = vec![
            BlendCornerEvent::None,
            BlendCornerEvent::Turn,
            BlendCornerEvent::Join,
            BlendCornerEvent::CliffJoin {
                rim: [EdgeId::from_index(3), EdgeId::from_index(4)],
                cliff: FaceId::from_index(7),
            },
            BlendCornerEvent::Ball,
            BlendCornerEvent::End,
            BlendCornerEvent::Setback,
            BlendCornerEvent::Mixed,
            BlendCornerEvent::Chamfer,
            BlendCornerEvent::SupportBall,
            BlendCornerEvent::TightCornerJoin,
        ];
        for e in &all {
            match e {
                BlendCornerEvent::None
                | BlendCornerEvent::Turn
                | BlendCornerEvent::Join
                | BlendCornerEvent::CliffJoin { .. }
                | BlendCornerEvent::Ball
                | BlendCornerEvent::End
                | BlendCornerEvent::Setback
                | BlendCornerEvent::Mixed
                | BlendCornerEvent::Chamfer
                | BlendCornerEvent::SupportBall
                | BlendCornerEvent::TightCornerJoin => {}
            }
        }
        all
    }

    fn ends() -> Vec<BlendEnd> {
        let all = vec![
            BlendEnd::OnEndFace,
            BlendEnd::Open,
            BlendEnd::RunsOut,
            BlendEnd::AtSmooth,
            BlendEnd::Capped,
        ];
        for e in &all {
            match e {
                BlendEnd::OnEndFace
                | BlendEnd::Open
                | BlendEnd::RunsOut
                | BlendEnd::AtSmooth
                | BlendEnd::Capped => {}
            }
        }
        all
    }

    fn kinds() -> Vec<FilletCornerKind> {
        let all = vec![
            FilletCornerKind::NByOne,
            FilletCornerKind::Degenerate,
            FilletCornerKind::Open,
            FilletCornerKind::ThreeByTwoMixed,
            FilletCornerKind::NByTwo,
            FilletCornerKind::FourByThree,
            FilletCornerKind::ConvexNByN,
            FilletCornerKind::ConcaveNByN,
        ];
        for kind in &all {
            match kind {
                FilletCornerKind::NByOne
                | FilletCornerKind::Degenerate
                | FilletCornerKind::Open
                | FilletCornerKind::ThreeByTwoMixed
                | FilletCornerKind::NByTwo
                | FilletCornerKind::FourByThree
                | FilletCornerKind::ConvexNByN
                | FilletCornerKind::ConcaveNByN => {}
            }
        }
        all
    }

    fn unbuilt() -> [Unbuilt; 8] {
        [
            Unbuilt::TwoBlendsOfFiveOrMore,
            Unbuilt::PartlyBlended,
            Unbuilt::KnifeEdgeBesideTwo,
            Unbuilt::TwoEdgesNotSmooth,
            Unbuilt::ClosedEdgeAmongFour,
            Unbuilt::BlendedSheetEdge,
            Unbuilt::MixedOfFourEdges,
            Unbuilt::MixedRailsCross,
        ]
    }

    /// Every event of the blend corner, with every End kind and Turn mode and at every
    /// count of edges the factory makes it at, has a class whose tag is the corner's own.
    #[test]
    fn every_blend_corner_event_maps_to_a_class_and_back() {
        for event in events() {
            let tags: Vec<BlendCorner> = match event {
                BlendCornerEvent::End => ends()
                    .into_iter()
                    .map(|end| BlendCorner {
                        event,
                        turn: BlendTurn::Mitre,
                        end,
                    })
                    .collect(),
                BlendCornerEvent::Turn => [BlendTurn::Mitre, BlendTurn::Swept]
                    .into_iter()
                    .map(|turn| BlendCorner {
                        event,
                        turn,
                        end: BlendEnd::OnEndFace,
                    })
                    .collect(),
                _ => vec![BlendCorner {
                    event,
                    ..BlendCorner::default()
                }],
            };
            for tag in tags {
                for (blended, edges) in [
                    (1, 1),
                    (1, 2),
                    (1, 3),
                    (2, 2),
                    (2, 3),
                    (2, 4),
                    (3, 3),
                    (3, 4),
                    (5, 5),
                ] {
                    let class = CornerClass::from_tag(tag, blended, edges);
                    if event == BlendCornerEvent::None {
                        assert_eq!(class, None);
                        continue;
                    }
                    let class = class.unwrap();
                    assert_eq!(class.as_blend_corner(), tag, "{class:?}");
                    assert!(class.is_built());
                    assert_eq!(class.legacy_kind(), None);
                }
            }
        }
    }

    /// What the tag does not say, the counts do: a closed edge's Join and Turn, and the
    /// Turn's edges.
    #[test]
    fn the_counts_name_the_join_and_the_turn() {
        let tag = |event| BlendCorner {
            event,
            ..BlendCorner::default()
        };
        let class = |event, blended, edges| CornerClass::from_tag(tag(event), blended, edges);
        assert_eq!(
            class(BlendCornerEvent::Join, 1, 2),
            Some(CornerClass::Join(JoinKind::Closed))
        );
        assert_eq!(
            class(BlendCornerEvent::Join, 2, 3),
            Some(CornerClass::Join(JoinKind::Plain))
        );
        let turn = |shape| {
            Some(CornerClass::Turn {
                mode: BlendTurn::Mitre,
                shape,
            })
        };
        assert_eq!(class(BlendCornerEvent::Turn, 1, 3), turn(TurnShape::Closed));
        assert_eq!(
            class(BlendCornerEvent::Turn, 2, 2),
            turn(TurnShape::TwoEdges)
        );
        assert_eq!(
            class(BlendCornerEvent::Turn, 2, 3),
            turn(TurnShape::ThreeEdges)
        );
        assert_eq!(
            class(BlendCornerEvent::Turn, 2, 4),
            turn(TurnShape::EndFaceBetween)
        );
    }

    /// Every old corner kind with no blend corner is a `Legacy` class that keeps its kind
    /// and has no event; so has every corner nobody builds.
    #[test]
    fn every_old_corner_kind_maps_to_a_class_and_back() {
        for kind in kinds() {
            for declined in [None, Some(SetbackDecline::EqualRounds)] {
                let class = CornerClass::Legacy { kind, declined };
                assert_eq!(class.legacy_kind(), Some(kind));
                assert_eq!(class.as_blend_corner(), BlendCorner::default());
                assert_eq!(
                    CornerClass::from_tag(class.as_blend_corner(), 3, 3),
                    None,
                    "an old corner has no tag to be made from"
                );
                assert!(class.is_built());
                assert_eq!(class.name(), "Legacy");
            }
        }
        for why in unbuilt() {
            let class = CornerClass::Unbuilt(why);
            assert!(!class.is_built());
            assert_eq!(class.as_blend_corner(), BlendCorner::default());
        }
        let roll_over = CornerClass::RollOver {
            first: 0,
            kind: RollOverKind::Ledge,
        };
        assert_eq!(roll_over.as_blend_corner(), BlendCorner::default());
    }

    /// The names are the census's keys: one per variant, whatever it carries.
    #[test]
    fn a_class_s_name_is_its_variant() {
        let classes = [
            (CornerClass::End(BlendEnd::Capped), "End"),
            (CornerClass::Join(JoinKind::TightCorner), "Join"),
            (
                CornerClass::Turn {
                    mode: BlendTurn::Swept,
                    shape: TurnShape::Closed,
                },
                "Turn",
            ),
            (CornerClass::Ball(BallKind::Support), "Ball"),
            (CornerClass::Chamfer(ChamferKind::Patch), "Chamfer"),
            (CornerClass::Mixed, "Mixed"),
            (
                CornerClass::RollOver {
                    first: 1,
                    kind: RollOverKind::Cusp,
                },
                "RollOver",
            ),
            (
                CornerClass::Setback {
                    order: 2,
                    fill: SetbackFillKind::Saddle,
                    why: SetbackWhy::G2,
                },
                "Setback",
            ),
            (
                CornerClass::Legacy {
                    kind: FilletCornerKind::FourByThree,
                    declined: Some(SetbackDecline::NotAllBlended),
                },
                "Legacy",
            ),
            (CornerClass::Unbuilt(Unbuilt::PartlyBlended), "Unbuilt"),
        ];
        for (class, name) in classes {
            assert_eq!(class.name(), name);
            match class {
                CornerClass::End(_)
                | CornerClass::Join(_)
                | CornerClass::Turn { .. }
                | CornerClass::Ball(_)
                | CornerClass::Chamfer(_)
                | CornerClass::Mixed
                | CornerClass::RollOver { .. }
                | CornerClass::Setback { .. }
                | CornerClass::Legacy { .. }
                | CornerClass::Unbuilt(_) => {}
            }
        }
    }

    /// What the tag does not hold comes out as the stated placeholders.
    #[test]
    fn a_tag_s_chamfer_and_setback_are_the_placeholders() {
        let tag = |event| BlendCorner {
            event,
            ..BlendCorner::default()
        };
        assert_eq!(
            CornerClass::from_tag(tag(BlendCornerEvent::Chamfer), 3, 3),
            Some(CornerClass::Chamfer(ChamferKind::Mitre))
        );
        assert_eq!(
            CornerClass::from_tag(tag(BlendCornerEvent::Setback), 3, 3),
            Some(CornerClass::Setback {
                order: 1,
                fill: SetbackFillKind::Convex,
                why: SetbackWhy::Asked,
            })
        );
    }

    /// The declining exits are thirteen, and each list above names every variant.
    #[test]
    fn the_lists_name_every_variant() {
        let declines = [
            SetbackDecline::NotAllBlended,
            SetbackDecline::NotConstantRound,
            SetbackDecline::TwoOffsets,
            SetbackDecline::EdgeWithoutCurve,
            SetbackDecline::TangentEdges,
            SetbackDecline::FaceNotPlaneOrQuadric,
            SetbackDecline::CurvedEdgeBetweenPlanes,
            SetbackDecline::CurvedFaceNeedsCircular,
            SetbackDecline::MixedSections,
            SetbackDecline::OpenBesideCurvedFace,
            SetbackDecline::EqualRounds,
            SetbackDecline::EaseBesideCurvedFace,
            SetbackDecline::MixedConvexity,
        ];
        assert_eq!(declines.len(), 13);
        for d in declines {
            match d {
                SetbackDecline::NotAllBlended
                | SetbackDecline::NotConstantRound
                | SetbackDecline::TwoOffsets
                | SetbackDecline::EdgeWithoutCurve
                | SetbackDecline::TangentEdges
                | SetbackDecline::FaceNotPlaneOrQuadric
                | SetbackDecline::CurvedEdgeBetweenPlanes
                | SetbackDecline::CurvedFaceNeedsCircular
                | SetbackDecline::MixedSections
                | SetbackDecline::OpenBesideCurvedFace
                | SetbackDecline::EqualRounds
                | SetbackDecline::EaseBesideCurvedFace
                | SetbackDecline::MixedConvexity => {}
            }
        }
        for u in unbuilt() {
            match u {
                Unbuilt::TwoBlendsOfFiveOrMore
                | Unbuilt::PartlyBlended
                | Unbuilt::KnifeEdgeBesideTwo
                | Unbuilt::TwoEdgesNotSmooth
                | Unbuilt::ClosedEdgeAmongFour
                | Unbuilt::BlendedSheetEdge
                | Unbuilt::MixedOfFourEdges
                | Unbuilt::MixedRailsCross => {}
            }
        }
        for shape in [
            TurnShape::TwoEdges,
            TurnShape::ThreeEdges,
            TurnShape::EndFaceBetween,
            TurnShape::Closed,
        ] {
            match shape {
                TurnShape::TwoEdges
                | TurnShape::ThreeEdges
                | TurnShape::EndFaceBetween
                | TurnShape::Closed => {}
            }
        }
        for join in [
            JoinKind::Plain,
            JoinKind::Closed,
            JoinKind::Cliff {
                rim: [EdgeId::from_index(1), EdgeId::from_index(2)],
                cliff: FaceId::from_index(3),
            },
            JoinKind::TightCorner,
        ] {
            match join {
                JoinKind::Plain
                | JoinKind::Closed
                | JoinKind::Cliff { .. }
                | JoinKind::TightCorner => {}
            }
        }
    }
}
