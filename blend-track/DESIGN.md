# Blend track: design and piece list

Status: approved by the project owner and the solidcore maintainer. Build target: one weekend, many
agents in parallel, on the integration branch `blend-track` of the public integration fork of
`tangency-labs/solidcraft`; then landed upstream as a stack of small pull requests (section 6).

Baseline: upstream `main` at `5ee042f6b52d` (2026-12-03). Every path below is relative to the
repository root. The kernel is in-tree at `solidcore/`.

This file is the contract. If your piece needs something this file does not give, ask the
integration owner on the piece's tracking issue; do not widen your piece.

Binding rules (read them before your first change): the root `AGENTS.md`, `solidcore/AGENTS.md`
(all of it; §1, §4, §4b most of all), `solidcore/docs/generic-blend.md`,
`solidcore/docs/layers.md`, `solidcore/docs/failure-codes-and-reproduction.md`. Where this file and
those disagree, those win and you tell the integration owner.

Contents
1. Goal and non-goals
2. The interface (step 0's contract)
3. Test assets
4. The piece list
5. Hands-off list and safe-to-work list
6. Merge order and the daily main-sync

---------------------------------------------------------------------------------------------------

## 1. Goal and non-goals

### 1.1 The problem, in short

Today a blend is built per picked edge on two extended surfaces. The code knows one support per side
per edge (`FilletSolver::surfaces[2]` plus `rolled_faces: [Option<FaceId>; 2]`) and one corner per
input vertex. Everything else the ball really rests on (the next smooth face, a sliver, an earlier
round, a sharp edge, an end across two faces, a second band on the same face, a seam) is reconciled
afterwards by its own repair, judge, pre-edit, turn or boolean workaround, in whichever layer could
reach it. Each of those works alone. They do not compose: two of anything, one thing partway, or one
thing beside a corner fails, refuses naming a size taken from the representation, or builds a
different body.

Measured on synthetic parts (planes and cylinders only): splitting a support face on its own surface,
which leaves the solid unchanged, changes the outcome in 26 of 32 composed cases (two or three
strips inside the band, a slanted split the rail crosses partway, one strip beside a three-edge
corner). Six of those are closed, valid bodies of the wrong shape.

### 1.2 Goal

Make **the rail a first-class value**: an ordered record, per smooth chain, of what each side of the
ball rests on, over which stretch, and the typed event where that changes. The trace produces it.
Every later stage reads it and nothing else.

Concretely, when the rebuild has landed:

1. One `BlendPlan` per blend call holds one `BlendTrack` per smooth chain of picked edges. A track is
   a list of `Piece`s (a stretch with a fixed pair of `Support`s) joined by `Event`s.
2. A support is a sequence with no length limit. A rail can change support any number of times,
   partway along, across any typed `Border`.
3. Ends, corner dispatch, sizes in refusals, band meetings, closure and build order are read from
   the plan. No consumer asks which mechanism made a piece.
4. Split invariance holds: a body and the same body with any number of splits of faces on their own
   surfaces, edge splits or seam moves give the same blend, the same refusal and the same size.
5. A refusal names a size that builds, and the next size up does not build.
6. Nothing above the kernel session matches a blend error to try another construction. The
   workarounds in ops and in the application are deleted in the step that covers their cases.
7. The ported numerical parts are kept: `fillet_standard_solver`, `fillet_section`, the exact
   classes, the certificates, `procedural_blend`, the `blend_corner/*` patch builders, merge and
   stitch. What changes is the data model: the per-edge solver stops being the unit the executive
   iterates and becomes the engine that fills one `Piece`.

Expected reach: about half of the open fillet and chamfer issues, and most of the repeat fixing.
That estimate comes from issue text and is not a promise; the acceptance corpus (section 3.2)
measures it.

### 1.3 Non-goals

Do not build any of these in this track. A piece that drifts into one is rejected.

| non-goal | why | where it goes |
|---|---|---|
| Section and surface generation on freeform faces, variable radius, G2 | both feet are well inside their faces when these fail; no support model changes them | its own study, later |
| The chamfer's distance definition (one reference wedge; setbacks held) | separate, small, already held by other contributors' pull requests | the chamfer distance work (outside this track) |
| Shell, offset, thicken | about half of the shell-after-fillet reports are the offset's own defects | the offset work (outside this track) |
| UI: dialogs, messages, translations, previews | no user-visible wording or control changes here | the application |
| New corner patch constructions (setback beside curved faces, G2 fill, mixed convexity fills) | the plan feeds corners cleaner input; it does not build patches | `generic-blend.md` §6 open work |
| Global clearance of the ball against the whole body inside the trace | no spatial index exists; the remote judges (`CutsThePart`, `BreaksThrough`) stay as they are | later |
| A two-parameter (station, size) certified solve for sizes | research item; first-event sizes by a 1-D solve are enough | later |
| A plan checked before any trace exists | contact curves need a trace; the plan is the trace's output | never |
| `Support::Vertex` | no evidence for it | never |
| Speed work as such | allowed only as a count that falls because a mechanism is deleted | - |

### 1.4 The go / no-go gate

Step 1 (pieces BT-37, BT-39, BT-42) is also the test of the whole idea. If the "two or three strips"
and "corner plus strip" rows of the split suite cannot be made to pass on planes and cylinders
**without a new special case per row**, stop, and report to the integration owner. That result
means this is not one object, and the remaining pieces do not start.

### 1.5 Corners (§3.2)

`generic-blend.md` §3.2 says one class, `SmBlendCorner`, classifies every blended vertex once and
builds one corner event, and that a configuration the table does not name is a Setback. A design
review of the corner code (upstream `main` `63cb5ee5c2b`, read only, nothing run) found:

- **None of the three clauses holds on main.** There is no corner type: a blend corner is a
  three-field tag (`event`, `turn`, `end`) on the old corner object. A vertex is classified in four
  or more places: the edge-count ladder in `FilletCorner::create`, a cascade of six overrides in
  `session.rs`, a post-pass over all corners, a second Setback classification after the corners
  exist, a classifier in the topology step, and ops running the session again. A configuration the
  table does not name falls to the old N x N corner with an uncertified patch, an old 3x2 or 4x3
  corner, or "Corner Case Not Implemented".
- **The Setback cannot be the catch-all, by definition.** It exists only where every edge at the
  vertex is blended; every "no kind" exit of the factory is a vertex where that is not so. The
  class needs a named "not built" arm.
- **The Setback's fill is built and certified; its inputs are not split-invariant.** Its room is the
  chord of one B-rep edge, its edge count is raw, two tangent edges at the vertex switch it off,
  and beside curved faces its footprint is checked against every edge of the face. Routing more
  corners to it would move the track's root cause (the rail is not a value) into the catch-all.

Verdict: the missing corner class is part of the root cause, not a bigger or co-equal one.

| part | what | relation to the root cause |
|---|---|---|
| A | what the classifier counts and what the builders read (about 17-19 issues) | the rail-as-value defect at a vertex; already BT-45 to BT-47 and BT-46 |
| B1 | one corner type and one total classifier | separate; changes no result; makes the corner code checkable and countable |
| B2 | fills nobody builds (at least 7-9 issues; a floor, refusals only) | separate, real, smaller; geometry work outside the track (1.3) |

A complete table would fix 0 of the 12 "solve failed, corner step" runs of `EXPERIMENT.md`: in each
the vertex gets a kind the table already names and the input is wrong (a split vertex counted as an
event, a side edge in several collinear pieces). That is read from the dispatch, not printed; BT-62
prints it.

What changes in the rebuild. The critical path and the gate (1.4) do not. `CornerClass` (BT-61) is
one sum type with exactly one value for every blended vertex, including `Legacy` (built by an old
corner, uncertified; a list that only shrinks) and `Unbuilt` (not built, with its name; replaces
"Corner Case Not Implemented"). Order: BT-61, then the census (BT-16, amended) and the corner suite
rows (BT-62), now. After the gate: BT-63 (a setback is asked before classification), then BT-46
(the one corner classifier), then BT-64 (the Setback reads the plan). BT-65 shrinks `Legacy` one
exit per pull request, after the census, each with the maintainer's go. Amended pieces: BT-07,
BT-16, BT-25, BT-26, BT-46, BT-48, BT-50, BT-52, BT-53, BT-54, BT-58, BT-59, step 3's bar (3.3),
the hands-off list (5.1).

New fills stay out of the track. Their backlog is the declining exits of `classify_setback`, to be
ordered by the census:

| exit of `classify_setback` | what it needs | upstream issue |
|---|---|---|
| mixed convexity with a G1 fill, or beside a curved face | a saddle certificate for order 1; a kept-region test on curved faces | core#2361, core#2360 |
| a curved face with a G2 section or an ease | a G2 fill beside curved faces | core#2346, core#2347 |
| a face that is no plane or natural quadric | a face model for the fill | none found |
| a curved edge between planes | the planar fill asks straight edges | none found |
| variable-radius or two-offset blends | end jets from a law | none found (core#2356 is near) |
| open hole beside a curved face | open fill on curved faces | core#2343 |
| nothing up to twice the setback certifies | a typed refusal with its size | #16398 |
| growth assumed monotone in the scale | a proof | core#2344 |
| not all-blended vertices (the `Unbuilt` list) | a decision first: composition of Ends and Turns, or a refusal | core#3295 is the user-facing case |

Not done in this track: making the Setback the catch-all by decree (it turns designs that build
today into refusals); "Setback as a class" before the classifier counts real edges; the Roll-over as
a corner patch (its geometry exists; it lacks support composition, which the track supplies);
deleting `fillet_corner/**` (those are the builders the class dispatches to).

What would change this: BT-62's probe printing, on the six recipes, a corner kind the table does not
name (part B then explains some of the 12 failures); BT-16's census showing that many corpus and
golden corners are `Legacy` and fail `check_brep` level 2 (BT-65 then moves up); the Setback rows of
BT-62 passing on main (BT-64 is then not needed).

---------------------------------------------------------------------------------------------------

## 2. The interface (step 0's contract)

Piece BT-01 lands everything in this section as compiling code with stub bodies. After BT-01 no
piece changes a signature in this section without the integration owner's sign-off recorded on the
BT-01 tracking issue.

### 2.1 Module paths

| item | path |
|---|---|
| `Border`, `Crossing`, the border walker | `solidcore/crates/solidcore-kernel/src/query/border.rs` (new; `pub mod border;` in `query.rs`) |
| `PlanDefect` | `solidcore/crates/solidcore-kernel/src/error/blend/plan.rs` (new; `pub use plan::PlanDefect;` in `error/blend.rs`) |
| plan module root | `solidcore/crates/solidcore-blend/src/blend/plan.rs` (new; `pub mod plan;` in `blend.rs`) |
| `Side`, `Support` | `.../blend/plan/support.rs` |
| `Event`, `EventKind`, `SwitchChoice`, `MeetContact`, `Resolution`, `EventSource`, `Place` | `.../blend/plan/event.rs` |
| `Piece`, `Rail`, `Enclosure`, `SpineRange` | `.../blend/plan/piece.rs` |
| `BlendTrack`, `Chain`, `ChainEdge`, `TrackId`, `PieceId`, `EventId`, `TrackBuilder` | `.../blend/plan/track.rs` |
| `BlendPlan`, `PlanInput`, `SizeLaw`, `SectionKind`, `Policy`, `PlanStage`, `PlanOutcome` | `.../blend/plan/blend_plan.rs` |
| invariants: `BlendPlan::check` | `.../blend/plan/check.rs` |
| canonical form: `BlendPlan::canonical`, `CanonicalPlan` | `.../blend/plan/canonical.rs` |
| consumer API | `.../blend/plan/read.rs` |
| producer registry and context | `.../blend/plan/produce.rs` |
| one producer per old mechanism | `.../blend/plan/produce/<name>.rs` (list in 2.6) |
| the track driver | `.../blend/plan/build.rs` |
| first-event sizes | `.../blend/plan/size.rs` |
| event to refusal | `.../blend/plan/refusal.rs` |
| per-face arrangement | `.../blend/plan/arrangement.rs` |
| closure gate | `.../blend/plan/closure.rs` |
| stages | `.../blend/plan/stage.rs` |
| the session hook | `solidcore/crates/solidcore-blend/src/blend/fillet_executive/session/plan.rs` (new; `mod plan;` in `session.rs`) |
| ops accessor | `solidcore/crates/solidcore-ops/src/session.rs` (`take_blend_plans`) |

Everything is reachable by applications' tests as `solidcore::blend::plan::…` and
`solidcore::query::border::…` through the `solidcore` facade crate, which re-exports both crates.

New public items may need rows in the application's kernel-boundary lists (`xtask/solidcore-public.txt`,
`xtask/solidcore-paths.txt`, `xtask/solidcore-seam.txt`); `cargo xtask layers` says which. BT-01 and
BT-03 add them.

Each new source file carries the file header `solidcore/docs/agent-style.md` asks for. `mod` lines
stay sorted (`cargo xtask lists`). Library rules apply: no `unsafe`, no `unwrap`/`expect`/`panic!`,
no unchecked indexing, no `HashMap` iteration order in results (use `Vec` and `BTreeMap`),
deterministic, builds for `wasm32-unknown-unknown`.

### 2.2 `Border` and the walker (kernel crate)

```rust
// solidcore/crates/solidcore-kernel/src/query/border.rs
use crate::curve::curve::Curve;
use crate::error::Result;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::topology::{Brep, EdgeId, FaceId};

/// What a face's boundary is to a rolling ball's foot that reaches it, at one place on the
/// edge. Typed from the body, at the place, never from a whole-edge sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Border {
    /// The edge is a seam of the face's own closed surface: the face is on both sides. Not a
    /// boundary of the support. Crossing it is never an event.
    Seam { edge: EdgeId },
    /// The face beyond continues this one G1 at this place (within the body's tangency
    /// tolerance). `same_surface` is true when `query::faces_continue` proves both faces lie on
    /// one surface with the same outward side: then the border has no geometric content at all
    /// (a split), and the canonical plan drops it (2.8).
    Smooth { edge: EdgeId, beyond: FaceId, same_surface: bool },
    /// A sharp edge the material falls away from at this place (a rim, a cliff).
    Convex { edge: EdgeId, beyond: FaceId },
    /// A sharp edge a wall rises from at this place.
    Concave { edge: EdgeId, beyond: FaceId },
    /// A lamina edge: nothing beyond (an open sheet's boundary).
    Open { edge: EdgeId },
}

impl Border {
    /// The edge of the border.
    #[must_use]
    pub const fn edge(self) -> EdgeId { /* each variant's `edge` */ }
    /// The face beyond, where there is one. `Seam` and `Open` give `None`.
    #[must_use]
    pub const fn beyond(self) -> Option<FaceId> { /* ... */ }
    /// True for `Seam` and for `Smooth { same_surface: true, .. }`: a representation border.
    #[must_use]
    pub const fn is_representation_only(self) -> bool { /* ... */ }
}

/// Where a curve on a face first reaches that face's trimmed boundary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// The border reached, typed at the crossing.
    pub border: Border,
    /// The crossing point.
    pub at: Point3,
    /// The curve's parameter there.
    pub curve_t: f64,
    /// The edge's parameter there.
    pub edge_t: f64,
    /// A bound on the distance between the true crossing and `at` (`0.0` in closed form).
    pub bound: f64,
}

/// The border `edge` is to `face` at the edge's parameter `edge_t`.
///
/// `b` is `&mut` only because the tangency and seam queries it calls
/// (`topology::edge::is_tangent_edge`, `topology::edge::is_seam`) make UV trim curves on demand.
/// It changes no topology and no geometry.
///
/// # Errors
/// `edge` does not bound `face`; a query fails.
pub fn border_at(k: &Kernel, b: &mut Brep, face: FaceId, edge: EdgeId, edge_t: f64) -> Result<Border>;

/// The first place `rail`, a 3D curve lying on `face`'s surface, leaves the trimmed face as its
/// parameter grows from `range[0]` to `range[1]`: solved on the face as it is, with no surface
/// extension. `Ok(None)`: it stays inside over the whole range. A `Seam` is passed through and
/// never returned.
///
/// # Errors
/// `rail` does not start inside `face` (within the body's tolerance); a root is not isolated.
pub fn first_crossing(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
    rail: &Curve,
    range: [f64; 2],
) -> Result<Option<Crossing>>;

/// Every border of `face` (all loops), each edge once, in loop order. Seams included.
pub fn borders_of(b: &Brep, face: FaceId) -> Result<Vec<EdgeId>>;
```

Rules for the walker:
- It works in 3D on the body. It never reads a parameter-space position to decide which side of a
  seam something is on.
- Closed form where face and rail are a plane or cylinder with a line or circle; a bracketed root
  with a stored `bound` otherwise. It says which through `bound`.
- It classifies at the place. A spline edge whose convexity changes along it gives different
  `Border`s at different `edge_t`.
- It is read-only: no call in `query/border.rs` or in `blend/plan/**` may edit the body's topology.

### 2.3 `Support`, `Event`, `Piece`

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/support.rs
use crate::blend::edge_support::FanParameter;
use crate::query::border::Border;
use crate::topology::{EdgeId, FaceId};
use super::piece::SpineRange;
use super::track::TrackId;

/// One of the ball's two feet. `A` is the side of the chain's first edge's first edge use
/// (`FilletSolver::edgeuses[0]`); it is kept along the whole track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side { A = 0, B = 1 }

/// What one foot of the ball rests on over one piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Support {
    /// The foot is inside the trimmed face `face`. A face made by an earlier feature's blend is
    /// a `Face` like any other.
    Face { face: FaceId },
    /// The foot is on `face`'s surface continued past the border `past`, outside the trimmed
    /// face: the overflow policy of `generic-blend.md` §3.4 (the blend is kept and trimmed at its
    /// crease). A named choice, never a default domain.
    Continued { face: FaceId, past: Border },
    /// The ball rolls on the sharp edge `edge`: the foot is on the pipe of the ball's radius
    /// about the edge, over the fan between the edge's faces (`blend::edge_support`).
    EdgePipe { edge: EdgeId, fan: FanParameter },
    /// The foot is on the surface of another blend of this same call, over `span` of that
    /// track. This is what makes a build order (2.9) a fact read from the plan.
    Blend { track: TrackId, span: SpineRange },
}
```

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/event.rs
use crate::blend::blend_corner::{BlendCorner, BlendEnd};
use crate::error::blend::{FitSize, NoRoomReason};
use crate::math::Point3;
use crate::query::border::Border;
use crate::topology::{EdgeId, FaceId, VertexId};
use super::piece::SpineRange;
use super::support::Side;
use super::track::{EventId, TrackId};

/// A place on a track: its parameter and the spine point there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The track parameter (2.4).
    pub t: f64,
    /// The spine (ball centre) point there. For a `VertexRegion` or an `End` at a vertex with no
    /// spine point yet, the vertex's point.
    pub point: Point3,
}

/// What a foot does at a border it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchChoice {
    /// It rolls on onto the face beyond (`Border::Smooth`, and `Border::Seam` never reaches
    /// here). The next piece's support is `Support::Face { beyond }`.
    Next,
    /// It rolls on the edge itself. The next piece's support is `Support::EdgePipe`.
    Pipe,
    /// It stays on the face continued past the border; the blend is trimmed at its crease with
    /// the face beyond. The next piece's support is `Support::Continued`.
    Continue,
    /// Nothing continues it: the event is a refusal, or the track's `End` lies here.
    Stop,
}

/// How two tracks' bands meet on a face both roll on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetContact {
    /// The rails touch at a point (their intersection proves a point).
    Touch,
    /// The rails cross transversally.
    Cross,
    /// One rail runs inside the other's band over a range.
    Overlap,
}

/// Where an event comes from. Geometric events are found along the trace; topological ones are
/// seeded at the picked chain's vertices before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSource { Trace, Topology }

/// What follows the event. Every event has one: there is no "trace stopped".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// A piece, a corner construction or an end construction continues from it.
    Continues,
    /// The blend is refused here, for this reason. The size comes from `Event::first_size`.
    Refuses(NoRoomReason),
}

#[derive(Debug, Clone, PartialEq)]
pub enum EventKind {
    /// Side `side`'s foot reaches `border`; `choice` says what it does there.
    Switch { side: Side, border: Border, choice: SwitchChoice },
    /// This track's band meets track `other`'s on the face `on`, over `range` of this track and
    /// `other_range` of the other (a point contact has zero-length ranges).
    Meet { other: TrackId, on: FaceId, range: SpineRange, other_range: SpineRange, contact: MeetContact },
    /// The track ends: how (`BlendEnd`), at which vertex if at one, and on which faces its end
    /// curve lies, in order from side A to side B. More than one face means an end across a
    /// border; the borders between them are `Switch` events of the end's own short walk and are
    /// listed in `across`.
    End { end: BlendEnd, vertex: Option<VertexId>, on: Vec<FaceId>, across: Vec<Border> },
    /// The ball's section folds on `side` (the regularity check of `generic-blend.md` §3.3
    /// fails there).
    Fold { side: Side },
    /// Side `side`'s offset collapses (the ball is as wide as the face curves).
    Collapse { side: Side },
    /// The track closes on itself at its start. A closed track has exactly one, at `t = 0`.
    Closes,
    /// A vertex of the picked chain where the blend's faces are joined by a declared
    /// construction, chosen once: `corner.event` is Join, Turn, Ball, Setback, End, Mixed,
    /// Chamfer, ... (`BlendCornerEvent`), `corner.turn` the Turn's mode. `tracks` lists every
    /// track that arrives, with the end it arrives by (`0` start, `1` end). Mixed-convexity and
    /// unequal-radius corners are constructions seeded here; they are not envelope events.
    VertexRegion { vertex: VertexId, corner: BlendCorner, tracks: Vec<(TrackId, u8)> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: EventId,
    pub at: Place,
    pub kind: EventKind,
    pub source: EventSource,
    /// The scalar whose root in `t` is the event, evaluated a tolerance before it (signed
    /// distance of the foot to the border for a `Switch`, the regularity value for a `Fold`, the
    /// rails' distance for a `Meet`). `0.0` for topological events.
    pub margin: f64,
    /// The size at which this event first occurs as the blend's size grows from zero with
    /// everything else fixed, where a 1-D solve exists for this event on these supports
    /// (`plan::size`). A blend strictly smaller does not have this event. `None`: no solve
    /// exists yet for this kind on these supports; a refusal from such an event names no size
    /// and is listed in `check.rs`'s `UNSIZED` table, which only shrinks.
    pub first_size: Option<FitSize<EdgeId>>,
    pub resolution: Resolution,
}
```

BT-61 amends `VertexRegion`: it carries a `CornerClass` (1.5) instead of a bare `BlendCorner`,
with `tracks: Vec<RegionArm>` (`RegionArm { track, end, handover: f64 }`: where each arriving
track hands over to the region), its `footprint`, and the counts `faces` and `free_edges` that
the arrangement reads. `CornerClass::as_blend_corner()` keeps the `BlendCorner` view working.

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/piece.rs
use crate::blend::fillet_geom::p1::FilletSolverId;
use crate::blend::ids::FilletGeomId;
use crate::curve::curve::Curve;
use crate::query::border::Border;
use crate::topology::EdgeId;
use super::support::Support;
use super::track::{EventId, PieceId};

/// A closed stretch `[t0, t1]` of a track's parameter, `t0 <= t1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpineRange { pub t0: f64, pub t1: f64 }

/// How a piece's rails are known to lie on its supports (invariant 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Enclosure {
    /// Closed form: both rails are exact curves on exact supports.
    Exact,
    /// Certified: a stored bound on each rail's distance from its support over the whole range.
    Certified { bound: [f64; 2] },
    /// Bracketed: the rail is within `bound` at the roots that bracket the piece and at the
    /// stations between them; not a certificate between stations.
    Bracketed { bound: [f64; 2] },
}

/// One rail of one piece: the foot's curve, in 3D, on the piece's support of that side.
#[derive(Debug, Clone)]
pub struct Rail {
    /// The 3D contact curve.
    pub curve: Curve,
    /// The curve's parameter range this piece uses.
    pub range: [f64; 2],
    /// The edge of the session's pseudo B-rep (`FilletBrep`) that carries it, while the old
    /// pipeline still builds from the pseudo B-rep. Removed by BT-58.
    pub pseudo_edge: Option<EdgeId>,
}

/// A stretch of a track over which both feet rest on fixed supports.
#[derive(Debug, Clone)]
pub struct Piece {
    pub id: PieceId,
    pub spine: SpineRange,
    /// What each foot rests on, indexed by `Side as usize`.
    pub support: [Support; 2],
    /// The borders the band crosses between the picked chain and each foot, nearest the chain
    /// first, with no length limit. Empty when the foot is on the face beside the chain. This
    /// is "the support beyond a face is a sequence": two strips inside the band are two
    /// `Smooth` borders here.
    pub across: [Vec<Border>; 2],
    pub rails: [Rail; 2],
    pub enclosure: Enclosure,
    /// The events the piece starts and ends on (invariant 2).
    pub ends: [EventId; 2],
    /// The solver and geometry that filled the piece. Engine bookkeeping for the builder
    /// (`plan::build`) only. A consumer must not branch on them (invariant 5; the grep gate of
    /// BT-07 enforces it).
    pub solver: Option<FilletSolverId>,
    pub geom: Option<FilletGeomId>,
}
```

### 2.4 `BlendTrack` and the track parameter

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/track.rs
use crate::topology::EdgeId;
use super::blend_plan::{SectionKind, SizeLaw};
use super::event::Event;
use super::piece::Piece;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TrackId(pub u32);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PieceId(pub u32);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventId(pub u32);

/// One picked edge in a chain, with the stretch of the track parameter it covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChainEdge {
    pub edge: EdgeId,
    /// The chain runs against the edge's own direction.
    pub reversed: bool,
    pub t0: f64,
    pub t1: f64,
}

/// A maximal run of picked edges that continue each other G1. One track per chain, never one
/// per edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub edges: Vec<ChainEdge>,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct BlendTrack {
    pub id: TrackId,
    pub chain: Chain,
    pub size: SizeLaw,
    pub section: SectionKind,
    /// Ordered by `spine.t0`, contiguous: each piece starts where the one before ends.
    pub pieces: Vec<Piece>,
    /// Ordered by `at.t`, then by `id`.
    pub events: Vec<Event>,
}
```

**The track parameter `t`.** `t` is arc length, in millimetres, along the picked chain from the
chain's start (for a closed chain: from the vertex of lowest `VertexId` on it, in the direction of
the first picked edge). It identifies a place; it is not a station grid. It does not change when a
picked edge is split, when a seam is moved, or when a support face is split, so two plans of
congruent input compare directly. A spine point's `t` is the chain parameter of the section that
holds it. Consumers that need geometry use `Place::point` and the rails, never `t` alone.

**Which chains.** The picked edges are the caller's (a pick's tangent chain is still chosen by the
caller). A chain is a maximal run of picked edges joined at vertices where they continue each other
G1 by the test the corner classification already uses (`test_g1_continuity`, the session's
tangency tolerance). A vertex inside a chain where every other edge is a representation border
(`Border::is_representation_only`) carries no event: the track runs through it. This replaces
`without_splits_at_picks`. A vertex inside a chain where a real side edge arrives carries a
`VertexRegion` with a Join.

`TrackBuilder` is how producers and the driver write a track. They never push to `pieces` or
`events` directly.

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/track.rs
#[derive(Debug)]
pub struct TrackBuilder { /* private */ }

impl TrackBuilder {
    pub fn new(id: TrackId, chain: Chain, size: SizeLaw, section: SectionKind) -> Self;
    /// Adds a piece over `spine`. Pieces may be added in any order and must not overlap.
    pub fn piece(&mut self, piece: PieceDraft) -> Result<PieceId>;
    /// Adds an event. An event at the same `t` (within `tol`) with an equal `kind` is the same
    /// event: its id is returned and nothing is added.
    pub fn event(&mut self, at: Place, kind: EventKind, source: EventSource, margin: f64,
                 resolution: Resolution, tol: f64) -> EventId;
    /// Records that `side`'s foot switches support at `at`: splits the piece that holds `at.t`
    /// there, adds the `Switch` event, and gives the later part the support `to`, the border
    /// appended to its `across`, and the rails `rails` (BT-03). The earlier part keeps its
    /// rails' curves, each cut at the stretch proportional to its stretch of the track.
    pub fn switch(&mut self, side: Side, at: Place, border: Border, choice: SwitchChoice,
                  to: Support, rails: [Rail; 2], margin: f64, tol: f64) -> Result<EventId>;
    /// Sets `first_size` of an event (`plan::size`).
    pub fn size(&mut self, event: EventId, fit: FitSize<EdgeId>) -> Result<()>;
    /// Orders pieces and events, links each piece's `ends`, and checks invariant 2. A piece end
    /// with no event there is `PlanDefect::PieceWithoutEvent`.
    pub fn finish(self) -> core::result::Result<BlendTrack, PlanDefect>;
}

/// A piece before `finish` links its ends: every field of `Piece` but `id` and `ends`.
#[derive(Debug, Clone)]
pub struct PieceDraft {
    pub spine: SpineRange,
    pub support: [Support; 2],
    pub across: [Vec<Border>; 2],
    pub rails: [Rail; 2],
    pub enclosure: Enclosure,
    pub solver: Option<FilletSolverId>,
    pub geom: Option<FilletGeomId>,
}
```

### 2.5 `BlendPlan`

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/blend_plan.rs
use crate::blend::blend_corner::{BlendChamferCorner, TurnChoice};
use crate::error::blend::PlanDefect;
use crate::topology::EdgeId;
use super::arrangement::Arrangement;
use super::event::SwitchChoice;
use super::stage::Stage;
use super::track::{BlendTrack, EventId, TrackId};

/// The section a track is built with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// The rolling ball's circle (G1).
    Circle,
    /// The curvature-continuous section (G2). Recorded; its generation is a non-goal.
    Curvature,
    /// A circle sized by its chord.
    Chord,
    /// The chamfer's chord between the feet.
    Chamfer,
}

/// The size a track is built at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeLaw {
    /// One radius (or one chord width, with `SectionKind::Chord`).
    Constant(f64),
    /// A chamfer's two offsets, side A then side B.
    Offsets([f64; 2]),
    /// A radius law: the index of the session's law. Recorded; variable radius is a non-goal,
    /// so a track with a law is observed and never built from the plan in this rebuild.
    Law { index: usize },
}

/// The border policy: what a foot does at each kind of border. The defaults are today's
/// behaviour, written down. Changing a default is out of scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// At `Border::Smooth`. Default `Next`.
    pub smooth: SwitchChoice,
    /// A convex blend's foot at `Border::Convex` (a rim). Default `Continue`: the blend is kept
    /// on the continued face and trimmed at its crease, so the sharp edge moves
    /// (`generic-blend.md` §3.4).
    pub convex_blend_at_rim: SwitchChoice,
    /// A concave blend's foot at `Border::Convex`. Default `Pipe`: edge contact, the edge stays
    /// sharp. Where the pipe has no construction yet (a straight wall with open ends), the
    /// event's resolution is `Refuses`.
    pub concave_blend_at_rim: SwitchChoice,
    /// At `Border::Concave` (a wall). Default `Continue`: trimmed at the crease with the wall
    /// where §3.4's conditions hold; otherwise the resolution is `Refuses`.
    pub wall: SwitchChoice,
    /// At `Border::Open`. Always `Stop`.
    pub open: SwitchChoice,
    /// How a Turn is made, as today (`FilletSession::set_turns`).
    pub turn: TurnChoice,
    /// How chamfers close an all-chamfered corner, as today.
    pub chamfer_corner: BlendChamferCorner,
}

/// What the call asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanInput {
    /// The picked edges, in the caller's order.
    pub picks: Vec<EdgeId>,
    pub policy: Policy,
}

/// When the session records the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStage {
    /// After `calculate_solver_geometry`: spines and rails exist.
    Traced,
    /// After `classify_solver_rails`: recovery and classification are done.
    Classified,
    /// `create_fillet_brep` returned an error: the plan as far as it got.
    Failed,
}

/// What the plan says will happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOutcome {
    /// Every event continues.
    Builds,
    /// The first refusing event, in track order then `t` order.
    Refused { track: TrackId, event: EventId },
}

/// One per blend call (one per kernel session until BT-54 retires ops' turns).
#[derive(Debug, Clone)]
pub struct BlendPlan {
    pub input: PlanInput,
    /// One per smooth chain, in the order of each chain's first pick.
    pub tracks: Vec<BlendTrack>,
    /// How all rails cut each input face. `None` until BT-52.
    pub arrangement: Option<Arrangement>,
    /// The build order. Empty means one stage holding every track. Filled by BT-54.
    pub stages: Vec<Stage>,
    pub stage: PlanStage,
    /// Defects met while recording. While the plan is an observation (until BT-37) a defect
    /// never changes the blend's result. From BT-37 on this is always empty on `Ok`.
    pub defects: Vec<PlanDefect>,
}
```

`Arrangement` and `Stage` are declared by BT-01 as empty structs with the shape below and filled by
their pieces.

```rust
// plan/arrangement.rs  (BT-52 fills it)
/// How the rails of every track cut one input face.
#[derive(Debug, Clone)]
pub struct FaceCut {
    pub face: FaceId,
    /// Every rail stretch on the face: track, piece, side.
    pub rails: Vec<(TrackId, PieceId, Side)>,
    /// The loops left of the face once the bands are taken off, each a cyclic list of rail
    /// stretches and original edge stretches.
    pub loops: Vec<Vec<LoopSegment>>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoopSegment {
    Rail { track: TrackId, piece: PieceId, side: Side },
    Edge { edge: EdgeId, range: [f64; 2] },
    /// The boundary of a vertex region (2.3): closed by the corner construction, counted as a
    /// face in the closure check.
    Region { vertex: VertexId },
}
#[derive(Debug, Clone, Default)]
pub struct Arrangement { pub faces: Vec<FaceCut> }

// plan/stage.rs  (BT-54 fills it)
/// The tracks built and merged together in one session pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stage { pub tracks: Vec<TrackId> }
```

### 2.6 The producer signature

Every old mechanism reports what it did through one function with this signature, in its own file.
BT-01 creates every file below with a body that returns `Ok(Claimed::Nothing)` and writes the
registry once. A producer piece fills its own file and touches no other.

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/produce.rs
use crate::blend::fillet_corner::p3::FilletCorner;
use crate::blend::fillet_executive::session::SolverObject;
use crate::blend::fillet_geom::p1::FilletBrep;
use crate::kernel::Kernel;
use crate::topology::Brep;
use crate::Result;
use super::blend_plan::{PlanInput, PlanStage};
use super::track::{Chain, TrackBuilder};

/// What a producer reads: the live session, after the pipeline stage `stage`.
pub struct ProduceCx<'a> {
    pub k: &'a Kernel,
    /// The body being blended. `&mut` for the border queries only (2.2): a producer edits
    /// nothing.
    pub target: &'a mut Brep,
    /// The session's pseudo B-rep: rails, cross-sections, fillet vertices, typed by
    /// `FilletEdgeType`.
    pub pseudo: &'a FilletBrep,
    /// The session's solvers, indexed by `FilletSolverId.0`.
    pub solvers: &'a [Option<SolverObject>],
    /// The session's corners, indexed by `FilletCornerId.0`.
    pub corners: &'a [FilletCorner],
    pub input: &'a PlanInput,
    pub stage: PlanStage,
    /// The body's intersection tolerance, for `TrackBuilder`'s `tol` arguments.
    pub tol: f64,
}

/// Whether the mechanism acted on the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claimed { Nothing, Recorded }

/// A producer: reports into `out` the pieces, switches and events its mechanism made for
/// `chain`. It reads; it decides nothing and builds nothing.
pub type ProduceFn = fn(&mut ProduceCx<'_>, &Chain, &mut TrackBuilder) -> Result<Claimed>;

/// Every producer, in the order the recorder runs them. `trace` is first and makes the pieces;
/// the others refine them. Nobody but BT-01 edits this list.
pub const PRODUCERS: &[(&str, ProduceFn)] = &[
    ("trace",           trace::produce),
    ("rollover_whole",  rollover_whole::produce),
    ("rollover_partway", rollover_partway::produce),
    ("edge_pipe",       edge_pipe::produce),
    ("crease",          crease::produce),
    ("carried_face",    carried_face::produce),
    ("run_out",         run_out::produce),
    ("seam",            seam::produce),
    ("end",             end::produce),
    ("vertex_region",   vertex_region::produce),
    ("meet",            meet::produce),
    ("fold_collapse",   fold_collapse::produce),
];
```

| producer file (`plan/produce/`) | reads | writes |
|---|---|---|
| `trace.rs` | each solver's `FilletGeom`: `rails`, `center_line_curve`, `off_surfs`; `FilletSolver::edgeuses` | one `PieceDraft` per solver geometry with `Support::Face` on both sides |
| `rollover_whole.rs` | `FilletSolver::rolled_faces`, `rollover_proof` (`fillet_tangent_rollover.rs`, `session/tangent_rollover.rs`) | the piece's support becomes the face beyond; `across` gets the `Smooth` border |
| `rollover_partway.rs` | `FilletGeomType::TangentRollover` geometries, `FilletEdgeType::{OnEdge, OnExtendEdge}`, `fillet_solver/p5/recovery.rs` results | `switch(.., Border::Smooth, SwitchChoice::Next, ..)` at each crossing |
| `edge_pipe.rs` | `FilletSolver::rolled_edges` (`edge_support.rs`) | `switch(.., SwitchChoice::Pipe, Support::EdgePipe, ..)` |
| `crease.rs` | `FilletEdgeType::CliffRail`, `FilletGeomType::CliffRollover`, `session/cliff_overflow.rs`, `session/trim_at_creases.rs` | `switch(.., SwitchChoice::Continue, Support::Continued, ..)` |
| `carried_face.rs` | `carried_face::carried_faces` | the `Smooth` borders a carried face stands for, as `across` |
| `run_out.rs` | `run_out::plan` | an `End` whose `on` lists the faces the run-out prism crosses |
| `seam.rs` | `chain_seams.rs`, `seam_pieces.rs`, `FilletSolver::seam_domain` | nothing but a check: every seam a band crosses is a `Border::Seam` with no event; a seam that today ends a piece is reported as `PlanDefect::SeamEndsPiece` |
| `end.rs` | corners whose `BlendCorner::event` is `End`, `BlendEnd`, `blend_corner/end.rs` | `EventKind::End` |
| `vertex_region.rs` | `blend_corner::classify`'s result per corner, `FilletCornerType` | `EventKind::VertexRegion` |
| `meet.rs` | `session/touching_rails.rs`, `bands_crossing_past_ends`, `bands_meeting_at_free_ends`, `run_ons_along_rails` | `EventKind::Meet` |
| `fold_collapse.rs` | the error record of `refuse_irregular_balls`, `refuse_collapsed_offsets`, `refuse_balls_past_an_end`; closed edges | `EventKind::{Fold, Collapse, Closes}` |

Two stages of every producer's life:

1. **Shadow** (pieces BT-10 to BT-20). The old mechanism still runs where it always ran. The
   producer reads what it left behind and reports it. No behaviour change, no goldens move.
2. **Real** (pieces BT-39 to BT-44, BT-56). The track driver (`plan::build`, BT-37 and BT-38) makes
   the decision from borders and policy, and calls the mechanism's numerical part to fill the piece.
   The mechanism's own trigger, its pre-trace decision and its private record on the solver are
   deleted in that piece. The shadow producer file is deleted in BT-58.

### 2.7 The consumer API

Later stages read the plan through these functions only. A consumer never matches on
`Piece::solver`, `Piece::geom`, `FilletGeomType`, `FilletEdgeType`, `rolled_faces`, `rolled_edges`
or a producer's name.

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/read.rs
impl BlendPlan {
    pub fn track(&self, id: TrackId) -> Option<&BlendTrack>;
    /// The track that blends `edge`, and the stretch of its parameter the edge covers.
    pub fn track_of_edge(&self, edge: EdgeId) -> Option<(&BlendTrack, SpineRange)>;
    /// Every piece with a foot on `face` (as `Face` or `Continued`), with its track and side.
    pub fn pieces_on_face(&self, face: FaceId) -> Vec<(TrackId, &Piece, Side)>;
    /// Every face any band touches: supports and every face behind an `across` border.
    pub fn band_faces(&self) -> Vec<FaceId>;
    /// The vertex region at `vertex`, with the track that holds it.
    pub fn vertex_region(&self, vertex: VertexId) -> Option<(TrackId, &Event)>;
    /// Every `Meet` between the two tracks, from `a`'s side.
    pub fn meets(&self, a: TrackId, b: TrackId) -> Vec<&Event>;
    /// The plan's outcome: `Builds`, or the first refusing event.
    pub fn outcome(&self) -> PlanOutcome;
    /// The build order (one stage of every track when `stages` is empty).
    pub fn stages(&self) -> Vec<Stage>;
    /// The cut of `face`, once the arrangement exists.
    pub fn face_cut(&self, face: FaceId) -> Option<&FaceCut>;
}

impl BlendTrack {
    pub fn piece(&self, id: PieceId) -> Option<&Piece>;
    pub fn event(&self, id: EventId) -> Option<&Event>;
    /// The piece holding `t`. At a piece boundary: the later piece.
    pub fn piece_at(&self, t: f64) -> Option<&Piece>;
    pub fn support_at(&self, side: Side, t: f64) -> Option<&Support>;
    /// The events with `range.t0 <= at.t <= range.t1`, in order.
    pub fn events_in(&self, range: SpineRange) -> Vec<&Event>;
    /// The track's first and last event: `End`, `VertexRegion`, or `Closes` twice for a closed
    /// track.
    pub fn ends(&self) -> Option<[&Event; 2]>;
    /// The rail of `side` as a sequence of pieces' rails, in order: what trim, classify and the
    /// face builder walk.
    pub fn rail(&self, side: Side) -> Vec<(&Piece, &Rail)>;
}
```

`plan::refusal` turns the outcome into the kernel's existing error, so no error type changes for
callers:

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/refusal.rs
/// The refusal the plan's first refusing event stands for: `SolidError::FilletRefused` with the
/// event's reason and `first_size` (less the open-bound margin of `generic-blend.md` §3.5), the
/// entity the event's border or vertex names, and the event's point as the site. `None` when the
/// plan builds.
pub fn refusal(plan: &BlendPlan, operation: &'static str) -> Option<SolidError>;
```

### 2.8 Canonical form (for split invariance)

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/canonical.rs
/// A plan with every representation-only border removed: `Switch` events whose border
/// `is_representation_only()` are dropped and the pieces on either side merged; `across` lists
/// lose those borders; face, edge and vertex ids are replaced by the surface's analytic class
/// and a point. Two plans of congruent input have equal canonical forms.
#[derive(Debug, Clone, PartialEq)]
pub struct CanonicalPlan { /* tracks: Vec<CanonicalTrack> ... plain data, no ids */ }

impl BlendPlan {
    pub fn canonical(&self, k: &Kernel, b: &Brep) -> Result<CanonicalPlan>;
}
impl CanonicalPlan {
    /// Equal within `tol` on every `t`, point and size; equal exactly on every kind and count.
    pub fn agrees(&self, other: &Self, tol: f64) -> bool;
    /// A stable text form, one line per track, piece and event, for test failure messages.
    pub fn text(&self) -> String;
}
```

### 2.9 How it hangs off `FilletSession`

```rust
// solidcore/crates/solidcore-blend/src/blend/fillet_executive/session.rs
struct SessionObjects<'target> {
    // ... existing fields unchanged ...
    /// The blend plan of this session (`plan` module).
    plan: Option<crate::blend::plan::BlendPlan>,
}

// solidcore/crates/solidcore-blend/src/blend/fillet_executive/session/plan.rs
impl FilletSession<'_> {
    /// The plan recorded by the last `do_fillet`, `create_corners` or `create_fillet_brep` on
    /// this session. It is there after a refused or failed blend too (`PlanStage::Failed`).
    #[must_use]
    pub fn plan(&self) -> Option<&BlendPlan>;
    /// Takes the plan out of the session.
    pub fn take_plan(&mut self) -> Option<BlendPlan>;
}

impl SessionObjects<'_> {
    /// Runs every producer over every chain and stores the plan (`PlanStage` says when).
    pub(super) fn record_plan(&mut self, k: &Kernel, stage: PlanStage) -> Result<()>;
}
```

The executive is generic over its access trait, so the call sites go through one new method with a
default body. The goldens' adapter over `ExecutiveAccess` keeps the default and records nothing.

```rust
// solidcore/crates/solidcore-blend/src/blend/fillet_executive/p3.rs
pub trait BrepCreationAccess<O: ClassObject + SolutionObject + Ord>: /* unchanged supertraits */ {
    // ... existing methods unchanged ...

    /// Record the blend plan at `stage` (`blend::plan`). The live session's objects record it;
    /// an adapter without a live session has none.
    fn creation_record_plan(&mut self, _k: &Kernel, _stage: PlanStage) -> Result<()> { Ok(()) }
}
```

Call sites, all in `FilletExecutive::create_fillet_brep`, placed by BT-01:

```rust
self.calculate_solver_geometry(k, access)?;
access.creation_record_plan(k, PlanStage::Traced)?;            // new
// ... unchanged ...
if let Err(failed) = self.classify_solver_rails(k, access) {
    return self.refuse_rollover_past_its_fit(k, access, failed);
}
access.creation_record_plan(k, PlanStage::Classified)?;        // new
access.creation_check_closure(k)?;                             // new; default Ok(()); BT-53 fills it
                                    // fn creation_check_closure(&mut self, _k: &Kernel) -> Result<()>
let fillet = self.build_fillet_faces(k, access)?;
```

and a third on the error path, first thing inside `if let Err(err) = build_result {`:

```rust
access.creation_record_plan(k, PlanStage::Failed)?;            // new
```

Two rules make these calls safe:
- At `PlanStage::Failed`, `record_plan` always returns `Ok(())`, in every step of the rebuild: it
  records what it can and stores anything it could not as `PlanDefect::NotRecorded`, so it never
  replaces the blend's own error.
- While the plan is an observation (until BT-37), `record_plan` returns `Ok(())` at every stage and
  stores defects in `BlendPlan::defects`. From BT-37 on, a defect at `Traced` or `Classified` is the
  blend's error.

Ops reads the plans of the last call the same way it reads the failure code:

```rust
// solidcore/crates/solidcore-ops/src/session.rs
/// The blend plans of the last blend call on this thread, one per kernel session the call ran,
/// in order, as canonical text (`CanonicalPlan::text`) and as counts. Taken like
/// `take_failure_code`. Empty when the last call was not a blend.
pub fn take_blend_plans() -> Vec<PlanSummary>;

#[derive(Debug, Clone, PartialEq)]
pub struct PlanSummary {
    pub tracks: usize,
    pub pieces: usize,
    /// Events by kind name ("Switch", "Meet", "End", "Fold", "Collapse", "Closes",
    /// "VertexRegion"), sorted by name.
    pub events: Vec<(&'static str, usize)>,
    /// `Some(size)` when the plan refuses and the event names a size.
    pub refused_size: Option<f64>,
    pub canonical: String,
    /// The plan's defects, as text (BT-03; empty for a sound plan).
    pub defects: Vec<String>,
}
```

### 2.10 Invariants as assertions

Seven invariants. Each is a test. 1, 2 and 6 are also `BlendPlan::check`, which the session calls
after every `record_plan` in test builds and, from BT-37, in every build.

```rust
// solidcore/crates/solidcore-kernel/src/error/blend/plan.rs
/// A blend plan that breaks one of its invariants.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanDefect {
    /// Invariant 1: a rail is farther than its enclosure's bound from its named support.
    RailOffSupport { track: u32, piece: u32, side: u8, rail_t: f64, distance: f64 },
    /// Invariant 2: a piece starts or ends where no event is.
    PieceWithoutEvent { track: u32, piece: u32, end: u8 },
    /// Invariant 2: two consecutive pieces do not share an end.
    GapBetweenPieces { track: u32, after_piece: u32, gap: f64 },
    /// Invariant 2: a `Switch` with `SwitchChoice::Stop`, a `Fold` or a `Collapse` whose
    /// resolution is `Continues`.
    EventWithoutResolution { track: u32, event: u32 },
    /// Invariant 4 (static half): a refusing event with no `first_size` whose kind is not in
    /// the `UNSIZED` table.
    RefusalWithoutSize { track: u32, event: u32 },
    /// `Support::Blend` names a track or span the plan does not have.
    DanglingSupport { track: u32, piece: u32, side: u8 },
    /// A seam ends a piece (a parameterisation boundary taken for a support boundary).
    SeamEndsPiece { track: u32, piece: u32, edge: u32 },
    /// Invariant 6: a loop of a face's cut does not close.
    LoopOpen { face: u32, gap: f64 },
    /// Invariant 6: the cut complex, vertex regions counted as faces, fails Euler's formula.
    EulerFails { vertices: usize, edges: usize, faces: usize, shells: usize, genus_twice: i64 },
    /// The stages have a cycle: two tracks each rest on the other.
    StageCycle { tracks: Vec<u32> },
    /// A producer or the driver could not record (its message), while the plan is an
    /// observation only.
    NotRecorded { producer: &'static str, why: String },
}
```

```rust
// solidcore/crates/solidcore-blend/src/blend/plan/check.rs
impl BlendPlan {
    /// Invariants 1, 2 and 6, and the static half of 4. The first defect found, in track
    /// order.
    pub fn check(&self, k: &Kernel, b: &mut Brep) -> core::result::Result<(), PlanDefect>;
}
```

The assertions, as `check` evaluates them (`tol` is the body's intersection tolerance;
`point_on`, `distance_to_support`, `is_track_end`, `kind_name`, `loop_gap` and `complex_counts` are
private helpers of `check.rs`):

```rust
// Invariant 1: every piece's rails lie on its named supports over its whole range.
for (side, rail) in piece.rails.iter().enumerate() {
    let bound = match piece.enclosure {
        Enclosure::Exact => tol,                              // the body's intersection tolerance
        Enclosure::Certified { bound } | Enclosure::Bracketed { bound } => bound[side],
    };
    // 17 stations is the test's sampling of a property the enclosure certifies; it is a check
    // of the certificate, never the certificate.
    for i in 0..=16 {
        let u = rail.range[0] + (rail.range[1] - rail.range[0]) * (i as f64) / 16.0;
        let d = distance_to_support(k, b, &piece.support[side], point_on(k, &rail.curve, u)?)?;
        if d > bound { return Err(PlanDefect::RailOffSupport { /* ... */ }); }
    }
}

// Invariant 2: every piece ends in an event; pieces are contiguous; a stop has a refusal.
let [e0, e1] = piece.ends;
let (Some(a), Some(z)) = (track.event(e0), track.event(e1)) else {
    return Err(PlanDefect::PieceWithoutEvent { /* ... */ });
};
if (a.at.t - piece.spine.t0).abs() > tol || (z.at.t - piece.spine.t1).abs() > tol { /* same */ }
if let Some(next) = track.pieces.get(i + 1) {
    if (next.spine.t0 - piece.spine.t1).abs() > tol { return Err(PlanDefect::GapBetweenPieces { /* ... */ }); }
}
if matches!(ev.kind, EventKind::Fold { .. } | EventKind::Collapse { .. }
        | EventKind::Switch { choice: SwitchChoice::Stop, .. })
    && ev.resolution == Resolution::Continues
    && !is_track_end(track, ev)
{ return Err(PlanDefect::EventWithoutResolution { /* ... */ }); }

// Invariant 4, static half: a refusal names a size.
if let Resolution::Refuses(reason) = ev.resolution {
    if ev.first_size.is_none() && !UNSIZED.contains(&kind_name(&ev.kind, reason)) {
        return Err(PlanDefect::RefusalWithoutSize { /* ... */ });
    }
}

// Invariant 6: closure before any surface or B-rep edit (once `arrangement` is Some).
for cut in &arrangement.faces {
    for lp in &cut.loops { if let Some(gap) = loop_gap(k, b, self, lp)? { if gap > tol {
        return Err(PlanDefect::LoopOpen { /* ... */ }); } } }
}
let (v, e, f, s, g2) = complex_counts(self, b)?;   // vertex regions count as faces
if (v as i64) - (e as i64) + (f as i64) != 2 * (s as i64) - g2 { return Err(PlanDefect::EulerFails { /* ... */ }); }
```

The other invariants are tests, not `check`:

| # | invariant | how it is asserted |
|---|---|---|
| 3 | Split invariance | the split suite (3.1): equal outcome, equal volume to `1e-9` relative, equal refusal size, and `canonical().agrees(..)` between the split and unsplit plans |
| 4 | A named size builds, and the next size up does not | `named_size_builds_and_the_next_does_not` (3.1): for every refusing row, build at the named size `s` (must build and pass the solid check) and at `s + max(1e-3 * s, 1e3 * tol)` (must be refused) |
| 5 | Every consumer reads `Piece` / `Event` only | the grep gate (BT-07): a list of allowed occurrences of `rolled_faces`, `rolled_edges`, `rollover_proof`, `FilletGeomType::TangentRollover`, `FilletGeomType::CliffRollover`, `FilletEdgeType::OnEdge`, `FilletEdgeType::OnExtendEdge`, `.solver`/`.geom` of a `Piece`, outside `blend/plan/produce/` and `blend/plan/build.rs`; the list only shrinks and is empty after BT-58 |
| 7 | Nothing above the session matches a blend error to try another construction | the layer gate (BT-07): a list of the sites in `solidcore-ops/src/blend.rs`, `crates/kernel/src/blend*.rs`, `crates/smlib/src/core/blend.rs` and `crates/doc/src/eval.rs` that match a blend `Err` and then call a blend, a boolean or a pass again; the list only shrinks and is empty after BT-55 |

---------------------------------------------------------------------------------------------------

### 2.11 As built (BT-01 to BT-03)

What the code does where this section left a choice open, or departs from it:
- `PlanDefect`'s variants are in name order (`error/blend.rs` tests every enum under `error/blend/` is
  sorted); `error/blend.rs` also has `mod plan;`. Every public item has a doc comment (`missing_docs`).
- `session.rs` overrides `creation_record_plan` in its `BrepCreationAccess` impl; the live session
  records, the goldens' adapter does not. `record_plan` carries `#[expect(clippy::unnecessary_wraps)]`
  until BT-37 makes it fallible.
- `TrackBuilder`: `finish` links ends within the largest `tol` any `event` or `switch` was given; on a
  closed chain the chain's length is the place `t = 0`. `piece()` refuses only a non-finite or backwards
  spine; `finish` reports an overlap as a negative `GapBetweenPieces`, and also reports
  `EventWithoutResolution`. `switch` refuses `Stop` and a negative or non-finite `tol`; a repeated equal
  switch is a no-op. Added read accessors `chain()`, `spines()`, `has_event_at()`.
- `read.rs` is plain lookups (BT-01).
- A plan from an earlier call is dropped at `creation_smooth`, the first step of every
  `create_fillet_brep`, with its kept copy (below): a refusal before the trace leaves no plan (BT-03).
- The recorder (BT-03) builds chains as 2.4 says (G1 against the chain's end edge; a chain closes only
  where its last edge continues its first G1); a chain's size and section are its first solver's.
  Until BT-16, BT-17 and BT-20 record them, it gives each chain end and inner vertex that no event
  names the event the session's corner there stands for (`End` for an End corner, `VertexRegion`
  otherwise, `Closes` at a closed chain's start; a corner with no blend class is a `NotRecorded`
  defect; a vertex where the trace recorded a representation `Switch` carries none). An open chain's end event lies at the `t` where its pieces end, its point the vertex's.
  **BT-16, BT-17 and BT-20 delete this fallback** in `session/plan.rs` when they record these events.
- The trace (BT-03): side A is the first chain edge's first edge use's side; on each chain edge it is
  the edge use whose orientation, taken the way the chain runs over that edge, matches, and a rail goes to the face its pseudo-B-rep edge names (`orig_face`), which is also its piece's
  support; a rail's range is the stretch of its curve between its edge's vertices. Where a side's face
  changes between two pieces across an edge `faces_continue` proves a split, it writes that `Switch`
  (`Smooth`, `same_surface: true`); where two pieces on the same faces meet at a vertex a side face's
  seam arrives at, a `Switch` across that `Border::Seam` (the old pipeline's seam pieces; BT-19 reports
  them). Pieces are `Exact` for an exact-class geometry, else `Bracketed` by the geometry's deviations.
- `check` (BT-03): invariants 1 and 2 (a closed track's pieces must go all the way round). Invariant 1 measures the distance to the support's surface over its
  natural domain grown by half (not the trimmed face: BT-08), to the pipe for `EdgePipe`; `Blend` is not
  measured yet. A failed query is `NotRecorded { producer: "check" }`.
- `canonical` (BT-03): a foot is its support kind, its surface class and the two ends of its rail over
  the merged piece (not the rail between them); feet are ordered by the first piece, tracks by length and
  first foot; an open track runs from its lower end; a closed track's places are measured from its event
  at the lowest point other than `Closes` (with none, its feet are compared by kind and class only), and
  its direction is the chain's.
- Ops: `run_with` turns `record_blend_plans` on at each kernel call's start and off at its end (so a
  session outside ops keeps nothing); a session keeps the plan of its classification or failure with
  its canonical form. `take_blend_plans` gives the last kernel call's plans (a blend that runs several
  kernel calls gives its last call's); `PlanSummary` carries `defects`.
- Cost (BT-03), counted, every fillet, at `Traced` and `Classified` (and `Failed`): per piece the trace
  makes 4 rail-end evaluations, and 4 closest points, 4 arc lengths and 8 end evaluations on its own
  chain edge (a place is measured from the end the chain reaches the edge by, read from the points; a
  closed curve's parameter is brought back a period), 2 closest points per rail for its stretch, and
  `check` 34 rail evaluations and 34 surface projections; per chain one arc length per edge and one G1
  test per joint. In ops, the canonical form adds 4 rail evaluations per merged piece, at
  `Classified` and at `Failed`.
- Known, not handled (BT-03): a geometry that runs over several chain edges is placed on its own edge
  only; one that crosses a closed chain's `t = 0` gets the complement of its span; a rail's parameters
  on a periodic rail are not kept inside its interval. The `chord` rows of the split suite show the
  second. `ProduceCx` gained `active`, the solvers the executive builds from after joining smooth
  sequences (snapshotted at `creation_smooth`); `PlanInput.picks` are those solvers' edges. A
  composite curve of a joined sequence is projected on globally, so a nearer stretch of the same
  sequence can misplace a rail end (a narrow neck).
- The corner contract (BT-61), as built:
  - `CornerClass` and its parts (`JoinKind`, `TurnShape`, `BallKind`, `ChamferKind`, `RollOverKind`,
    `SetbackFillKind`, `SetbackWhy`, `SetbackDecline`, `Unbuilt`) are in the kernel crate's
    `blend_corner/class.rs` and re-exported from `plan::event`, which is how the blend crate, ops and
    applications' tests name them (the blend crate's `blend_corner.rs` is BT-46's and re-exports
    nothing new).
  - `RollOver { first: u8, kind }`: `first` is the index in the region's `tracks` of the arm built
    first, not a `Side` (`Side` is the blend crate's, and names a foot, not a blend). There is one
    `RollOverKind`, the kernel's; `blend_corner::rollover::RollOverKind` is a re-export of it.
  - `TurnShape` has a fourth value, `TwoEdges`: two blended edges alone at a vertex where their
    faces touch tangentially (the factory's two-of-two Turn).
  - `SetbackDecline` has 13 values, one per exit of `classify_setback` that takes no Setback, in
    its order: `NotAllBlended`, `NotConstantRound`, `TwoOffsets`, `EdgeWithoutCurve`, `TangentEdges`,
    `FaceNotPlaneOrQuadric`, `CurvedEdgeBetweenPlanes`, `CurvedFaceNeedsCircular`, `MixedSections`,
    `OpenBesideCurvedFace`, `EqualRounds`, `EaseBesideCurvedFace`, `MixedConvexity`.
  - `Unbuilt::TwoEdgesNotSmooth` stands for two of the factory's exits: two edges alone that
    neither continue each other nor shrink to the vertex, and one closed edge alone meeting itself
    at an angle. `SetbackWhy` is the first that holds, in its order.
  - The parts derive `Hash`; `CornerClass` does not, because `BlendEnd`, `BlendTurn` and
    `FilletCornerKind` do not (they are not BT-61's files).
  - `CornerClass::as_blend_corner()` is total: `RollOver`, `Legacy` and `Unbuilt` give the tag with
    no event (`BlendCornerEvent::None`). `CornerClass::from_tag(tag, blended, edges)` is the way
    back for a corner the blend corner built; the tag holds no Chamfer kind and no Setback order,
    fill or reason, so those come out as `Mitre` and `1, Convex, Asked` until BT-16 reads them from
    the corner. `name()` is the census key.
  - `VertexRegion { vertex, class, tracks: Vec<RegionArm>, footprint: Footprint, faces, free_edges }`.
    `RegionArm.handover` is the track parameter where the arm's last piece ends. `Footprint { extent,
    reach }`: `extent` is `Unmeasured`, `Provisional` or `Fixed` (BT-64's "provisional" mark);
    `reach` is, per face the region lies on, a bound on how far from the vertex it reaches along
    that face, in ring order. `faces` is what the region adds to the cut complex and `free_edges`
    the boundary edges it leaves open.
  - Until BT-16, the recorder's fallback gives a region the class of its corner's tag, each arm's
    handover the place of the event, an `Unmeasured` empty footprint, `faces: 1` and
    `free_edges: 0`.
  - The canonical form prints a region's class: `name()` and what it carries, less the body's ids
    (a `Cliff` Join's rim and face) and the order of the arms (a Roll-over's `first`). So a Turn
    whose shape differs between a split and an unsplit body does not agree.
  - `PlanDefect::RegionWithoutClass { track, vertex }`: a track reaches a blended vertex that no
    `End` or `VertexRegion` of it names, or whose region lists no arm for the track. Nothing emits
    it yet: BT-16 does, in place of the fallback's `NotRecorded`.
- The session-level plan tests are in `solidcore/crates/solidcore/tests/fillet_session.rs`
  (`plan_records`).
- The split suite (BT-02) runs its session level inside `session::with_body` on the ops body, with
  `create_corners`, the chamfer corners bevelled, `do_filleting` and `stitch_and_orient`; its seam rows use
  a notch 4 wide and 3 deep and an r 1 rim round, rounds only. `split_plans_agree_with_the_unsplit_plan`
  keeps a known-failing list (`PLAN_FAILS`: the `chord` rows, whose arc holds the rim's seam vertex).

## 3. Test assets

General rules (root `AGENTS.md`, `generic-blend.md` §8):
- Tests go in **existing area files**. No file per bug, no file per piece. The files are named
  below.
- The failing test is committed before the fix.
- Gates are values a wrong result would change: exact volumes, distances to the exact surface,
  counts, sizes. Timings are never gates.
- The answer never comes from a kernel, ours included. It comes from a closed form, a hand
  calculation, or an invariant.
- Run ops tests in the dev profile (debug assertions on).

### 3.1 The split-invariance suite

**Where it lives.** One section at the end of
`solidcore/crates/solidcore-ops/tests/tangent_rollover.rs`, the existing area file for a rail that
leaves its face. It is part of the `ops` test target:

```sh
cargo test -p solidcore-ops --test ops tangent_rollover::split_
```

**What a row is.** A base solid, zero or more plane splits of support faces (each leaves the solid's
point set unchanged; the harness asserts the split body's volume equals the base's to `1e-9`
relative before blending), the picks, a blend kind and a size.

**The recipe format** (BT-02 writes exactly this):

```rust
/// A base solid of the split suite.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Base { Box, CylRim, LBlock, BossFoot, Corner3, TwoEdges }

/// A split of the support face through `face_at` by the plane through `origin` with `normal`.
#[derive(Clone, Copy, Debug)]
struct Split { face_at: [f64; 3], origin: [f64; 3], normal: [f64; 3] }

/// What a row must give.
#[derive(Clone, Copy, Debug)]
enum Expect {
    /// Builds, with this volume (closed form), within 1e-6 mm^3.
    Volume(fn() -> f64),
    /// Refused naming this size (closed form), within 1e-6 mm.
    Refused(fn() -> f64),
}

/// Whether a row meets its expectation today, per level.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Today { Passes, Fails(&'static str) }

struct SplitRow {
    id: &'static str,
    base: Base,
    kind: Blend,                       // Blend::Round or Blend::Chamfer
    size: f64,
    splits: &'static [Split],
    /// A point on each picked edge, after the splits.
    picks: &'static [[f64; 3]],
    expect: Expect,
    /// `[ops level, kernel session level]`.
    today: [Today; 2],
}

const SPLIT_ROWS: &[SplitRow] = &[ /* one row per line; see the tables below */ ];
```

A split is made with the existing `solidcore_ops::split::split_faces` and a
`Tool { surface: RecordSurface::Plane { origin, u_axis, v_axis }, domain }`, as `boss_with_a_seam`
in the same file does.

**Two levels.** Every row runs twice:
- *ops level*: `solidcore_ops::blend_with` on the body, as an application calls it;
- *kernel session level*: `FilletSession` on `common::kernel_copy(&body)`, with
  `prepare_constant_radius_edges` or `prepare_chamfers` and `do_fillet`, so no ops pre-edit
  (`without_splits_at_picks`, seam turns, run-outs, turns) can mask a failure.

**The gate tests** (four `#[test]` functions, all table-driven):

| test | asserts |
|---|---|
| `split_rows_marked_passing_pass` | every row and level with `Today::Passes` meets `expect`; the split body's result equals the unsplit base's (same outcome; volumes equal to `1e-9` relative; refusal sizes equal to `1e-9` relative) |
| `split_rows_marked_failing_still_fail` | every row and level with `Today::Fails` does **not** meet `expect`. A piece that fixes a row must flip it to `Passes` in the same change, or this test fails. This is the known-failing list. |
| `split_plans_agree_with_the_unsplit_plan` | for every row marked `Passes` at the session level: `plan.canonical()` of the split body `agrees` with the unsplit base's (from BT-03 on) |
| `named_size_builds_and_the_next_does_not` | invariant 4 on every row whose `expect` is `Refused`, and on the probe rows below |

One row is one line of `SPLIT_ROWS`, so two pieces that flip different rows do not conflict.

**The bases and their closed forms.** Lengths in mm, volumes in mm^3.

| base | construction | picks | round | chamfer |
|---|---|---|---|---|
| `Box` | box `[0,0,0]`-`[40,30,20]` | the top front edge through `(20,0,20)` | r 4: `24000 - 160(4 - pi)` = 23862.654824574 | d 4: `24000 - 8*40` = 23680 |
| `CylRim` | cylinder radius 15, height 20, base centre `(0,0,0)`, axis z | the top rim through `(0,15,20)` | r 3: `4275 pi + 54 pi^2` = 13963.267231755 | d 3: `4374 pi` = 13741.326266802 |
| `LBlock` | box `[0,0,0]`-`[40,30,10]` joined with box `[0,20,10]`-`[40,30,30]` | the concave edge through `(20,20,10)` | r 4: `20640 - 160 pi` = 20137.345175426 | d 4: 20320 |
| `BossFoot` | box `[0,0,0]`-`[60,60,10]` joined with a cylinder radius 10, height 15, base centre `(30,30,10)` | the boss's foot through `(30,40,10)` | r 3: `36000 + 1725 pi - 58.5 pi^2` = 40841.875469979 | d 3: `36000 + 1599 pi` = 41023.406653090 |
| `Corner3` | box `[0,0,0]`-`[40,30,20]` | the three edges at `(0,0,20)`: through `(20,0,20)`, `(0,15,20)`, `(0,0,10)` | r 4: `22688 + 312 pi + 32 pi / 3` = 23701.687229558 | d 4, mitred corner: `24000 - (8*90 - 48)` = 23328 |
| `TwoEdges` | box `[0,0,0]`-`[40,30,20]` | the two long top edges through `(20,0,20)` and `(20,30,20)` | r 6: `21120 + 720 pi` = 23381.946710585 | d 6: 22560 |

Derivations, so they can be checked by hand:
- Straight edge between square planes, length L: a round r removes (convex) or adds (concave)
  `r^2 (1 - pi/4) L`; an equal chamfer d removes or adds `d^2 / 2 * L`.
- Circular edge of radius R between a plane and a coaxial cylinder (Pappus): the round's section is
  the spandrel of area `r^2 (1 - pi/4)` whose centroid is `c = r (10 - 3 pi) / (3 (4 - pi))` from
  each face; the ring's volume is `2 pi (R -+ c) r^2 (1 - pi/4)`, minus at a convex rim, plus at a
  concave foot. The chamfer's section is the triangle `d^2 / 2` with its centroid `d / 3` from each
  face: `2 pi (R -+ d/3) d^2 / 2`.
- Three equal rounds at a box corner (the Ball): removed `r^2 (1 - pi/4) (L1 + L2 + L3 - 3r) +
  r^3 (1 - pi/6)`.
- Three equal mitred chamfers at a box corner: removed `d^2/2 (L1 + L2 + L3) - 3 d^3/3 + d^3/4`
  (inclusion and exclusion of the three half-space cuts).

Because a split never changes the solid, every split row of a base has the base's closed form.

**The rows.** Row id: `<base>-<transform>-<round|chamfer>`. Every transform is run as a round and as
an equal chamfer at the base's size. "Fails" below is the ops-level result measured on a v0.54.0
build one day older than the baseline; BT-02 re-measures both levels on the baseline sha and writes
what it finds into `today`.

Rows that fail today (28). These are the suite's reason to exist. (BT-02 measured 24 of them failing at
ops and session level: `slant` and `slant-both` build the closed form at both levels and fail only in
the application, so their `today` is `Passes`.)

| transform | base | splits (face point; plane origin; normal) | picks | today, round / chamfer |
|---|---|---|---|---|
| `2strips` | `Box` | top `(20,15,20)`: `(0,1,0)`,Y and `(0,2.5,0)`,Y | base | status 1001 "Corner Edge Computation Failure" / same |
| `3strips` | `Box` | top: `(0,1,0)`,Y; `(0,2,0)`,Y; `(0,3,0)`,Y | base | status 1001 / status 1001 |
| `2strips-floor` | `LBlock` | floor `(20,10,10)`: `(0,19,0)`,Y and `(0,17.5,0)`,Y | base | builds 20087.470119 (wrong) / builds 20140 (wrong) |
| `3strips-floor` | `LBlock` | floor: `(0,19,0)`,Y; `(0,18,0)`,Y; `(0,17,0)`,Y | base | builds wrong / builds wrong |
| `2strips-wall` | `LBlock` | wall `(20,20,20)`: `(0,0,11)`,Z and `(0,0,12.5)`,Z | base | builds wrong / builds wrong |
| `2strips-cyl` | `BossFoot` | boss wall `(30,40,20)`: `(0,0,11)`,Z and `(0,0,12)`,Z | base | refused naming 0.99 / refused naming 1 |
| `3strips-cyl` | `BossFoot` | boss wall: `(0,0,11)`,Z; `(0,0,11.8)`,Z; `(0,0,12.5)`,Z | base | refused naming 0.99 / refused |
| `slant` | `Box` | top: `(0,2,0)`, normal `(-0.1,1,0)` | base | refused naming 1.99 / 2 |
| `slant-side` | `CylRim` | side `(0,15,10)`: `(0,0,17)`, normal `(-0.05,0,1)` | base | refused naming 2.24 / 2.25 |
| `slant-cyl` | `BossFoot` | boss wall: `(30,30,13)`, normal `(0.05,0,1)` | base | refused naming 2.49 / 2.589 |
| `slant-both` | `TwoEdges` | top: `(0,2,0)`, normal `(-0.65,1,0)` | base | refused naming 1.99 / 2 |
| `corner-strip-top` | `Corner3` | top: `(0,2,0)`,Y | base plus `(0,1,20)` | refused naming 2 / status 1001 "Unable to Compute Geometry" |
| `corner-strip-front` | `Corner3` | front `(20,0,5)`: `(0,0,18)`,Z | base plus `(0,0,19)` | refused naming 2 / status 1001 |
| `across-top` (chamfer only) | `CylRim` | top `(0,0,20)`: `(5,0,0)`,X | `(0,15,20)` and `(15,0,20)` | chamfer: status 1001 "Unable to Trim Rail Curve" |
| `across-top-1pick` (chamfer only) | `CylRim` | top: `(5,0,0)`,X | `(0,15,20)` with its tangent chain | chamfer: status 1001 |

(X, Y, Z are the unit axes. 13 transforms as round and chamfer are 26 rows; the last two are 2
more.)

Rows that pass today and must keep passing (controls). BT-02 enters all of them.

| transform | bases | splits |
|---|---|---|
| `none` | all six | none |
| `out` (split outside the band) | `Box` top `(0,8,0)`,Y; `CylRim` side `(0,0,12)`,Z; `LBlock` floor `(0,10,0)`,Y; `BossFoot` boss wall `(0,0,20)`,Z | one |
| `2out` (two strips outside) | `Box` top `(0,8,0)`,Y and `(0,12,0)`,Y; `CylRim` side `(0,0,12)`,Z and `(0,0,8)`,Z | two |
| `at-rail`, `before-rail`, `past-rail` | `Box` top at y = 4, 3.999, 4.001; `CylRim` side at z = 17; `LBlock` floor at y = 16 | one |
| `1strip` (one strip inside the band) | `Box` top `(0,2,0)`,Y; `CylRim` side `(0,0,18.5)`,Z; `LBlock` floor `(0,18,0)`,Y and wall `(0,0,12)`,Z; `BossFoot` boss wall `(0,0,11.5)`,Z | one |
| `1in-1out` | `Box` top y = 2 and 8; `LBlock` floor y = 18 and 10; `BossFoot` wall z = 11.5 and 18 | two |
| `2strips-side`, `3strips-side` | `CylRim` side z = 19 and 18; z = 19, 18.2, 17.5 | two, three |
| `slant-floor`, `slant-wall` | `LBlock` floor `(0,18,0)`, normal `(0.1,1,0)`; wall `(20,0,14)`, normal `(0.1,0,1)` (BT-02: through `(0,0,12)` the plane meets the picked edge at the pick point) | one |
| `across` (split reaching the picked edge, both halves picked) | `Box` top `(15,0,0)`,X with picks `(7,0,20)`, `(30,0,20)`; `LBlock` floor `(15,0,0)`,X with picks `(7,20,10)`, `(30,20,10)` | one |
| `across-1pick` | `Box` top `(15,0,0)`,X with pick `(30,0,20)` and its tangent chain | one |
| `across-short` (0.3 mm chain piece) | `Box` top `(39.7,0,0)`,X with picks `(20,0,20)`, `(39.85,0,20)` | one |
| `chord` (a chord across a closed edge's band) | `CylRim` top `(13.5,0,0)`,X with picks on both rim pieces | one |
| `between-bands`, `in-one-band` | `TwoEdges` top y = 15; y = 3 | one |
| `corner-strip-far` | `Corner3` top y = 6 with picks base plus `(0,3,20)` | one |

Seam rows (controls; they pass today and BT-56 must keep them passing): the `CylRim` base with a
notch cut at 0, 90, 180 and 270 degrees around the rim relative to the seam, and a sphere of
diameter 30 cut flat 8 mm from its centre on +x, -x, +y, -y, +z, -z, rounded r 2 on the flat's rim.
Congruent placements must give equal volumes to `1e-9` relative.

Probe rows for invariant 4 (not metamorphic; no closed-form volume, so they gate only on the named
size property): a plate `[0,0,0]`-`[60,40,10]` with an R 8 round on its top edge through
`(60,20,10)`, joined with a boss of radius 10 and height 15 at `(38,20,10)`; the boss's foot through
`(38,30,10)` is rounded at r 3, 4.5, 6 and 9 and chamfered at the same sizes. Measured by BT-02: r and d 4.5 and 6 are refused at ops naming 3.99 while 4.0 builds, and refused with no
size at session level; 9 builds although 4.5 is refused naming 3.99 (the test also checks that no probe
size above a named one builds). All of 4.5, 6 and the ops level of 9 are `Today::Fails`.

**The axes extension (BT-05)** crosses the `slant` transform with: section kind {round, G2 round,
equal chamfer, two-distance chamfer}; the far vertex {open end, Join into a second picked edge, a
three-edge corner}; support {plane, cylinder}. It adds rows to the same table with the same closed
forms where the section is a round or an equal chamfer; for G2 and two-distance chamfers the gate is
"same as the unsplit base" only (their generation and distance definition are non-goals, so a row
whose unsplit base does not build today is entered as a control that must stay as it is).

### 3.2 The issue corpus

Purpose: every open fillet and chamfer issue the track may fix has a stand-in case that fails today
for the reported reason, so a step's close list is a fact and not a guess.

**Stand-ins only.** A stand-in is a small synthetic recipe, built from primitives, that shows the
same geometry and fails the same way. Rules:
- Build it from the issue's public text and pictures. Never open, download, copy or measure a
  reporter's attached design, STEP file or screenshot of proprietary geometry. Never copy
  coordinates out of an attachment.
- No reporter names, company names, part names or file names anywhere in a case, a commit or a pull
  request.
- If the failure cannot be reproduced from the text alone, the batch report says "needs the
  reporter's file" and no case is added.
- Reduce: the smallest body that still fails the same way. Planes, cylinders, cones, spheres and
  tori first; a spline face only when the issue is about one.
- `core#N` numbers in the lists below are old kernel-mirror numbers and many do not name an issue.
  Resolve each first; if it is not an issue, or is closed by a merged fix, say so in the batch report
  and add no case.

**Format and place.** A stand-in is one kernel-rig corpus entry, in the existing area `fillets`:

- `solidcore/crates/solidcore/tests/kernel_cases/fillets/<issue>-<short-name>.json`: the entry
  (`case`, `area`, `sources`, `what`, `calls`, `bodies`, `params`, `result`, `expected`,
  `operation_expressible`, `expressible`), as that folder's `README.md` ("Adding a case") gives it.
- `.../fillets/<issue>-<short-name>.bodies.json.gz`: the operand records.
- `solidcore/crates/solidcore/tests/kernel_cases_known_failing/fillets/<issue>-<short-name>.json`
  while it fails: `{"issue": "tangency-labs/solidcraft#<n>", "reason": "<text>"}`. The reason starts
  with the bucket tag and the typed failure, then one sentence:
  `"[S] NoRoom(RailLeavesFace): the rail crosses the smooth edge into the earlier round partway"`.
- No render is added with a failing stand-in. The piece that makes it pass adds
  `<case>.jpg` in the same change (`solidcore/AGENTS.md` §4b, "Cases with images").

Write it the supported way: draft `tests/kernel-cases/fillets/<id>/recipe.json` (a list of commands:
`solid.box`, `solid.cylinder`, `solid.split_face`, `solid.fillet`, `solid.chamfer`, ...) and
`expected.json` (`sources`, `what`, `source: "analytic"`, `method`, `body_count`, `volume_mm3` or a
refusal), run `cargo xtask kernel-cases --area fillets --cli target/release/solidcraft-cli --export
DIR`, copy `DIR/fillets/<id>.json` and its `.bodies.json.gz` into the solidcore corpus, and delete
the draft (that folder takes no new cases). `expected` is a closed form with its derivation in
`method`; where no closed form exists, the expectation is an invariant (closed, valid, the blend's
faces within the fit tolerance of the exact ball surface, a refusal that names a size that builds).

**Bucket tags** (one per stand-in):

| tag | meaning |
|---|---|
| S | a foot leaves its support: next face, sliver, earlier round, sharp edge, end across two faces |
| I | two blends of one call interact: bands meet, cross or overlap; a build order matters |
| P | parameterisation: a seam, a pole, a knot line changes the outcome |
| Z | the refusal is right but the size it names is wrong, or missing |
| G | generation: freeform face, variable radius, G2, near-tangent wedge; both feet inside their faces |
| T | tolerance or validity of a built result |

**When a Rust test is also needed** (a typed error, a plan assertion, a size), it goes in the
family's existing ops test file, never a new one:

| what the test is about | file (`solidcore/crates/solidcore-ops/tests/`) |
|---|---|
| a support change (S) | `tangent_rollover.rs` |
| sizes in refusals (Z) | `blend_room.rs` |
| two blends meeting (I) | `blend_crossing.rs` |
| corners of rounds | `blend.rs` |
| corners of chamfers | `blend_chamfer_corner.rs` |
| seams (P) | `blend_seam_band.rs` |
| overflow, creases | `blend_overflow_first.rs` |
| a blend followed by a shell | `blend_hollow.rs` |
| failure codes and typed errors | `failure_code.rs` |
| kernel session level, no ops | `solidcore/crates/solidcore/tests/fillet_session.rs` |
| the border walker | `#[cfg(test)] mod tests` in `query/border.rs` itself |
| plan types, builder, canonical form | `#[cfg(test)] mod tests` in the `plan/*.rs` file under test |

**The batch report.** Each corpus piece ends with a table in its pull request description: issue,
reproduced (yes / no / needs the file / not an issue / already fixed), bucket, typed failure, case
id. BT-36 merges the tables into the census.

### 3.3 Acceptance bars per step

A step is done when its bar holds on the integration branch after that day's main-sync.

| step | pieces | bar |
|---|---|---|
| 0 Contract and observation | BT-01 to BT-20, BT-61, BT-62 | builds for every target incl. wasm32; **no golden moves**; all kernel cases keep their status; the split suite runs at both levels with every row's `today` measured; for every kernel case of area `fillets` that builds, the recorded plan passes `check` and its rails match the built faces' rail edges within the body's tolerance; each shadow producer's named tests (4.6) assert its record |
| corpus | BT-21 to BT-36 | at least 120 of the 166 listed issues have a verdict; every reproduced one has a known-failing stand-in with a bucket; the census table exists |
| 1 Support as a list | BT-37, BT-39, BT-42 | rows `2strips*`, `3strips*` pass at both levels on planes and cylinders; the `LBlock` wrong bodies are gone; `corner-strip-*` rows are no worse; **no row passes by a branch that names the row's shape** (reviewed against 1.4); `or_carried_on` and its helpers deleted for the cases covered; every golden that moves is blessed with its justification |
| 2 Switch in the trace | BT-38, BT-40, BT-41 | rows `slant*` pass at both levels; the probe rows meet invariant 4; no surface extension is used to find a border (`first_crossing` only); the edge pipe and the crease are the driver's choices |
| 3 Ends and corner dispatch | BT-45, BT-63, BT-46, BT-47, BT-43, BT-44, BT-64 | rows `corner-strip-*` and `across-top*` pass; `run_out` and `without_splits_at_picks` deleted; an End across two faces, on a sliver and on an earlier round each has a passing case; the corner class of a vertex does not change when a split vertex is added near it (a suite row per corner kind); the four Setback rows of BT-62 and `corner-split-through-vertex` pass; the census (BT-16) is equal for split and unsplit bodies in canonical form |
| 4 Sizes from events | BT-48, BT-49, BT-51, BT-55 | invariant 4 holds on every refusing suite row and corpus case of bucket Z; `with_largest_fit` and `largest_that_fits*` deleted; a refusal's wall time is not gated, but the count of builds per refusal is 1 |
| 5 Meets and closure | BT-50, BT-52, BT-53, BT-54 | invariants 6 and 7 hold; "Unable to Make Topology" between vertex regions is a named refusal; the two-bands control (two top edges of the 30 mm wide box: builds to r 15.00, refused at 15.01 naming 15) still holds; the five `*_in_turns` drivers and the `Auto` to `Mitre` retry deleted; the layer gate's list is empty |
| 6 Seams | BT-56, BT-57 | the seam rows stay equal; the chamfer added volume is the same at every seam placement; `chain_seams.rs` and `seam_pieces.rs` deleted; the grep gate's list is empty after BT-58 |

Regression rule for every step: a kernel case, an ops test or a golden that passed before the step
and fails after it blocks the step. It is fixed in the step, or the step is not merged.

---------------------------------------------------------------------------------------------------

## 4. The piece list

### 4.1 How to work a piece

1. **Claim** it by commenting `/claim` on the piece's issue in the integration fork, as
   `blend-track/AGENTS.md` says (only `open` + `ready` pieces; one claim per contributor at a time;
   the earliest `/claim` comment wins). Then open a draft pull request against `blend-track` titled
   `BT-NN: <title>`, with the claim body `solidcore/AGENTS.md` §4 asks for (Units, In scope,
   Expected edits, Evidence, Related, Follow-ups, Status). A claim lapses after 12 hours with no
   draft pull request and no progress comment on the issue.
2. **Branch** `bt/NN-short-name` from `blend-track`.
3. **Touch only the files your piece lists.** If you need another file, ask the integration owner on
   the piece's issue; do not edit it. Shared files with a named owner are in 4.2.
4. **Tests first**, in the files section 3 names.
5. **Verify** before asking for a merge: `cargo fmt -p <each crate you touched> --check`;
   `cargo clippy --workspace --all-targets -- -D warnings`; the tests of the crates and modules you
   touched; `cargo check -p solidcore --target wasm32-unknown-unknown`; for a kernel result change,
   the goldens of every unit you touched (`cargo run --profile goldens -p goldens -- --unit <id>
   --goldens`) and `cargo test --release -p solidcore-ops --test kernel_cases -- --ignored`.
6. **A result that changes** needs: the cases that changed with old and new values, why the new one
   is right, pictures before and after from the same view, the golden blessed, the case's
   known-failing file and render updated. No new `Kernel::fixes` field, ever: the default changes.
7. **Delete what you replace in the same piece**, once nothing calls it.
8. **Review** by the repository's reviewer pass before the integration owner merges.
9. **No upstream activity.** Do not open, comment on, label or close anything on
   `tangency-labs/solidcraft` for this track. The integration owner cuts the upstream stack
   (section 6).

Commit messages end with your tool's attribution line, as `solidcore/AGENTS.md` §1 asks. Stage
explicit paths only.

### 4.2 Shared files and who may edit them

These files are large and many steps need them. Only the pieces named may edit them, one at a time,
in the order given. Everyone else reads them.

| file | pieces, in order |
|---|---|
| `solidcore/crates/solidcore-blend/src/blend/fillet_executive/session.rs` | BT-01, BT-03, BT-37, BT-63 (`set_back_marked_corners`, `set_corner_setback`), BT-46, BT-50, BT-58 |
| `.../fillet_executive/p3.rs` | BT-01, BT-47, BT-49, BT-51, BT-58 |
| `.../fillet_executive/session/plan.rs` | BT-01, BT-03, BT-61 (the fallback's `VertexRegion` only), BT-37, BT-53, BT-54 |
| `.../blend/plan/build.rs` | BT-37 lays it out with one function per arm; then BT-38 (the trace switch), BT-40 (`Pipe` arm), BT-41 (`Continue` arm), BT-45 (end walk), BT-46 (region seeding), BT-50 (meet pass), BT-64 (region `handover` and `footprint`), each its own function only |
| `.../blend/plan/check.rs` | BT-01, BT-03, BT-53 |
| `.../fillet_executive/session/fit_size.rs` | BT-49, then BT-50 |
| `.../fillet_executive/session/tangent_rollover.rs`, `.../blend/fillet_tangent_rollover.rs` | BT-37, BT-39, BT-58 |
| `.../fillet_solver/p1.rs` | BT-37, BT-58 |
| `.../fillet_solver/p4.rs`, `.../fillet_solver/p5/recovery.rs`, `.../fillet_solver/trace_reach.rs`, `.../session/trace_reach.rs` | BT-38 |
| `.../blend_corner/end.rs`, `.../fillet_geom/p2.rs` | BT-45, BT-47 |
| `.../blend_corner.rs` (`classify`, `classify_region`) | BT-46 |
| `.../blend/fillet_corner/p3.rs` (`FilletCorner::create`) | BT-46 |
| `.../blend_corner/{ball,chamfer,mixed,rollover,support_ball,swept,tight_corner}.rs` | BT-46 (call sites only) |
| `.../blend_corner/setback.rs` | BT-64 (`set_backs`, `overlap_largest`, `overlapping_setbacks`, the inputs of `classify_setback`, the two `face4::edges` loops), then BT-65 (the predicate only, `can_set_back`); the fill (`blend_setback/**`) is not shared |
| `.../blend_corner/piece.rs`, `.../blend_corner/on_face.rs` | BT-64 |
| `.../blend/plan/event.rs` (`VertexRegion`) | BT-01, then BT-61 |
| `.../blend/plan/canonical.rs` (the `VertexRegion` line), `.../blend/plan/track.rs` (its tests' `VertexRegion`) | BT-01, BT-03, then BT-61 |
| `.../blend_corner/rollover.rs` (`RollOverKind`: a re-export of the kernel's) | BT-61 |
| `solidcore/crates/solidcore-kernel/src/blend/blend_corner.rs` (one `pub mod` line), new `.../blend_corner/class.rs` | BT-61 |
| `solidcore/crates/solidcore-kernel/src/error/blend/plan.rs` | BT-01, then BT-61 (`PlanDefect::RegionWithoutClass`) |
| `solidcore/crates/solidcore-ops/src/blend.rs` | BT-04 (error-mapping functions only: `room_reason`, `session_refusal`, `session_refusal_in`, `blend_failure`, `narrowed`, `turn_refusal`, `refused`, `blend_failure_unsized`, `chamfer_sized`, `failure`, `session_failure`, `noted_failure`, `noted`), then BT-42, BT-43, BT-44, BT-63 (`corners` only), BT-54, BT-57 |
| `solidcore/crates/solidcore-ops/src/session.rs` | BT-03 |
| `solidcore/crates/solidcore-ops/src/error.rs` | BT-04 |
| `crates/kernel/src/blend.rs`, `crates/doc/src/eval.rs`, `crates/smlib/src/core/blend.rs` | BT-04 (match arms for new error variants only), BT-42, BT-63 (`crates/smlib/src/core/blend.rs`: the setback request only), BT-55 |
| the goldens runner's blend caller | BT-63 (the setback request only) |
| `xtask/blend-plan/legacy-corners.txt` | BT-07 (creates and seeds it), then BT-65 (one line removed per exit) |
| `solidcore/crates/solidcore-ops/tests/tangent_rollover.rs` | BT-02 owns the suite section; any piece may flip the `today` of rows it fixes (one line each) and BT-05, BT-06, BT-62 append rows |
| `solidcore/docs/generic-blend.md` | BT-59 |
| `solidcore/scripts/ci/panic-sites.tsv` | any piece, its own rows only |

`blend/plan/**` files each belong to the one piece that 2.1 and the list below name.

### 4.3 Summary

65 pieces. 15 are critical path (the integration owner's), 50 are open. Longest dependency chain:
10 pieces (BT-01, BT-03, BT-37, BT-38, BT-45, BT-47, BT-49, BT-51, BT-58, BT-60). 33 of the 50 open
pieces depend on nothing but step 0.

| wave | pieces | may start when |
|---|---|---|
| step 0 | BT-01, BT-02 (in parallel), then BT-03 | now |
| wave 1 (open, all parallel) | BT-04 to BT-36 | BT-01 merged (BT-04, BT-06, BT-21 to BT-35 need only the baseline; start at once) |
| wave 1: corners (1.5) | BT-61 (critical path), BT-62 | now (BT-01, BT-02 merged); BT-16 waits for BT-61 |
| steps 1 and 2 (critical core, then open conversions) | BT-37, BT-38; BT-39 to BT-42 | BT-03, BT-08 and the piece's shadow producer merged |
| steps 3 to 5 | BT-43 to BT-55, BT-63, BT-64 | as each lists (BT-48 and BT-52 may start right after BT-03) |
| step 6 and close | BT-56 to BT-60, BT-65 | as each lists (BT-65: after the census, one pull request per exit) |

Legend: **[CP]** critical path, integration owner only. **[OPEN]** any contributor.

### 4.4 Step 0: contract and observation

**BT-01 [CP] The contract: types, skeleton, hooks**
- Goal: everything in section 2 exists and compiles, with stub bodies. No behaviour change.
- Files: new `solidcore-kernel/src/query/border.rs` (the types, and the three functions with a body
  that returns an invalid-input error "border walker: not built" until BT-08; never
  `SolidError::Unported`, which is for the port's open calls), `query.rs` (one `pub mod` line), new `solidcore-kernel/src/error/blend/plan.rs`, `error/blend.rs` (one
  `pub use`); new `solidcore-blend/src/blend/plan.rs` and every file of 2.1 under `plan/`, all twelve
  `plan/produce/*.rs` stubs, `blend.rs` (one `pub mod` line); `session.rs` (the `plan` field, `mod
  plan;`), new `session/plan.rs`; `p3.rs` (`creation_record_plan`, `creation_check_closure`, their
  three call sites).
- Depends on: none.
- Acceptance: the workspace builds, wasm32 included; clippy clean; `TrackBuilder` unit tests in
  `plan/track.rs` (`finish` orders, links ends, rejects a piece end without an event, splits a piece
  at a `switch`); no golden moves; `record_plan` is called and stores an empty plan.
- Deletes: nothing.
- Issues: none.

**BT-02 [CP] The split-invariance suite**
- Goal: section 3.1 as running tests at both levels, every row's `today` measured on the baseline.
- Files: `solidcore-ops/tests/tangent_rollover.rs` (one new section at the end).
- Depends on: none (the plan test is added `#[ignore = "needs BT-03"]` and un-ignored by BT-03).
- Acceptance: the four gate tests pass; the pull request description holds the measured table at
  both levels, with each failure sorted into "refused (which reason)", "failed inside (which typed
  failure)" or "built wrong (volume)"; the count of rows whose ops level passes only because an ops
  pre-edit masks a session-level failure is stated.
- Deletes: nothing.
- Issues: none.

**BT-03 [CP] The recorder and the plain-trace producer**
- Goal: `record_plan` builds the chains, runs `PRODUCERS`, finishes the tracks and stores the plan;
  `produce/trace.rs` reports one piece per solver geometry; `canonical()` works; ops exposes
  `take_blend_plans`.
- Files: `session/plan.rs`, `plan/produce/trace.rs`, `plan/canonical.rs`, `plan/read.rs`,
  `plan/check.rs` (invariants 1 and 2), `solidcore-ops/src/session.rs`; un-ignore the plan test in
  `tangent_rollover.rs`.
- Depends on: BT-01, BT-02.
- Acceptance: step 0's bar for the plain trace: on every `fillets` kernel case that builds with no
  rollover, crease or corner, the plan passes `check` and each piece's rails are the built rails;
  `split_plans_agree_with_the_unsplit_plan` passes on the control rows; no golden moves; the added
  cost is reported as a count (curve evaluations per recorded piece), not a time.
- Deletes: nothing.
- Issues: none.

### 4.5 Wave 1: measurement and tools

**BT-04 [OPEN] Typed errors through ops**
- Goal: a blend failure keeps its kernel kind and reason through `solidcore-ops`: no blend failure
  maps to a bare `Error::Status(1001)`. Every `BlendFailure`, `NoRoomReason`, `TraceFailure`,
  `SolverFailure` and corner failure reaches the caller as `Error::BlendFailed { .. }` or a typed
  refusal carrying the `ErrorKind` code, the operation and the site.
- Files: `solidcore-ops/src/error.rs`; the error-mapping functions of `solidcore-ops/src/blend.rs`
  listed in 4.2; `solidcore-ops/tests/failure_code.rs`; the match arms only in `crates/smlib/src/core/blend.rs`,
  `crates/kernel/src/blend.rs`, `crates/doc/src/eval.rs` (no wording change: a new variant shows
  today's text).
- Depends on: none.
- Acceptance: a test in `failure_code.rs` runs the 28 failing suite rows and asserts none returns
  `Error::Status(_)`; `session::take_failure_code()` gives a non-zero `kind` for each; no message a
  user sees changes (the engine's blend message tests pass unchanged).
- Deletes: the `Status(1001)` arms for blend errors in `typed`.
- Issues: none closed; makes the census (BT-36) exact.

**BT-05 [OPEN] Suite axes: section kind, end kind, support**
- Goal: the cross product of 3.1 "axes extension" as rows.
- Files: `solidcore-ops/tests/tangent_rollover.rs` (rows and, if needed, two more `Base`s).
- Depends on: BT-02.
- Acceptance: rows added with measured `today`; the description reports the hit rate per axis added
  (round on planes, then each axis). A flat rate under 10 % across the product is reported to the
  integration owner at once (it would mean the cells are already filled).
- Deletes: nothing. Issues: none.

**BT-06 [OPEN] The wrong `LBlock` body: which layer makes it**
- Goal: find which layer returns the closed, valid, wrong body of `LBlock-2strips-floor` (the
  application's `or_carried_on` fallback, ops, or the kernel's cliff trim) and pin it.
- Files: `solidcore-ops/tests/tangent_rollover.rs` (one test: the row at ops level and at session
  level, asserting which level returns the wrong volume); if the application layer makes it, one
  test in `crates/kernel/src/blend_wrong_way_tests.rs`.
- Depends on: BT-02.
- Acceptance: the description names the function and shows the call path; the tests pin today's
  behaviour as known-failing.
- Deletes: nothing. Issues: candidates in the "invalid or unexpected result" family (#20175).

**BT-07 [OPEN] The grep gate and the layer gate**
- Goal: invariants 5 and 7 as two checks with shrinking allow-lists, run by `cargo xtask ci`; and
  a third list of the corners still built by an old corner or not built at all (1.5).
- Files: new `xtask/blend-plan/consumers.txt`, `xtask/blend-plan/layer.txt`,
  `xtask/blend-plan/legacy-corners.txt`, the xtask module that reads them (follow
  `xtask/mesh-decisions/`), its registration.
- Depends on: BT-01.
- Acceptance: the lists are seeded with today's sites (file, function, pattern); the check fails on
  a new site and on a listed site that is gone; the description gives the counts. The layer gate's
  list includes ops' Roll-over sites (`Stopped::roll_overs`, `set_roll_over_pass`, `roll_over`).
  `legacy-corners.txt` holds one line per (`FilletCornerKind`, `SetbackDecline`) pair that still
  occurs and one per `Unbuilt` variant; it only shrinks.
- Deletes: nothing. Issues: none.

**BT-08 [OPEN] The border walker on planes and cylinders**
- Goal: `border_at`, `first_crossing`, `borders_of` in closed form for plane and cylinder faces with
  line and circle rails and edges.
- Files: `solidcore-kernel/src/query/border.rs`.
- Depends on: BT-01.
- Acceptance: unit tests in the file: each `Border` kind on a box, an L block, a cylinder with a
  seam, a split face (`same_surface: true`), an open sheet; `first_crossing` passes a seam and
  returns the exact point on the six suite bases; convexity classified at the place on an edge whose
  convexity changes; `bound == 0.0` on every case.
- Deletes: nothing. Issues: none.

**BT-09 [OPEN] The border walker on cones, spheres, tori and splines**
- Goal: the same three functions on every other face kind, by a bracketed root with a stored bound.
- Files: `solidcore-kernel/src/query/border.rs`.
- Depends on: BT-08.
- Acceptance: unit tests on a cone, a sphere with a pole inside the band, a torus, a B-spline face
  with a C0 knot line; `first_crossing` never extends a surface; the bound is at most the body's
  tolerance on every case.
- Deletes: nothing. Issues: none.

**BT-61 [CP] The corner contract: `CornerClass`, and what a `VertexRegion` carries**
- Goal: one sum type that every blended vertex gets exactly one value of, and a `VertexRegion`
  that carries it. Types only; no behaviour change. This amends BT-01's merged contract and must
  land before BT-16 fills its producer.
- Files: new `solidcore/crates/solidcore-kernel/src/blend/blend_corner/class.rs`; the kernel
  crate's `blend_corner.rs` (one `pub mod` line); `solidcore-blend/src/blend/plan/event.rs`
  (`VertexRegion`); `solidcore-kernel/src/error/blend/plan.rs` (`PlanDefect::RegionWithoutClass`).
  The users of `VertexRegion`, that line only: `session/plan.rs` (the fallback), `plan/canonical.rs`,
  `plan/track.rs` (tests); `blend_corner/rollover.rs` (`RollOverKind` becomes a re-export).
- The type:
  ```rust
  /// What is built at a blended vertex. Total: every blended vertex has exactly one.
  pub enum CornerClass {
      End(BlendEnd),                              // OnEndFace, Open, RunsOut, AtSmooth, Capped
      Join(JoinKind),                             // Plain, Closed, Cliff { rim, cliff }, TightCorner
      Turn { mode: BlendTurn, shape: TurnShape }, // TwoEdges, ThreeEdges, EndFaceBetween, Closed
      Ball(BallKind),                             // Sphere, Support
      Chamfer(ChamferKind),                       // Mitre, Facet, Patch
      Mixed,
      RollOver { first: u8, kind: RollOverKind },     // Ledge, Cusp; `first`: an index in `tracks`
      Setback { order: u8, fill: SetbackFillKind, why: SetbackWhy },
      /// Built by an old corner, uncertified. A list that only shrinks.
      Legacy { kind: FilletCornerKind, declined: Option<SetbackDecline> },
      /// Not built, with its name. Replaces "Corner Case Not Implemented".
      Unbuilt(Unbuilt),   // TwoBlendsOfFiveOrMore, PartlyBlended, KnifeEdgeBesideTwo,
                          // TwoEdgesNotSmooth, ClosedEdgeAmongFour, BlendedSheetEdge,
                          // MixedOfFourEdges, MixedRailsCross
  }
  pub enum SetbackFillKind { Convex, Saddle, CurvedG1, Open }
  pub enum SetbackWhy { Asked, G2, UnequalRadii, FourOrMore, MixedConvexity }
  pub enum SetbackDecline { /* one variant per declining exit of classify_setback, 13 */ }
  ```
  `VertexRegion { vertex, class: CornerClass, tracks: Vec<RegionArm>, footprint, faces: u8,
  free_edges: u8 }` with `RegionArm { track, end, handover: f64 }`: where each arriving track
  hands over to the region. `CornerClass::as_blend_corner()` keeps BT-01's signature and upstream
  #25510's `corner.turn` working.
- Depends on: BT-01.
- Acceptance: the workspace builds, wasm32 included; clippy clean; a unit test maps every
  `BlendCornerEvent` and every `FilletCornerKind` to a `CornerClass` and back through
  `as_blend_corner`; no golden moves.
- Deletes: nothing. Issues: none.

**BT-62 [OPEN] Corner rows of the split suite, and the kind probe**
- Goal: the predictions of 1.5 are measured. Each row's `today` is recorded at kernel and ops
  level, as BT-02 did.
- Files: `solidcore-ops/tests/tangent_rollover.rs` (the suite section; rows only).
- Rows (expected for each: equal to the unsplit body):
  - `corner-strip-setback-planar`: box corner, radii 4 / 4 / 3, one picked edge split 2 mm from
    the vertex. Predicted today: refused on room.
  - `corner-split-through-vertex`: box corner, three equal rounds, a coplanar split line through
    the vertex. Predicted today: the old 4x3 corner, not the Ball.
  - `corner-strip-setback-curved`: the D-prism case of `issue_2343_curved_setback.rs` with a strip
    edge on the top face inside the spring curve's reach. Predicted today: "a spring curve is not
    shown to stay on its face".
  - `corner-far-split-setback`: as the first row, with the split at the far third of the edge.
    Predicted today: builds, with a different setback (the room changed).
  - the probe: on the six recipes of `EXPERIMENT.md` item 1, record `kind`, `blend.event` and the
    edge counts of every corner vertex.
- Depends on: BT-02. The class assertions are added `#[ignore = "needs BT-16"]`.
- Acceptance: the pull request description holds the table: predicted against measured, per row and
  level; for the probe, the kind per vertex. A prediction that fails is reported to the integration
  owner the same day, because 1.5 rests on it.
- Deletes: nothing. Issues: none.

### 4.6 Wave 1: shadow producers

Common to BT-10 through BT-20: fill one file under `plan/produce/`; read the mechanism named in the
table of 2.6; **read-only** on every other file. Depends on BT-03. Acceptance for each: its named
existing tests gain an assertion on the recorded plan (through `FilletSession::plan()` at session
level or `take_blend_plans()` at ops level); the plan passes `check`; no golden moves. Deletes
nothing. Closes no issue.

| piece | file | existing tests that gain a plan assertion |
|---|---|---|
| **BT-10 [OPEN]** whole-length tangent rollover | `produce/rollover_whole.rs` | `tangent_rollover.rs`: `full_length_rollover_builds`, `full_length_convex_rollover_builds`, `a_chamfer_past_the_flat_rolls_onto_the_rim_s_round`: the piece's support is the face beyond and `across` holds one `Smooth` border |
| **BT-11 [OPEN]** partway rollover recovery | `produce/rollover_partway.rs` | `a_rim_round_partly_on_the_top_rolls_onto_the_foot_round_partway`: one `Switch { choice: Next }` at the crossing, two pieces on that side |
| **BT-12 [OPEN]** edge pipe | `produce/edge_pipe.rs` | `a_round_wider_than_a_step_rolls_on_the_step_s_sharp_rim`: `Support::EdgePipe` |
| **BT-13 [OPEN]** crease and continued face | `produce/crease.rs` | the overflow tests of `blend_overflow_first.rs`: `Support::Continued` with the rim's border |
| **BT-14 [OPEN]** carried face | `produce/carried_face.rs` | the `carried_faces` tests of `solidcore-ops/tests/blend.rs`: the borders a carried face stands for |
| **BT-15 [OPEN]** run-out | `produce/run_out.rs` | the run-out tests of `solidcore-ops/tests/blend.rs` (those that reach `blend_running_out`): an `End` whose `on` has more than one face |
| **BT-16 [OPEN]** vertex regions (the census; amended below) | `produce/vertex_region.rs` | `blend.rs` corner tests, one per `BlendCornerEvent` (Turn, Join, Ball, Setback, Mixed, Chamfer): a `VertexRegion` with that corner and every arriving track |
| **BT-17 [OPEN]** ends | `produce/end.rs` | one existing test per `BlendEnd` (OnEndFace, Open, RunsOut, AtSmooth, Capped): an `End` with that kind and its faces |
| **BT-18 [OPEN]** meets | `produce/meet.rs` | `blend_crossing.rs`; the two-bands control at r 15.00: a `Meet { contact: Touch }` |
| **BT-19 [OPEN]** seams | `produce/seam.rs` | `blend_seam_band.rs`; the seam rows of the suite: no event at a seam; where today a seam ends a piece, a recorded `SeamEndsPiece` defect and the count of them in the description |
| **BT-20 [OPEN]** fold, collapse, closes | `produce/fold_collapse.rs` | `blend_room.rs` refusals of irregular balls and collapsed offsets: a refusing `Fold` or `Collapse` with the judge's size as `first_size`; a closed rim: one `Closes` |

**BT-16, amended: the corner census.** Depends on BT-03 and BT-61. BT-16 records **every** blended
vertex: a corner with `blend: None` as `Legacy { kind, declined }` with the `classify_setback` exit
taken; the factory's seven "not implemented" and two `Unsupported` exits as refusing `Unbuilt`
regions. It emits one census line per run: the count by `CornerClass`. Acceptance adds: one test
per `FilletCornerKind` without a blend and one per `Unbuilt` variant (not only one per
`BlendCornerEvent`); the pull request description holds the census over every `fillets` kernel case
and every stand-in of BT-25 and BT-26, and the `check_brep` level 2 result of every body with a
`Legacy` N x N corner.

### 4.7 Wave 1: the issue corpus

Common to BT-21 through BT-35: follow 3.2 exactly. Files: only new files under
`solidcore/crates/solidcore/tests/kernel_cases/fillets/` and
`.../kernel_cases_known_failing/fillets/`, plus Rust tests appended to the family file 3.2 names.
Depends on: none (BT-04 makes the typed failure in the reason exact; a batch that lands before BT-04
writes the message text and BT-36 retags). Acceptance: a verdict for every issue of the batch; each
reproduced issue has a known-failing stand-in tagged with its bucket; `cargo test -p solidcore-record
--test kernel_cases_corpus` passes; the batch report is in the description. Deletes nothing.
Candidate issues: the batch's own, to be closed by the step that makes each stand-in pass.

| piece | family | issues |
|---|---|---|
| **BT-21 [OPEN]** | fit size, part 1 | #431 #3064 #4429 #7662 #9516 #10805 #10843 #10971 #11429 #12030 #12316 #13819 |
| **BT-22 [OPEN]** | fit size, part 2 | #14846 #15072 #15388 #16782 #20018 #20515 #21345 #22150 #23551 #23594 #24374 #24512, core#3298 core#3306 core#3426 |
| **BT-23 [OPEN]** | a round meets an earlier round, part 1 | #5067 #10846 #12979 #13757 #14073 #15487 #16936 #17221 #17991 #18653 |
| **BT-24 [OPEN]** | a round meets an earlier round, part 2 | #19788 #19949 #20175 #20176 #20516 #24200, core#3321 core#3328 core#3433 core#3435 |
| **BT-25 [OPEN]** | corners and vertices, part 1 | #5061 #12254 #12906 #12925 #13339 #13648 #13706 #15276 #15407 |
| **BT-26 [OPEN]** | corners and vertices, part 2 | #15641 #16948 #18424 #24318, core#3295 core#3314 core#3374 core#3456 |
| **BT-27 [OPEN]** | rail trim; a seam inside the round | #3462 #3982 #12127 #16404 #17224 #18376 #21939, core#3245 core#3311 core#3422 |
| **BT-28 [OPEN]** | creases and near-tangent edges | #4047 #4989 #12047 #14549 #17354 #20980 #22694, core#3293 |
| **BT-29 [OPEN]** | invalid results and checks, part 1 | #10293 #13670 #13682 #13696 #13700 #13748 #14807 #16657 #16822 #17390 |
| **BT-30 [OPEN]** | invalid results and checks, part 2 | #17437 #17875 #19075 #19184 #19189 #19475 #20532 #21795, core#3398 |
| **BT-31 [OPEN]** | speed (gate on counts of solves, sections and builds; never on time) | #2811 #8990 #9267 #11995 #13198 #13480 #13782 #16818 #18324 #21435 |
| **BT-32 [OPEN]** | small chamfers; chamfer distance types (controls for the chamfer distance work: must not change) | #13203 #15082 #2692 #4101 #5141 #19966 #19967 #20162 #24507, core#3420 core#3461 core#3429 |
| **BT-33 [OPEN]** | freeform faces (controls: bucket G; must not get worse) | #3779 #5535 #13253 #13515 #15326 #17015 #18294 #18859 #19187 #21547, core#3299 core#3303 core#3373 core#3408 |
| **BT-34 [OPEN]** | curved-on-curved edges; variable radius (controls) | #7720 #7859 #12843 #13406 #15133 #18506 #2375 #12376 #15482 #15600 #15657 #16446, core#3327 core#3333 |
| **BT-35 [OPEN]** | G2 rounds; shell after a fillet (controls) | #2708 #13383 #13730 #14427 #21178 #7559 #10422 #13628 #13765 #14775 #16352 #16457 #17130 #20446 #23618 #24642, core#3366 core#3438 |

Notes: #22150 and #24374 are worked on by another contributor's open pull request (#24737): write
the stand-ins, and do not touch that pull request or its tests. Issues already closed upstream
(#12316, #3462, #2692, #13670, #16657, #19475, #13406, #17130 among them) get a passing regression
case, not a known-failing one. #19967 has two cases with different causes (case 3: an end across a
sliver, bucket S; case 4: bands overlapping near free ends, bucket I): two stand-ins.

BT-25 and BT-26 also tag each stand-in with its `CornerClass` from the census (BT-16) and, for
`Legacy`, the `classify_setback` exit taken.

**BT-36 [OPEN] The reason census**
- Goal: one table of every corpus stand-in: issue, bucket, typed failure, "no path" (a refusal
  reason) or "the path's solve failed" (a solver failure at a crossing), and the step expected to
  fix it.
- Files: none in the tree but known-failing reasons retagged where BT-04 changed the typed failure.
  The table goes in the pull request description and on the pinned "START HERE" issue of the integration fork.
- Depends on: BT-04, BT-21 to BT-35.
- Acceptance: shares per bucket with counts; the share that is "the path's solve failed" on the
  simplest cell is reported (a high share means the partway recovery is buggy and BT-38 starts
  there); every step in 3.3 gets its close list from this table.
- Deletes: nothing. Issues: none.

### 4.8 Steps 1 and 2: the class becomes real

**BT-37 [CP] The track driver: support as a list (step 1)**
- Goal: `plan::build` decides each side's support before the trace by walking borders with
  `first_crossing` and `Policy`, any number of faces deep, for whole-length crossings on planes and
  cylinders; the solver is given that support; the result is recorded as pieces with `across`. From
  this piece on a plan error is the blend's error. This is the go / no-go piece (1.4).
- Files: `plan/build.rs`, `session/plan.rs`, `session.rs` (the call that replaces
  `roll_over_tangent_edges`'s decision), `session/tangent_rollover.rs` and
  `fillet_tangent_rollover.rs` (the decision moves out; the numerical parts stay),
  `fillet_solver/p1.rs` (`rolled_faces` filled from the plan).
- Depends on: BT-03, BT-08, BT-10.
- Acceptance: step 1's bar (3.3). No branch names a row's shape.
- Deletes: the "one face beyond" limit: the 17-section whole-length decision in
  `roll_over_tangent_edges` for plane and cylinder supports.
- Issues (candidates): the "wider than the flat face beside it" family of BT-21 and BT-22; #20175,
  #20176.

**BT-38 [CP] The switch in the trace (step 2)**
- Goal: the march (`c4_trace`) stops at a border root found on the current trimmed support
  (`first_crossing`, no extension) and continues on the support the policy picks; a partway `Switch`
  is an ordinary event; all face kinds the walker supports.
- Files: `fillet_solver/p4.rs`, `fillet_solver/p5/recovery.rs`, `fillet_solver/trace_reach.rs`,
  `session/trace_reach.rs`, `plan/build.rs`.
- Depends on: BT-37, BT-09, BT-11. Sequence after upstream #18618 (it changes `p4.rs`).
- Acceptance: step 2's bar for the `slant*` rows and the probe rows; the partway tests of
  `tangent_rollover.rs` pass unchanged; `setup_offset_extension` is not reached to find a border
  (asserted by a counter in a test).
- Deletes: the post-trace repair path of `Recovery` for crossings the trace now finds
  (`retraced_end`, `seed_from_solved_end`, `side_edge_across_rolled_edge` once nothing calls them).
- Issues (candidates): #20018, #15388, #22150, #24374, #24512.

**BT-39 [OPEN] Whole-length rollover is a `Switch` at `t = 0`**
- Goal: the whole-length case is the driver's general case with the crossing before the piece
  starts; `RolloverProof` and the pre-trace trigger go.
- Files: `session/tangent_rollover.rs`, `fillet_tangent_rollover.rs` (after BT-37 releases them),
  `plan/produce/rollover_whole.rs` (deleted).
- Depends on: BT-37, BT-10.
- Acceptance: every test of `tangent_rollover.rs` that passed still passes; goldens unchanged or
  blessed with justification.
- Deletes: `roll_over_tangent_edges`'s decision code, `RolloverProof`, `rolled_rails_on_their_faces`
  if nothing calls it.
- Issues: with BT-37.

**BT-40 [OPEN] The edge pipe through `SwitchChoice::Pipe`**
- Goal: the driver calls `edge_support::edge_support` when a concave blend's foot reaches a
  `Convex` border and the policy says `Pipe`, on open and closed edges alike.
- Files: `edge_support.rs`, `plan/build.rs` (its `Pipe` arm only), `plan/produce/edge_pipe.rs`
  (deleted).
- Depends on: BT-38, BT-12. Sequence with upstream #24737 (section 5.3).
- Acceptance: the two tests of `tangent_rollover.rs` ignored for #24374 pass and lose their
  `#[ignore]`; `a_round_wider_than_a_step_rolls_on_the_step_s_sharp_rim` unchanged.
- Deletes: `rolled_edges` as a decision input (the field goes in BT-58).
- Issues (candidates): #24374, #22150.

**BT-41 [OPEN] The continued face through `SwitchChoice::Continue`**
- Goal: the cliff overflow and the wall crease are `Support::Continued` pieces decided by the
  driver; `trim_at_creases` reads them from the plan.
- Files: `session/trim_at_creases.rs`, `session/cliff_overflow.rs`, `session/overflow_first.rs`,
  `plan/build.rs` (its `Continue` arm only), `plan/produce/crease.rs` (deleted).
- Depends on: BT-38, BT-13.
- Acceptance: `blend_overflow_first.rs` and the overflow kernel cases unchanged; a crease is found
  from the plan's `Continued` pieces only (grep gate entry removed).
- Deletes: the crease trim's own search for which rails overflow.
- Issues (candidates): the overflow part of BT-28's batch (#20980).

**BT-42 [OPEN] The carried face is deleted**
- Goal: what `carried_face` and the application's `or_carried_on` built with a slab and booleans is
  the driver's `Next` walk; the workaround goes in all three layers.
- Files: `solidcore-blend/src/blend/carried_face.rs` (deleted), `blend.rs` (its `pub mod` line),
  `solidcore-ops/src/blend.rs` (`carried_faces`, `carried_faces_ordered`, `carried_faces_impl`,
  `carried_face_indices`), `crates/kernel/src/blend.rs` (`or_carried_on`, `concave_overflow_round`,
  `blended_within`, `carried_on_round`, `over_body_alone`), `crates/smlib/src/core/blend.rs` (their
  callers), `plan/produce/carried_face.rs` (deleted).
- Depends on: BT-37, BT-14, BT-06.
- Acceptance: the `LBlock` rows give the closed form at the application level too (one test in
  `crates/kernel/src/blend_wrong_way_tests.rs`); the application tests that used the carried round
  pass through the kernel; layer gate entries removed.
- Deletes: everything listed.
- Issues (candidates): #20175, and the "boss foot wider than the flat beside it" reports of BT-21.

**BT-43 [OPEN] The run-out is deleted**
- Goal: a blend whose end crosses a narrow round, cove or sliver ends by an `End` across borders
  (BT-45), so the prism and boolean run-out goes.
- Files: `solidcore-blend/src/blend/run_out.rs` (deleted), `blend.rs` (mod line),
  `solidcore-ops/src/blend.rs` (`blend_running_out`, `blend_pieces`, `cut_running_out`,
  `fill_running_out`, `moved_faces_fill`, `prism_slab`, `slab_fill`, `offset_face_at`),
  `plan/produce/run_out.rs` (deleted).
- Depends on: BT-45, BT-15.
- Acceptance: the run-out tests of `solidcore-ops/tests/blend.rs` and the groove chamfer case pass
  with no boolean in the call (asserted by the traced operation list); layer gate entries removed.
- Deletes: everything listed.
- Issues (candidates): #19967 case 3; regression control for #12316.

**BT-44 [OPEN] `without_splits_at_picks` is deleted**
- Goal: ops stops removing split vertices from a copy of the body; the chain builder runs through
  them (2.4).
- Files: `solidcore-ops/src/blend.rs` (`without_splits_at_picks`, `splits_out_at`, their call).
- Depends on: BT-37, BT-46.
- Acceptance: the `across*` rows pass at both levels with equal plans; `Blended::dropped` keeps its
  meaning (its tests pass).
- Deletes: both functions.
- Issues: none directly.

### 4.9 Steps 3 to 5: consumers

**BT-45 [CP] Ends from events**
- Goal: an end is built from the track's `End` event: on one face, across a `Smooth` border onto a
  second face, on a sliver, on an earlier round's face. The end construction walks `on` and
  `across`; it does not assume one end face.
- Files: `blend_corner/end.rs`, `fillet_geom/p2.rs` (`calc_rail_int_edgeuse_with_solvers` and its
  callers), `plan/build.rs` (the end walk), `plan/produce/end.rs` (deleted).
- Depends on: BT-38, BT-17. Sequence after upstream #24295 (section 5.3).
- Acceptance: a passing case each for an End across two faces (the narrow end face that runs
  smoothly into a rising round), on a 0.017 mm sliver, and on an earlier round; `across-top*` rows
  pass; `refuse_end_short_of_its_face` no longer fires on the first of those.
- Deletes: `refuse_end_past_side_edge`'s sliver case, `end_refusal_past_side_edge` for borders the
  walk crosses.
- Issues (candidates): #3462's real fix, #19967 case 3, #12127, #17224.

**BT-46 [CP] The one corner classifier**
- Goal: `create_corner_vertices` and `vertices_make_topology` take the corner's class from the
  plan's `VertexRegion`, which counts real edges only: representation borders at or near the vertex
  do not change the class. One function decides it:
  `blend_corner::classify_region(k, b, vertex, arriving, real_edges, asks) -> Result<CornerClass>`
  runs the existing predicates in the existing order (End; Join / Turn / Mixed / RollOver; Chamfer;
  Ball; support Ball; Setback; `Legacy`; `Unbuilt`) as one exhaustive `match`, with no `_ =>`. The
  ladder in `FilletCorner::create` (`fillet_corner/p3.rs`) and the override cascade in `session.rs`
  become calls of it; `FilletCorner` is made from the class.
- Files: `session.rs` (`create_corner_vertices`, `vertices_make_topology`, the override cascade),
  `blend_corner.rs` (`classify`'s inputs, `classify_region`), `fillet_corner/p3.rs` (`create`),
  `blend_corner/{ball,chamfer,mixed,rollover,support_ball,swept,tight_corner}.rs` (call sites only),
  `plan/build.rs` (the region seeding), `plan/produce/vertex_region.rs` (deleted).
- Depends on: BT-37, BT-16, BT-61, BT-63. Coordinate with upstream #25510 (section 5.3): a Turn's
  mode is `VertexRegion.corner.turn` (through `CornerClass::as_blend_corner`).
- Acceptance: `corner-strip-*` rows pass; one suite row per corner kind with a split vertex 2 mm
  from the corner gives the unsplit result; `corner-split-through-vertex` passes; `create` no longer
  returns `Option`; "Corner Case Not Implemented" is unreachable and each former exit is a named
  refusal with its place; the census of BT-16 is unchanged by this piece on unsplit bodies; at every
  reader of `FilletCornerType` a note says whether it meant the masked type or the old kind; the
  patch builders are untouched; no golden moves.
- Deletes: the edge-count input of the dispatch; the ladder and the cascade as places that decide
  a class (`FilletCornerType` is retired in BT-58).
- Issues (candidates): #19788, #16948, #24318.

**BT-47 [CP] Trim and classification read pieces**
- Goal: `trim_solver_rails`, `classify_solver_rails` and the face builder walk
  `BlendTrack::rail(side)`; they stop reading `FilletEdgeType` and `FilletGeomType` to learn what a
  rail lies on.
- Files: `p3.rs` (those functions), `fillet_geom/p2.rs`, `session.rs` access impls they call.
- Depends on: BT-45.
- Acceptance: every `fillets` kernel case keeps its status; the grep gate's entries for these
  functions are removed; `refuse_corner_past_its_face` and `refuse_rollover_past_its_fit` are
  reached only from a plan refusal.
- Deletes: the `Err`-to-refusal conversions around trim and classify in `create_fillet_brep`.
- Issues: with BT-45.

**BT-48 [OPEN] First-event sizes**
- Goal: `plan::size` computes `Event::first_size` by a 1-D solve on the size for one event: closed
  form on plane, cylinder, cone, sphere and torus support pairs; a bracketed root on one shared
  evaluator elsewhere. Always "the first event as the size grows", never "the largest size". The
  meeting of two vertex regions along one track (setback room, overlapping setbacks) is a `Meet`
  and is sized here like any other.
- Files: `plan/size.rs`; `band_room.rs` is read, not edited.
- Depends on: BT-03 (it can start on shadow events); its bar needs BT-38.
- Acceptance: on every refusing suite row the size equals the closed form (the distance at which
  the foot first meets the real limit, not the nearest split); the probe rows meet invariant 4;
  unit tests in `plan/size.rs` for each closed form.
- Deletes: nothing yet (BT-49 and BT-55 delete the old sizes).
- Issues (candidates): #12030, the Z part of BT-21 and BT-22.

**BT-49 [OPEN] "Rail leaves its face" refusals come from the plan**
- Goal: `refuse_blends_larger_than_faces`, `refuse_face_consuming_blends`,
  `refuse_end_short_of_its_face`, `refuse_corner_past_its_face`, `refuse_rollover_past_its_fit` and
  `refuse_run_on_into_the_part` are replaced by `plan::refusal` on the first refusing event.
- Files: `plan/refusal.rs`, `p3.rs` (those six functions and their calls), `session/fit_size.rs`
  (`largest_size_on_its_faces`, `corner_leaves_face`, `end_short_of_its_face`,
  `rail_ends_cross_fit`).
- Depends on: BT-47, BT-48.
- Acceptance: `NoRoomReason::RailLeavesFace` always carries a size; `blend_room.rs` passes, with
  each changed size justified against its closed form; the count of builds per refusal is 1.
- Deletes: the six judges and the sampled fit functions listed.
- Issues (candidates): #16818, #20018's size, the Z bucket.

**BT-50 [OPEN] Band meetings are `Meet` events**
- Goal: the driver finds meetings of all rails on each shared face exactly (rail against rail on the
  face), per call; `refuse_overlapping_bands`, `geometry_bands_clear_other_rails`,
  `split_touching_rails` and the by-product lists (`bands_crossing_past_ends`,
  `bands_meeting_at_free_ends`, `run_ons_along_rails`) are replaced by queries on `Meet`. The
  meeting of two vertex regions along one track (setback room, overlapping setbacks) is a `Meet`
  too.
- Files: `plan/build.rs` (the meet pass), `session/touching_rails.rs`, `session.rs` (the band
  functions named), `session/fit_size.rs` (`bands_meet_at`), `plan/produce/meet.rs` (deleted).
- Depends on: BT-38, BT-18.
- Acceptance: the two-bands control holds exactly (15.00 builds, 15.01 refused naming 15); a rail
  lying within ten tolerances of another band's edge is a `Meet`, not a sample count;
  `blend_crossing.rs` passes.
- Deletes: the functions named; the 15-sample and 32-station band checks.
- Issues (candidates): #13757, #21345's class, the I bucket of BT-23 and BT-24.

**BT-51 [OPEN] Local-geometry judges write events**
- Goal: `refuse_irregular_balls`, `refuse_collapsed_offsets`, `refuse_balls_past_an_end`,
  `refuse_polygons_taken_whole` and `refuse_rails_below_resolution` keep their mathematics and
  report a `Fold`, `Collapse` or `End` event with `first_size`, so the refusal is made in one place
  (`plan::refusal`). `refuse_blends_cutting_the_part` and `refuse_blends_breaking_through` are left
  as they are (remote contacts are a non-goal).
- Files: `p3.rs` (those five functions), `session/ball_regular.rs`, `session/edge_refusals.rs`,
  `plan/produce/fold_collapse.rs` (deleted). Sequence after upstream #25697 (it changes
  `ball_regular.rs`).
- Depends on: BT-49, BT-20.
- Acceptance: the same refusals with the same sizes on `blend_room.rs` and `wr696_fit_sizes.rs`;
  the tight-corner fallback in `create_fillet_brep` (clear bridges, rerun `refuse_irregular_balls`)
  is gone.
- Deletes: that fallback; the judges' own error notes.
- Issues: none new.

**BT-52 [OPEN] The per-face arrangement**
- Goal: `plan::arrangement` projects every track onto each input face: rail stretches, region
  boundaries and the loops left. `complex_counts` reads `VertexRegion.faces` and `free_edges` (a
  Setback adds 2n faces; an open Setback leaves a declared open boundary), not "a region counts as
  one face".
- Files: `plan/arrangement.rs`.
- Depends on: BT-03, BT-18 (it can start on shadow plans).
- Acceptance: unit tests on the six suite bases and the corpus's I cases: loops close; a face taken
  whole has no loop; the result is equal for split and unsplit bodies in canonical form.
- Deletes: nothing. Issues: none.

**BT-53 [OPEN] The closure gate**
- Goal: `plan::closure` checks invariant 6 on the arrangement before any surface or B-rep edit, and
  turns an open loop or a failed count into a named refusal at the event nearest the gap. The count
  takes each region's `faces` and `free_edges` from `VertexRegion` (as BT-52), not one face per
  region.
- Files: `plan/closure.rs`, `plan/check.rs` (invariant 6), `session/plan.rs`
  (`creation_check_closure`'s body).
- Depends on: BT-52.
- Acceptance: the stand-ins that fail today with "Unable to Make Topology" or `trim_leaks` between
  vertex regions are refused before `build_fillet_faces` with a place; no case that builds today is
  refused (all `fillets` kernel cases keep their status).
- Deletes: nothing here (the stitch stays; it is now gated).
- Issues (candidates): #19788, #16948 where the corpus tags them I or S.

**BT-54 [CP] Stages; ops' cascade is one call**
- Goal: `plan::stage` orders tracks by their `Support::Blend` references; the session builds and
  merges stage by stage; `solidcore-ops`' `blend_impl_in` becomes one session run. No retry on an
  error. The Roll-over is `CornerClass::RollOver` with a stage edge from the first blend to the
  second (`Support::Blend`), so the kernel stops refusing what ops then builds.
- Files: `plan/stage.rs`, `session/plan.rs`, `session/finish.rs`, `solidcore-ops/src/blend.rs`
  (`blend_impl_in`, `crossing_in_turns`, `turned_over_in_turns`, `turned_over_second`,
  `sides_turned_over_in_turns`, `in_turns`, `full_round_in_turns`, `separated_end_passes`,
  `crossing_end_passes`, `overflow_first`, `chain_alone`, `roll_over`, `pass_or_refuse`,
  `Stopped::roll_overs`, `set_roll_over_pass`, the `Turn::Auto` to `Turn::Mitre` rerun).
- Depends on: BT-46, BT-50, BT-53.
- Acceptance: step 5's bar; the full round at half the plate's thickness and the crossing chamfer
  cases build in one call; a stage cycle is `PlanDefect::StageCycle`, refused.
- Deletes: every function listed that nothing calls afterwards, `Stopped::roll_overs` and
  `set_roll_over_pass` among them.
- Issues (candidates): #23551, #19967 case 4, #12979, the rest of BT-23 and BT-24.

**BT-55 [CP] The application's build search is deleted**
- Goal: the application shows the refusal's size from the kernel and never builds candidate sizes.
- Files: `crates/doc/src/eval.rs` (`with_largest_fit`), `crates/kernel/src/blend.rs`
  (`largest_that_fits`, `largest_that_fits_within`, `fillet_max_why`, `chamfer_max_why`),
  `crates/smlib/src/core/blend.rs`. No wording change.
- Depends on: BT-49. Sequence with upstream #25510, #25592 and #24737 (all touch these
  files; section 5.3).
- Acceptance: the engine's blend-fit tests pass with the kernel's size; the count of blend calls
  per refused feature evaluation is 1 (asserted by the traced operation list); the layer gate's list
  is empty.
- Deletes: everything listed.
- Issues (candidates): #16818 (the 202 s refusal), the slow-refusal reports of BT-31.

**BT-63 [OPEN] A setback is asked before the corners are classified**
- Goal: the corner's class depends on no request that arrives after classification. The second
  door (`AddSetBackVertex` + `SetSetBackDist` on the made corner) is folded into the first
  (`SetSetBackFill`) at every caller, so `set_back_marked_corners` no longer reclassifies.
- Files: `session.rs` (`set_back_marked_corners`, `set_corner_setback`),
  `solidcore-ops/src/blend.rs` (`corners`), `crates/smlib/src/core/blend.rs`, the goldens runner's
  blend caller (all in 4.2).
- Depends on: BT-61; the solidcore maintainer's answer on folding the two doors. Coordinate with
  upstream #25510 (it touches the same callers).
- Acceptance: `classify_setback` has one call site; `issue_2933_setback_from_the_filleted_vertex.rs`,
  `issue_2365_nxn_setback_corners.rs` and `fork_smlib125_open_setbacks.rs` keep their results; no
  golden moves.
- Deletes: the second call of `classify_setback` (in `set_back_marked_corners`) and the
  reconciliation around it.
- Issues: none.

**BT-64 [OPEN] The Setback reads the plan**
- Goal: the Setback's inputs are geometric. Room = the track's length from the vertex to the next
  real event, not the chord of one B-rep edge; the far claim comes from the next `VertexRegion`
  on that track; `n` and the tangency test count real edges only; the footprint beside curved
  faces is checked against real borders from the border walker. The handover of each arm is fixed
  before any piece is built, where the closed-form models allow it
  (`blend_setback::{model_rounds, fill_hole_probe, certified_scale}`); where they do not, the
  handover is marked provisional in the plan, not hidden.
- Files: `blend_corner/setback.rs` (`set_backs`, `overlap_largest`, `overlapping_setbacks`, the
  inputs of `classify_setback`, the two `face4::edges` loops), `blend_corner/piece.rs`,
  `blend_corner/on_face.rs`, `plan/build.rs` (region seeding: `handover`, `footprint`). These
  functions of `setback.rs` are hands-off (5.1) until this piece lands; the fill
  (`blend_setback/**`) stays safe to work on (5.4).
- Depends on: BT-46, BT-09 (the walker), BT-48, BT-50 (region against region on one track is a
  `Meet`).
- Acceptance: the four `corner-*setback*` rows of BT-62 pass at both levels; every test of
  `issue_2343_curved_setback.rs`, `issue_2365_nxn_setback_corners.rs`,
  `issue_2933_setback_from_the_filleted_vertex.rs`, `fork_smlib104_setback_corner.rs` and
  `fork_smlib125_open_setbacks.rs` keeps its result; no golden moves on unsplit bodies.
- Deletes: the per-edge room rule as a size (the default setback rule, 1.5 r and the contact-line
  minimum, stays).
- Issues (candidates): #24318, #13649's class; the Setback share of the four wrong bodies of
  `EXPERIMENT.md`.

### 4.10 Step 6 and close

**BT-56 [OPEN] Seams are not events (kernel side)**
- Goal: with the walker passing seams and the track parameter independent of them, the chain no
  longer needs to be taken off seams or seams turned out of the band.
- Files: `chain_seams.rs` (deleted), `seam_pieces.rs` (deleted), `blend.rs` (their mod lines),
  `plan/produce/seam.rs` (deleted). `SeamDomain` and `RailEndNames` in `fillet_solver/p1.rs` are
  left for BT-58.
- Depends on: BT-38, BT-09, BT-19.
- Acceptance: the seam rows stay equal; `blend_seam_band.rs` passes; a chamfer's added volume on
  the seam-placement case is the same at every placement; zero `SeamEndsPiece` defects on the
  corpus.
- Deletes: both modules.
- Issues (candidates): #16404, #18376, #21939, #17224 (with BT-45).

**BT-57 [CP] Seams (ops side)**
- Goal: ops stops turning and restoring seams around a blend.
- Files: `solidcore-ops/src/blend.rs` (`pass_turning_seams`, `seam_crossing`,
  `off_short_seam_pieces`, the seam-turn calls in `pass_on` and `blend_on_body`).
- Depends on: BT-56.
- Acceptance: `blend_seam_band.rs` passes; the bore-rim case keeps its bore face with no rollback
  pass.
- Deletes: the functions listed.
- Issues: with BT-56.

**BT-58 [CP] Legacy fields and shadow adapters are deleted**
- Goal: nothing of the old carriers is left. `FilletCornerType` is retired here, not earlier: 53
  uses in 17 files, about 12 decision sites in the solver and geometry files. `FilletCornerKind`
  stays as the selector of the old topology builders until `Legacy` is empty. Deleting
  `fillet_corner/**` is not this track's.
- Files: `fillet_solver/p1.rs` (`rolled_faces`, `rolled_edges`, `rollover_proof`, `RolledEdge`, and
  `SeamDomain` and `RailEndNames` where nothing reads them any more),
  `session.rs`, `p3.rs`, what is left of `session/tangent_rollover.rs` and
  `fillet_tangent_rollover.rs` beyond the numerical parts the driver calls, `plan/produce/` (the
  directory and `PRODUCERS`; `trace.rs` moves into `plan/build.rs`), `Rail::pseudo_edge`,
  `BlendPlan::defects`, `PlanDefect::NotRecorded`, `FilletCornerType` and its readers.
- Depends on: BT-39 to BT-44, BT-47, BT-49, BT-50, BT-51, BT-54, BT-55, BT-57.
- Acceptance: both gate lists are empty and the gates stay on; goldens unchanged by this piece.
- Deletes: everything listed.
- Issues: none.

**BT-59 [CP] `generic-blend.md` is amended**
- Goal: the design page says what the code now does: §2.1 defines the spine per track over a
  sequence of supports, not per "edge e between faces F1 and F2"; §3 gains the border table and the
  policy; §3.5 says a refusal is the plan's first refusing event with its size, not a judge run
  "before the construction it would make fail"; §6's status and open-work tables are brought up to
  date. No issue or pull request numbers in the page. §3.2: the two opening sentences say what is
  true (one class; `Legacy` and `Unbuilt` named); the table gains Mixed, the support Ball, the cliff
  and tight-corner Joins, and says what happens to the old 3x2 and 4x3 corners; the Setback row
  drops "every corner not named above" and "until the curved Setback is the default"; the Roll-over
  row is brought up to date; "No uncertified fill is ever returned" is scoped to the fill. §6: step
  4 and the open-work rows for the old corner hierarchy and the closed Turn agree with the code.
  The stale headers of `issue_2343_curved_setback.rs` and `issue_2365_nxn_setback_corners.rs` are
  fixed.
- Files: `solidcore/docs/generic-blend.md` and its figures; the header comments of
  `issue_2343_curved_setback.rs` and `issue_2365_nxn_setback_corners.rs`.
- Depends on: BT-38 for §2.1 and §3; BT-49 for §3.5. Each part rides in the upstream pull request
  that makes it true (section 6).
- Acceptance: the maintainers' sign-off on the text.
- Deletes: the superseded paragraphs. Issues: none.

**BT-60 [CP] Integration and the stack**
- Goal: the close list is confirmed by a repro of every candidate issue's stand-in on the branch;
  every case whose status changed has its render and gallery note; the upstream stack is cut
  (section 6).
- Files: none of its own.
- Depends on: all.
- Acceptance: for each upstream pull request: green alone on current upstream `main`; the list of
  issues it closes, each with its stand-in passing; goldens summary lines; pictures before and
  after.
- Deletes: this file and `xtask/blend-plan/*.txt` once both lists are empty and the gates are
  rewritten as plain "must be empty" checks.
- Issues: the confirmed list.

**BT-65 [OPEN] The `Legacy` list shrinks, one exit per pull request**
- Goal: an all-blended vertex that today falls to the old N x N patch becomes the Setback, only
  where the certified fill already exists, in the order the census gives. Each step is a default
  change with blessed goldens (`solidcore/AGENTS.md` §4b, no new `Kernel::fixes` field) and one
  line removed from `xtask/blend-plan/legacy-corners.txt`. A case that no longer builds is listed
  in the pull request with its typed refusal, as core#2933 did.
- Files: `blend_corner/setback.rs` (the predicate only, as `can_set_back(..) ->
  Result<SetbackVerdict, SetbackDecline>`), the gate file, goldens.
- Depends on: BT-46, BT-64, the census of BT-16, and the solidcore maintainer's go for each exit.
  Also settles the kernel / ops disagreement on a concave N x N setback (the kernel accepts one,
  ops refuses).
- Acceptance per exit: the census count of that `SetbackDecline` is 0; every case that changed has
  old and new values and pictures; `check_brep` level 2 passes on every changed body.
- Deletes: that exit; when the list is empty, `builds_setback`'s N x N arm.
- Issues (candidates): #14427 and whatever the census ties to an exit.
- Not in this piece: new fills. Those stay outside the track (1.5, 1.3).

### 4.11 Dependency table

| piece | depends on | piece | depends on |
|---|---|---|---|
| BT-01 | - | BT-37 | 03, 08, 10 |
| BT-02 | - | BT-38 | 37, 09, 11 |
| BT-03 | 01, 02 | BT-39 | 37, 10 |
| BT-04 | - | BT-40 | 38, 12 |
| BT-05 | 02 | BT-41 | 38, 13 |
| BT-06 | 02 | BT-42 | 37, 14, 06 |
| BT-07 | 01 | BT-43 | 45, 15 |
| BT-08 | 01 | BT-44 | 37, 46 |
| BT-09 | 08 | BT-45 | 38, 17 |
| BT-10 to BT-15, BT-17 to BT-20 | 03 | BT-46 | 37, 16, 61, 63 |
| BT-21 to BT-35 | - | BT-47 | 45 |
| BT-36 | 04, 21 to 35 | BT-48 | 03 (bar: 38) |
| BT-16 | 03, 61 | BT-49 | 47, 48 |
| BT-61 | 01 | BT-50 | 38, 18 |
| BT-62 | 02 | BT-51 | 49, 20 |
| BT-63 | 61 | BT-52 | 03, 18 |
| BT-64 | 46, 09, 48, 50 | BT-53 | 52 |
| BT-65 | 46, 64, 16 | BT-54 | 46, 50, 53 |
| | | BT-55 | 49 |
| | | BT-56 | 38, 09, 19 |
| | | BT-57 | 56 |
| | | BT-58 | 39 to 44, 47, 49, 50, 51, 54, 55, 57 |
| | | BT-59 | 38, 49 |
| | | BT-60 | all |

---------------------------------------------------------------------------------------------------

## 5. Hands-off list and safe-to-work list

For everyone working on `tangency-labs/solidcraft` outside this track, until the stack has landed.
The aim is that nobody fixes, one case at a time, something the rebuild deletes, and that nobody's
pull request is made unmergeable without warning.

### 5.1 Hands off: files and modules

Do not open new pull requests that change these (crash, hang and undefined-behaviour fixes from real
inputs are still welcome anywhere: say so in the title and keep them minimal).

- `solidcore/crates/solidcore-blend/src/blend/fillet_executive/**`: `session.rs`, `p3.rs`,
  `session/tangent_rollover.rs`, `session/touching_rails.rs`, `session/fit_size.rs`,
  `session/trim_at_creases.rs`, `session/cliff_overflow.rs`, `session/overflow_first.rs`,
  `session/trace_reach.rs`, `session/ball_regular.rs`, `session/edge_refusals.rs`,
  `session/finish.rs`
- `.../blend/fillet_solver/p1.rs`, `p4.rs`, `p5/recovery.rs`, `trace_reach.rs`
- `.../blend/fillet_geom/p1.rs`, `p2.rs`
- `.../blend/blend_corner.rs` (the classification), `.../blend/blend_corner/end.rs`
- `.../blend/blend_corner/setback.rs`: `set_backs`, `overlap_largest`, `overlapping_setbacks`, the
  inputs of `classify_setback` and the footprint loops (the fill, `blend_setback/**`, stays safe)
- `.../blend/fillet_corner/**` where it dispatches on `FilletCornerType`
- `.../blend/fillet_tangent_rollover.rs`, `edge_support.rs`, `carried_face.rs`, `run_out.rs`,
  `chain_seams.rs`, `seam_pieces.rs`, `band_room.rs`
- `.../blend/plan/**` and `solidcore/crates/solidcore-kernel/src/query/border.rs` (new)
- `solidcore/crates/solidcore-ops/src/blend.rs`, and the blend variants of
  `solidcore/crates/solidcore-ops/src/error.rs`
- `crates/kernel/src/blend.rs`, `crates/kernel/src/blend_smlib.rs`, `crates/smlib/src/core/blend.rs`,
  and in `crates/doc/src/eval.rs` the blend size search (`with_largest_fit`) and the blend refusal
  handling
- `solidcore/crates/solidcore-ops/tests/tangent_rollover.rs`

Also do not add, anywhere: a new ops turn or pass (`*_in_turns`), a run-out, a seam pre-turn, a
boolean workaround for a blend in the application, a new `refuse_*` judge, a new sampling constant
along an edge, or a retry of a blend on another construction. Not for one report either.

### 5.2 Hands off: issue groups

Do not claim or start fixes on these. Reproducing, triaging, labelling and asking the reporter for
detail are all still welcome. New reports in these groups get a stand-in case (3.2), not a fix.

| group | what it is | named issues among them |
|---|---|---|
| fit size: false "larger than the faces beside its edges allow", wrong or missing size | S and Z | #20018, #24512, #12030, #21345, #23551, #22150, #24374, #15388, and the rest of BT-21 and BT-22 |
| a round or chamfer meets an earlier round | S and I | #19788, #12979, #13757, #20175, #20176, and the rest of BT-23 and BT-24 |
| corners and vertices: "Unable to Make Topology", "Vertex / Edge Computation Failure", "meets a corner of this kind" where the corner's class is the problem | dispatch | #16948, #24318, #12254, #13339, and the rest of BT-25 and BT-26 |
| rail trim: "Unable to Trim Rail Curve", `trim_leaks`, an end on a narrow face | S | #3462's real fix, #3982, #12127, #19967 |
| a seam inside the round | P | #16404, #17224, #18376, #21939 |
| a band that crosses a sharp crease or runs past a rim | S | #20980 and the overflow reports of BT-28 |
| slow refusals and per-edge cost growth | Z and I | #16818, #2811 |
| "operation failed" / status 1001 on a fillet or chamfer with no reason | unknown until typed | wait for BT-04 and BT-36 |

### 5.3 Collisions with open pull requests (state on 2026-12-03)

| pull request | touches | collides with | sequencing |
|---|---|---|---|
| #24295 (open, ready): a rib's top round that reaches the ends of its side fillets | `blend_corner/end.rs`, `fillet_geom/p1.rs`, `fillet_geom/p2.rs`, ops `tests/blend.rs` | BT-45, BT-47 | Lands first. BT-45 starts from a main-sync that contains it. If it is still open when BT-45 is ready to start, the maintainers decide: merge it, or its commits are carried in BT-45 with credit. Its case is an acceptance case of BT-45 either way. |
| #24737 (open; issues #22150, #24374): a concave round rolled onto a sharp edge ends on the end faces; keep-edge fit | `session/tangent_rollover.rs`, `carried_face.rs`, `fillet_solver/p1.rs`, `p2.rs`, `blend_corner/end.rs`, ops `blend.rs`, ops `tests/tangent_rollover.rs`, `crates/kernel/src/blend.rs`, `crates/doc/src/eval.rs`, `generic-blend.md` | BT-02, BT-37, BT-39, BT-40, BT-42, BT-55 | The widest collision. Preferred: it lands before the stack's step-1 pull request; the daily sync brings it in, and its two ignored tests become BT-40's acceptance tests. Otherwise the maintainers ask its author to hold it and BT-40 takes its cases, with credit. No track piece edits its branch. |
| #25510 (draft): later corner fillets keep earlier turn choices across reblends | `crates/doc/src/eval.rs`, `crates/kernel/src/blend_corner.rs`, `blend_smlib.rs`, `crates/smlib`, `blend_corner/rollover.rs`, `session.rs`, `finish/separate_ends.rs`, ops `blend.rs` | BT-46, BT-54, BT-55 | Stays a draft until the corner-dispatch pull request has landed, then rebases onto `VertexRegion.corner.turn`, which is where a kept turn choice lives. The integration owner tells its author before BT-46 starts. |
| #24048 (closed draft) and #23930 (merged): seam and pit-rim rounds | `seam_pieces.rs`, `seam_turn.rs`, ops `blend.rs` | none any more | #23930's seam handling is on the baseline: BT-19 records it and BT-56 retires it. Its case is a seam control. |
| #25592 (open) and #22058 (draft): the chamfer distance work (distances along a curved face; setbacks held) | `session/two_offsets.rs`, `session.rs`, `p3.rs`, `fillet_geom/p1.rs` to `p3.rs`, `fillet_corner/**`, `crates/kernel/src/blend.rs`, `crates/doc/src/eval.rs` | by file only: BT-45 to BT-47, BT-55 | A different topic (the chamfer's definition is a non-goal here) and not on hold. They overlap in files, so they merge through the normal queue and reach the branch by the daily sync; the integration owner resolves the conflicts there. |
| #25697 (open): a cross-hole round past the thin wall refused with a size | `session/ball_regular.rs` | BT-51 | Lands before BT-51 starts. |
| #18618 (open): the trace past a cone's seam matches its end point | `fillet_solver/p4.rs`, goldens | BT-38 | Lands before BT-38 starts. |

### 5.4 Safe to work on

Normal fixes continue here, with the usual claim. None of it is touched by the track except by the
daily sync.

- Section and surface generation: `solidcore-kernel/src/blend/fillet_section/**`, its certificate,
  the exact classes (`fillet_exact/**`), `surface/procedural_blend/**`, `fillet_standard_solver/**`,
  `fillet_custom_solver.rs`. Freeform faces, variable radius, G2 rounds, curved-on-curved edges.
- Corner patch constructions, inside the builders: `blend_corner/ball.rs`, `setback.rs` (not the
  functions 5.1 names), `mixed.rs`,
  `swept.rs`, `chamfer.rs`, `support_ball.rs`, `tight_corner.rs`, `blend_setback/**` (not the
  classification, not `end.rs`).
- The chamfer's distance definition (`chamfer_side.rs`, `procedural_blend/chamfer.rs`): #19966,
  #20162 and the pull requests that hold them.
- Shell, offset and thicken (`solidcore-offset/**`), including shell after a fillet.
- Fillet removal, Delete Face, defeaturing (`fillet_removal/**`, `feature_executive/**`,
  `identify_fillet.rs`).
- Weld beads and the foot blend (`weld_bead.rs`, `foot_blend/**`).
- The intersector, booleans, healing, tolerances of built results, STEP import.
- Everything in the application that is not the blend adapter: sketch, sheet metal, selection, UI,
  messages, translations, previews.
- Tests and stand-in cases for any fillet or chamfer report, in the existing area files.
- Crash, hang and nondeterminism fixes from real inputs, anywhere.

---------------------------------------------------------------------------------------------------

## 6. Merge order and the daily main-sync

### 6.1 The upstream stack

The integration branch is not merged upstream as one change. The integration owner cuts it into a
stack of pull requests against `tangency-labs/solidcraft` `main`, each one topic, each green alone
on the pull request below it, each deleting what it replaces, each with its claim, its "repro on
main `<sha>`: fails" lines for the cases it fixes, its goldens summary, and pictures before and after
for every case whose result changes. A pull request with a result change carries the closing
keywords for the issues whose stand-ins it makes pass, and for no others.

| # | upstream pull request | pieces | behaviour change | closes (candidates, confirmed by BT-60) |
|---|---|---|---|---|
| U1 | Typed blend errors through ops | BT-04 | none visible; errors keep their kind | none |
| U2 | Split-invariance suite, as known-failing rows | BT-02, BT-05, BT-06, BT-62 | tests only | none |
| U3 | Issue stand-ins for the fillet and chamfer backlog (one pull request per family batch, so several small ones) | BT-21 to BT-35 | tests only | none |
| U4 | The blend plan: types, border walker, recorder (observation only) | BT-01, BT-61, BT-03, BT-07, BT-08, BT-09 | none; no golden moves | none |
| U5 | The plan records every existing support mechanism | BT-10 to BT-20 | none | none |
| U6 | Step 1: a support is a sequence of faces | BT-37, BT-39, BT-42 | yes | the "wider than the face beside it" family; #20175, #20176 |
| U7 | Step 2: a rail changes support partway, in the trace | BT-38, BT-40, BT-41, BT-59 (§2.1, §3) | yes | #20018, #15388, #22150, #24374, #24512 |
| U8 | Step 3a: ends from events | BT-45, BT-47, BT-43 | yes | #3462's real fix, #19967 case 3, #12127 |
| U9 | Step 3b: corner dispatch from vertex regions | BT-63, BT-46, BT-64, BT-44 | yes | #19788, #16948, #24318 |
| U10 | Step 4a: refusals name the first event's size | BT-48, BT-49, BT-51, BT-59 (§3.5) | yes | #12030, the Z bucket |
| U11 | Step 4b: the application no longer searches sizes by building | BT-55 | faster refusals; same wording | #16818 |
| U12 | Step 5a: band meetings, the face arrangement and the closure gate | BT-50, BT-52, BT-53 | yes | #13757 |
| U13 | Step 5b: stages; one blend call is one session | BT-54 | yes | #23551, #19967 case 4, #12979 |
| U14 | Step 6: seams are not events | BT-56, BT-57 | yes | #16404, #17224, #18376, #21939 |
| U15 | The old carriers are deleted | BT-58, BT-59 (§6 status) | none | none |
| U16 | The `Legacy` corner list shrinks (one pull request per exit, each with the maintainer's go) | BT-65 | yes, per exit | as the census ties them |

Rules for the stack:
- U1, U2 and U3 are independent of everything and go first, in parallel. They are useful even if the
  go / no-go gate says stop.
- U4 and U5 change no result. They may wait for the gate (U6 passing on the branch) so that an
  unused class is never landed upstream.
- From U6 on the order is fixed. Each is opened as a draft on the one below it as soon as the one
  below is in review; once a lower one is queued, the upper ones are brought up to date by merging
  `main` in, not by rebasing.
- A stack pull request is cut by paths and squashed onto the merge base
  (`git reset --soft $(git merge-base HEAD upstream/main)` on a copy of the branch at the right
  step), not by cherry-picking piece commits, so that each is one reviewable change. Its description
  credits every piece's author.
- If a step's bar (3.3) does not hold on the branch, its pull request is not opened and the ones
  above it wait.

### 6.2 The daily main-sync

Once a day, at 06:00 UTC, the integration owner and nobody else:

1. `git fetch upstream` and merges `upstream/main` into `blend-track` with a merge commit. Never a
   rebase and never a force-push: `blend-track` is a shared branch.
2. Resolves conflicts. A conflict in a file of 4.2 is resolved by the integration owner with the
   piece that currently holds the file; a conflict inside `blend/plan/**` cannot come from upstream.
3. Re-runs the suite on the merge:
   - `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo check -p solidcore --target wasm32-unknown-unknown`
   - `cargo test -p solidcore-ops --test ops` (the split suite is in it)
   - `cargo test --release -p solidcore-ops --test kernel_cases -- --ignored`
   - `cargo test -p solidcore-record --test kernel_cases_corpus`
   - the goldens of every blend unit (`cargo run --profile goldens -p goldens -- --unit <id>
     --goldens` for each `blend.*` unit)
   - `cargo xtask ci`
4. Posts on the pinned "START HERE" issue of the integration fork: the upstream sha merged, the resulting branch sha, which
   suite rows and kernel cases changed status because of upstream, and which pull requests of 5.3
   arrived.
5. If the sync is red, it is fixed before any piece is merged that day. Nothing else merges onto a
   red branch.

For piece branches:
- Never merge `upstream/main` into a piece branch yourself. After the sync post, merge
  `blend-track` into your branch before your next push.
- A piece is merged into `blend-track` only if it is up to date with that day's sync and its
  verification (4.1 step 5) ran on that state.
- When upstream changes a file your piece lists, the sync post says so; re-read the change before
  you continue. A fix that landed upstream for one case in a mechanism your piece replaces becomes
  an acceptance case of your piece: its test must still pass when the mechanism is gone.

Every day's sync also re-measures the split suite's `today` columns. A row that upstream fixed is
flipped in the sync merge itself, with the upstream pull request named in the commit message.
