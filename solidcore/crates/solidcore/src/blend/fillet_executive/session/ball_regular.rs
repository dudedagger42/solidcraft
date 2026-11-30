//! The rolling ball's local regularity along a blend (the blend design's §6): each face
//! encloses the ball, and every point of its section is progressive; where it is not,
//! the radius that works.
//!
//! Upstream: not in SMLib at the pinned commit. SolidCraft's fork (tangency-labs/smlib#79,
//! merged at 5e8c9c1) adds `SmBallStation` and `SmFilletSolver::JudgeBallAt` /
//! `BallIsRegular` (`SmFilletSolver.cpp`, `SmFilletSolver.h`) and the virtuals
//! `GetBallLaw`, `SetBallRadius` and `RollsABall` (`SmFilletStandardSolver.h/.cpp`) in
//! commits 410dfe1, 20ba5a9, 8c40818 and a34b5e8 (the last deletes the transversality check
//! 410dfe1 added, so it has no port).
//!
//! | Rust                       | Upstream (fork)                                   |
//! |----------------------------|---------------------------------------------------|
//! | [`BallStation`]            | `SmBallStation`                                   |
//! | [`BallCheck`]              | `SmBallStation::SM_BS_*`                          |
//! | [`judge_ball_at`]          | `SmFilletSolver::JudgeBallAt`                     |
//! | [`ball_is_regular`]        | `SmFilletSolver::BallIsRegular`                   |
//! | [`ball_law`]               | `GetBallLaw` (base, `SmConstantRadiusFS`, `SmVariableRadiusFS`) |
//! | [`set_ball_radius`]        | `SetBallRadius` (base, `SmConstantRadiusFS`)      |
//! | [`rolls_a_ball`]           | `RollsABall` (base, `SmConstantRadiusFS`, `SmVariableRadiusFS`) |
//! | `face_jet_at` (private)    | `sm_FaceJetAt`                                    |
//! | `largest_curvature_toward_ball` (private) | `sm_LargestCurvatureTowardBall`    |
//! | `solve4` (private)         | `sm_Solve4`                                       |
//! | `ball_section_at` (private) | `sm_BallSectionAt`                               |
//! | `solve_section` (private)  | none (`sm_BallSectionAt`'s solves, wrapping a closed base's seam) |
//! | `regular_at` (private)     | `sm_RegularAt`                                    |
//! | `climb_up` (crate)         | none (solidcore#3459: the fork halves down from the asked radius) |
//! | `limit_up` (private)       | none (solidcore#3459, `climb_up` for the ball's regularity) |
//! | `local_least` (private)    | none (solidcore#3459: the fork refines about each margin's least section) |
//!
//! Deviations: the solver's virtuals are a match on the session's concrete solver
//! (`SmConstantRadiusAssistedFS` and `SmSurfaceSurfaceFS` inherit `SmConstantRadiusFS`'s;
//! `SmConstantDistanceFS` the base's). A variable-radius solver always holds its law in
//! the port, so it always rolls a ball (the fork's `m_rLaw != NULL`). The fork's
//! `EvaluatePoint` on the solver's offset keeps an extension it makes (a `const` cast);
//! the port's [`OffsetSurface::evaluate_point_extending`] keeps it the same way, so the
//! acting surface `GetExtendedBaseSurface` names is the fork's. A constant ball's radius that
//! works is not the fork's (solidcore#3459, [`ball_is_regular`]): the first radius going up
//! from 0 that fails on the continued section, least along the edge, where the fork halves
//! down from the asked radius about the stations that fail at it. Every loop is bounded by
//! fixed counts (32 steps, 16 steps up, 40 bisections, 80 golden-section steps, 24 steps
//! out); there is no recursion.

// the fork's NaN-safe tests (`!(a > b)`) are kept as written
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use crate::blend::fillet_executive::session::SolverObject;
use crate::blend::fillet_solver::p1::{
    FilletSolver, FilletSolverOps, FilletSurfaceGeneratorType, SeamDomain,
};
use crate::curve::curve::Curve;
use crate::error::blend::{BlendFailure, SolverFailure};
use crate::error::{EntityRef, Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::extent2d::Extent2d;
use crate::geom::vector2d::Point2;
use crate::intersect::surface_intersector::p1::{SrfIndex, TsectPnt};
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{Point3, Vec3, BIG_DOUBLE, EFF_ZERO};
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::nurbs::knots::Side;
use crate::surface::offset_surface::OffsetSurface;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::{edge, Brep};

const OP: &str = "blend::fillet_executive::session::ball_regular";

/// The caller's solver without an offset surface it reads
/// ([`SolverFailure::OffsetSurfaceMissing`]): the solver is the caller's, passed in through
/// the public entry points, so its state is the caller's input. Status
/// `SM_ERR_NULL_POINTER`, the fork's `NER`, as the phrase cause it replaces had.
fn offset_surface_missing() -> SolidError {
    Failure::new(
        OP,
        BlendFailure::Solver(SolverFailure::OffsetSurfaceMissing),
    )
    .with_status(SM_ERR_NULL_POINTER)
    .into_error()
}

/// A reviewed defect: [`judge_ball_at`] reads an offset surface of the solver after checking
/// both are there, and nothing between removes one (status `SM_ERR_NULL_POINTER`, the fork's
/// `NER`, as the phrase cause it replaces had).
fn surfaces_checked() -> SolidError {
    Failure::new(
        OP,
        BlendFailure::Defect {
            why: "both offset surfaces of the solver are checked present before the station reads one, and setting its offsets removes none",
        },
    )
    .with_status(SM_ERR_NULL_POINTER)
    .into_error()
}

/// `lSteps`: the sections along the edge.
const STEPS: usize = 32;

/// `lBisections`: the bisection (and half the golden-section) steps.
const BISECTIONS: usize = 40;

/// `smos_Max` of two doubles.
fn smos_max(a: f64, b: f64) -> f64 {
    if a > b {
        a
    } else {
        b
    }
}

/// `smos_Min` of two doubles.
fn smos_min(a: f64, b: f64) -> f64 {
    if a < b {
        a
    } else {
        b
    }
}

/// The first check of a station that fails (`SmBallStation::SM_BS_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BallCheck {
    /// `SM_BS_UNJUDGED`: not judged (a pole, a section not found, contacts that meet).
    #[default]
    Unjudged,
    /// `SM_BS_REGULAR`: every check passes.
    Regular,
    /// `SM_BS_NOT_ENCLOSED`: a face curves tighter than the ball (`1 - r k < 0`).
    NotEnclosed,
    /// `SM_BS_REGRESSIVE`: a point of the section is not progressive (`f_tt <= 0`).
    Regressive,
    /// Not the fork's (#16768): no section of the ball is found at any station along the
    /// edge, and one of its faces is as wide as the ball by its definition, its offset by the
    /// ball collapsed
    /// ([`ball_as_wide_as_a_face_along_the_edge`](crate::blend::fillet_exact::ball_as_wide_as_a_face_along_the_edge)).
    Collapsed,
    /// Not the fork's (#16768): as [`BallCheck::Collapsed`], but sections of the ball are
    /// found at some stations, none of them judged (a singular face jet, contacts that meet):
    /// the face's offset collapses all the same, by its definition.
    CollapsedUnjudged,
}

/// `SmBallStation`: the rolling ball's local regularity at a station of a blend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallStation {
    /// `m_lCheck`: the first check that fails, or [`BallCheck::Regular`].
    pub check: BallCheck,
    /// `m_dRadius`: the ball's radius there.
    pub radius: f64,
    /// `m_dEnclosed`: the least over the two faces of `1 - r k` (`BIG_DOUBLE`: not judged).
    pub enclosed: f64,
    /// `m_dProgress`: the least of `f_tt / |c'|^2` over the section's points.
    pub progress: f64,
    /// `m_dWorks`: the radius that works.
    pub works: f64,
    /// `m_dFits`: the least over the faces of `1 / k`.
    pub fits: f64,
    /// `m_bLaw`: the radius follows a law along the edge.
    pub law: bool,
    /// `m_bBall`: one ball rolls on both faces (`false`: unequal offsets, check 1 only).
    pub ball: bool,
}

impl Default for BallStation {
    fn default() -> Self {
        Self {
            check: BallCheck::Unjudged,
            radius: 0.0,
            enclosed: BIG_DOUBLE,
            progress: BIG_DOUBLE,
            works: 0.0,
            fits: BIG_DOUBLE,
            law: false,
            ball: true,
        }
    }
}

/// `GetBallLaw`'s outputs: whether one ball rolls on both faces, whether its radius
/// follows a law along the edge, `r, r', r''` and, on the edge, `C, C', C'', C'''`.
#[derive(Debug, Clone, Copy)]
pub struct BallLaw {
    /// `rbBall`.
    pub ball: bool,
    /// `rbOnEdge`.
    pub on_edge: bool,
    /// `adR`.
    pub r: [f64; 3],
    /// `asC`.
    pub c: [Vec3; 4],
}

/// The solver's base (`SmFilletSolver`) of a session solver.
pub(crate) fn ops_of(solver: &mut SolverObject) -> &mut dyn FilletSolverOps {
    match solver {
        SolverObject::ConstantRadius(s) => s.as_mut(),
        SolverObject::VariableRadius(s) => s.as_mut(),
        SolverObject::ConstantDistance(s) => s.as_mut(),
        SolverObject::SurfaceSurface(s) => s.as_mut(),
    }
}

/// `m_dFilletRadii` of a solver of `SmConstantRadiusFS`'s class.
fn constant_radii(solver: &SolverObject) -> Option<[f64; 2]> {
    match solver {
        SolverObject::ConstantRadius(s) => Some(s.fillet_radii),
        SolverObject::SurfaceSurface(s) => Some(s.base.fillet_radii),
        SolverObject::VariableRadius(_) | SolverObject::ConstantDistance(_) => None,
    }
}

/// `RollsABall(rbOnEdge)`: `(rolls, on_edge)`. `SmConstantRadiusFS`: one ball when both
/// radii are equal and positive; `SmVariableRadiusFS`: its law's ball, on the edge; the
/// base: none.
#[must_use]
pub fn rolls_a_ball(solver: &SolverObject) -> (bool, bool) {
    if let Some([r0, r1]) = constant_radii(solver) {
        return (r0 > 0.0 && (r1 - r0).abs() <= EFF_ZERO * (1.0 + r0), false);
    }
    match solver {
        SolverObject::VariableRadius(_) => (true, true),
        _ => (false, false),
    }
}

/// `GetBallLaw(crPnt, ...)`: the ball the solver rolls at `pnt`.
///
/// # Errors
///
/// Those of the law's and the base curve's evaluations.
pub fn ball_law(k: &Kernel, solver: &mut SolverObject, pnt: &TsectPnt) -> Result<BallLaw> {
    let mut law = BallLaw {
        ball: false,
        on_edge: false,
        r: [0.0; 3],
        c: [Vec3::UNDEF; 4],
    };
    if let Some([r0, r1]) = constant_radii(solver) {
        // SmConstantRadiusFS::GetBallLaw
        let d_r = r0;
        law.on_edge = false;
        law.ball = d_r > 0.0 && (r1 - d_r).abs() <= EFF_ZERO * (1.0 + d_r);
        law.r = [d_r, 0.0, 0.0];
        return Ok(law);
    }
    if let SolverObject::VariableRadius(vr) = solver {
        // SmVariableRadiusFS::GetBallLaw
        let t = pnt.user_doubles.first().copied().unwrap_or(0.0);
        law.r = vr.law.evaluate(t, &vr.law_interval, vr.law_orientation)?;
        let c = vr.curve_based.evaluate_base_curve(k, t, 3)?;
        for (dst, src) in law.c.iter_mut().zip(c) {
            *dst = src;
        }
        law.ball = true;
        law.on_edge = true;
    }
    Ok(law)
}

/// `SetBallRadius(dRadius)`: a constant ball's radius set to `radius` (both faces'
/// offsets); `false` where the solver has no constant ball.
///
/// # Errors
///
/// A missing offset surface ([`SolverFailure::OffsetSurfaceMissing`], status
/// `SM_ERR_NULL_POINTER`; the fork dereferences it).
pub fn set_ball_radius(solver: &mut SolverObject, radius: f64) -> Result<bool> {
    let (radii, base): (&mut [f64; 2], &mut FilletSolver) = match solver {
        SolverObject::ConstantRadius(s) => (&mut s.fillet_radii, &mut s.solver),
        SolverObject::SurfaceSurface(s) => (&mut s.base.fillet_radii, &mut s.base.solver),
        SolverObject::VariableRadius(_) | SolverObject::ConstantDistance(_) => return Ok(false),
    };
    *radii = [radius, radius];
    let orientations = base.orientations;
    for (rail, orientation) in orientations.into_iter().enumerate() {
        let slot = base.surface_mut(rail)?.ok_or_else(offset_surface_missing)?;
        slot.surface.set_offset_distance(radius * orientation);
    }
    Ok(true)
}

/// A face's surface, its normal's derivatives and its fundamental forms at a contact
/// (`sm_FaceJet`), the normal toward the ball.
#[derive(Debug, Clone, Copy)]
struct FaceJet {
    s: Vec3,
    su: Vec3,
    sv: Vec3,
    suu: Vec3,
    suv: Vec3,
    svv: Vec3,
    n: Vec3,
    nu: Vec3,
    nv: Vec3,
    nuu: Vec3,
    nuv: Vec3,
    nvv: Vec3,
    e: f64,
    f: f64,
    g: f64,
    l: f64,
    m: f64,
    nn: f64,
    /// The jet of an edge support: its base is singular across the fan, so the curvature
    /// toward the centre is the curve's ([`edge_curvature_toward_ball`]).
    edge: bool,
}

/// `D[i][j]` of an evaluation, `Vec3::UNDEF` where it is missing.
fn d_at(d: &[Vec<Vec3>], i: usize, j: usize) -> Vec3 {
    d.get(i)
        .and_then(|row| row.get(j))
        .copied()
        .unwrap_or(Vec3::UNDEF)
}

/// `sm_FaceJetAt`: the face's jet at `uv` with its normal toward `centre`; `None` at a
/// pole (`Su x Sv = 0`).
fn face_jet_at(k: &Kernel, surface: &Surface, uv: Point2, centre: Vec3) -> Result<Option<FaceJet>> {
    // Evaluate with three derivatives each way, upper half
    let flags = EvaluateFlags {
        u_side: Side::Left,
        v_side: Side::Left,
        only_upper_half: true,
        non_zero_tangents: false,
    };
    let d = surface.evaluate(k, uv, 3, 3, flags)?;
    let s = d_at(&d, 0, 0);
    let sv = d_at(&d, 0, 1);
    let svv = d_at(&d, 0, 2);
    let su = d_at(&d, 1, 0);
    let suv = d_at(&d, 1, 1);
    let suu = d_at(&d, 2, 0);
    let s_vvv = d_at(&d, 0, 3);
    let s_uvv = d_at(&d, 1, 2);
    let s_uuv = d_at(&d, 2, 1);
    let s_uuu = d_at(&d, 3, 0);

    let m = su.cross(sv);
    let dl = m.length();
    if !(dl > EFF_ZERO * su.length() * sv.length()) || !(dl > 0.0) {
        return Ok(None);
    }
    let mu = suu.cross(sv) + su.cross(suv);
    let mv = suv.cross(sv) + su.cross(svv);
    let muu = s_uuu.cross(sv) + 2.0 * suu.cross(suv) + su.cross(s_uuv);
    let muv = s_uuv.cross(sv) + suu.cross(svv) + su.cross(s_uvv);
    let mvv = s_uvv.cross(sv) + 2.0 * suv.cross(svv) + su.cross(s_vvv);

    let n = m / dl;
    let dlu = n.dot(mu);
    let dlv = n.dot(mv);
    let nu = (mu - n * dlu) / dl;
    let nv = (mv - n * dlv) / dl;
    let dluu = nu.dot(mu) + n.dot(muu);
    let dluv = nv.dot(mu) + n.dot(muv);
    let dlvv = nv.dot(mv) + n.dot(mvv);
    let nuu = (muu - nu * (2.0 * dlu) - n * dluu) / dl;
    let nuv = (muv - nu * dlv - nv * dlu - n * dluv) / dl;
    let nvv = (mvv - nv * (2.0 * dlv) - n * dlvv) / dl;

    let side = if n.dot(centre - s) < 0.0 { -1.0 } else { 1.0 };
    let n = n * side;
    Ok(Some(FaceJet {
        s,
        su,
        sv,
        suu,
        suv,
        svv,
        n,
        nu: nu * side,
        nv: nv * side,
        nuu: nuu * side,
        nuv: nuv * side,
        nvv: nvv * side,
        e: su.dot(su),
        f: su.dot(sv),
        g: sv.dot(sv),
        l: suu.dot(n),
        m: suv.dot(n),
        nn: svv.dot(n),
        edge: false,
    }))
}

/// The jet of `surface` at `uv` for the ball `centre`: [`face_jet_at`], or for an edge support
/// (`onto_edge`: an offset over a base singular across the fan, so no jet at its pole) the pipe's
/// jet moved in onto the edge. The pipe's point at `uv` is the centre, so its normal points from
/// the edge to the centre whatever the offset's sign.
fn support_jet(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    centre: Vec3,
    onto_edge: bool,
) -> Result<Option<FaceJet>> {
    let crate::surface::surface::SurfaceKind::OffsetSurface(off) = surface.kind() else {
        return face_jet_at(k, surface, uv, centre);
    };
    if !onto_edge {
        return face_jet_at(k, surface, uv, centre);
    }
    let foot = surface.evaluate_point(k, uv)?;
    let Some(p) = face_jet_at(k, off.base_surface(), uv, centre * 2.0 - foot)? else {
        return Ok(None);
    };
    let d = off.offset_distance().abs();
    let su = p.su - p.nu * d;
    let sv = p.sv - p.nv * d;
    let suu = p.suu - p.nuu * d;
    let suv = p.suv - p.nuv * d;
    let svv = p.svv - p.nvv * d;
    let n = p.n;
    Ok(Some(FaceJet {
        s: p.s - n * d,
        su,
        sv,
        suu,
        suv,
        svv,
        n,
        nu: p.nu,
        nv: p.nv,
        nuu: p.nuu,
        nuv: p.nuv,
        nvv: p.nvv,
        e: su.dot(su),
        f: su.dot(sv),
        g: sv.dot(sv),
        l: suu.dot(n),
        m: suv.dot(n),
        nn: svv.dot(n),
        edge: true,
    }))
}

/// The curvature toward the centre of an edge jet along its curve: `sv` vanishes there, so
/// [`largest_curvature_toward_ball`] would divide by zero.
fn edge_curvature_toward_ball(j: &FaceJet) -> f64 {
    if j.e >= j.g {
        j.l / j.e
    } else {
        j.nn / j.g
    }
}

/// `sm_LargestCurvatureTowardBall`: the largest root `k` of
/// `(L - k E)(N - k G) - (M - k F)^2 = 0`.
fn largest_curvature_toward_ball(j: &FaceJet) -> f64 {
    let a = j.l * j.nn - j.m * j.m;
    let b = j.e * j.nn + j.g * j.l - 2.0 * j.f * j.m;
    let c = j.e * j.g - j.f * j.f;
    let disc = b * b - 4.0 * a * c;
    (b + (if disc > 0.0 { disc } else { 0.0 }).sqrt()) / (2.0 * c)
}

/// `sm_Solve4`: `A x = b` by Gaussian elimination with partial pivoting; `None` where `A`
/// is singular to working precision (its determinant over Hadamard's bound at most
/// `SM_EFF_ZERO`).
fn solve4(a: &[[f64; 4]; 4], b: &[f64; 4]) -> Option<[f64; 4]> {
    let mut hadamard = 1.0;
    for j in 0..4 {
        let mut col = 0.0;
        for row in a {
            let v = row.get(j).copied().unwrap_or(0.0);
            col += v * v;
        }
        hadamard *= f64::sqrt(col);
    }
    let mut mm = [[0.0_f64; 5]; 4];
    for ((dst, src), &bi) in mm.iter_mut().zip(a).zip(b) {
        for (d, s) in dst.iter_mut().zip(src) {
            *d = *s;
        }
        if let Some(last) = dst.get_mut(4) {
            *last = bi;
        }
    }
    let at = |mm: &[[f64; 5]; 4], i: usize, j: usize| -> f64 {
        mm.get(i).and_then(|r| r.get(j)).copied().unwrap_or(0.0)
    };
    let mut det = 1.0;
    for kk in 0..4 {
        let mut pivot = kk;
        for i in kk + 1..4 {
            if at(&mm, i, kk).abs() > at(&mm, pivot, kk).abs() {
                pivot = i;
            }
        }
        if pivot != kk {
            mm.swap(kk, pivot);
            det = -det;
        }
        let diag = at(&mm, kk, kk);
        det *= diag;
        if diag == 0.0 {
            break;
        }
        let pivot_row = mm.get(kk).copied().unwrap_or([0.0; 5]);
        for row in mm.iter_mut().skip(kk + 1) {
            let f = row.get(kk).copied().unwrap_or(0.0) / diag;
            for (j, v) in row.iter_mut().enumerate().skip(kk) {
                *v -= f * pivot_row.get(j).copied().unwrap_or(0.0);
            }
        }
    }
    let singular = !(hadamard > 0.0) || !(det.abs() > EFF_ZERO * hadamard);
    if singular {
        return None;
    }
    let mut x = [0.0_f64; 4];
    for i in (0..4).rev() {
        let mut d = at(&mm, i, 4);
        for j in i + 1..4 {
            d -= at(&mm, i, j) * x.get(j).copied().unwrap_or(0.0);
        }
        if let Some(xi) = x.get_mut(i) {
            *xi = d / at(&mm, i, i);
        }
    }
    Some(x)
}

/// `SmFilletSolver::JudgeBallAt`: the rolling ball's local regularity at the station
/// `pnt` (its contacts' uv on the solver's two faces and, for a law, its `t`).
///
/// # Errors
///
/// Those of the law's, the offsets' and the surfaces' evaluations; a missing offset
/// surface ([`SolverFailure::OffsetSurfaceMissing`], status `SM_ERR_NULL_POINTER`).
pub fn judge_ball_at(k: &Kernel, solver: &mut SolverObject, pnt: &TsectPnt) -> Result<BallStation> {
    let mut station = BallStation::default();
    let law = ball_law(k, solver, pnt)?;
    let (ball, on_edge, ar, ac) = (law.ball, law.on_edge, law.r, law.c);
    let fsg_circular = solver
        .base()
        .fillet_surface_generator()
        .is_some_and(|g| g.fillet_surface_generator_type() == FilletSurfaceGeneratorType::Circular);
    let approx_tol = solver.base().this_approx_tol_3d();
    let ops = ops_of(solver);
    if ops.solver().surface(0)?.is_none() || ops.solver().surface(1)?.is_none() {
        return Err(offset_surface_missing());
    }
    station.law = on_edge;
    station.ball = ball;
    let uvs = [pnt.uv_pos(SrfIndex::First), pnt.uv_pos(SrfIndex::Second)];

    // each face's offset point at the station's offsets: the ball's centre (both the same), or
    // where no ball rolls (unequal offsets) each face's own
    let radius_changes = ops.offset_radii_can_change()?;
    if radius_changes {
        ops.setup_offset_values(pnt, None)?;
    }
    let on = (|| -> Result<[Point3; 2]> {
        let mut on = [Point3::UNDEF; 2];
        for (rail, (dst, uv)) in on.iter_mut().zip(uvs).enumerate() {
            let slot = ops
                .solver_mut()
                .surface_mut(rail)?
                .ok_or_else(surfaces_checked)?;
            *dst = slot.surface.surface.evaluate_point_extending(k, uv)?;
        }
        Ok(on)
    })();
    if radius_changes {
        ops.solver_mut().reload_surface_offsets()?;
    }
    let on = on?;
    let c = on[0];

    // each face's surface as its offset evaluates it there: the base, or past the base's
    // domain its extension
    let mut jets: [Option<FaceJet>; 2] = [None, None];
    let mut offsets = [0.0_f64; 2];
    for rail in 0..2 {
        let slot = ops.solver().surface(rail)?.ok_or_else(surfaces_checked)?;
        let offset: &OffsetSurface = &slot.surface.surface;
        let uv = uvs.get(rail).copied().unwrap_or(Point2::UNDEF);
        let base = offset.base_surface();
        let mut acting = base;
        if let Some(extended) = offset.extended_base_surface() {
            if !base.natural_uv_domain_with_nurb(k)?.contains_point(uv, 0.0)
                && extended
                    .natural_uv_domain_with_nurb(k)?
                    .contains_point(uv, 0.0)
            {
                acting = extended;
            }
        }
        // a ball's centre is the first face's offset point, for both faces
        let own = if ball {
            c
        } else {
            on.get(rail).copied().unwrap_or(Point3::UNDEF)
        };
        let onto_edge = ops
            .solver()
            .rolled_edges
            .get(rail)
            .copied()
            .flatten()
            .is_some();
        let Some(jet) = support_jet(k, acting, uv, own, onto_edge)? else {
            return Ok(station);
        };
        // a ball's radius is the solver's there (the law's, or its constant), for both faces
        let r0 = ar.first().copied().unwrap_or(0.0);
        if let (Some(dst), Some(o)) = (jets.get_mut(rail), offsets.get_mut(rail)) {
            *o = if ball && r0 > 0.0 {
                r0
            } else {
                (own - jet.s).length()
            };
            *dst = Some(jet);
        }
    }
    let [Some(j0), Some(j1)] = jets else {
        return Ok(station);
    };
    let jets = [j0, j1];
    let d_r = offsets[0];
    let chord = j1.s - j0.s;
    station.radius = if ball {
        d_r
    } else {
        smos_max(offsets[0], offsets[1])
    };
    if !(station.radius > EFF_ZERO) {
        return Ok(station);
    }

    // 1. each face encloses the ball: 1 - d k > 0 for its offset d
    let focal = 1.0e-6;
    station.enclosed = BIG_DOUBLE;
    for (jet, &offset) in jets.iter().zip(&offsets) {
        let kk = if jet.edge {
            edge_curvature_toward_ball(jet)
        } else {
            largest_curvature_toward_ball(jet)
        };
        let margin = 1.0 - offset * kk;
        if margin < station.enclosed {
            station.enclosed = margin;
            if !ball {
                station.radius = offset;
            }
        }
        if kk > 0.0 && 1.0 / kk < station.fits {
            station.fits = 1.0 / kk;
        }
    }
    if station.enclosed < -focal {
        station.check = BallCheck::NotEnclosed;
        return Ok(station);
    }
    station.check = BallCheck::Regular;
    if !ball {
        return Ok(station); // no ball: its spine and section are not a rolling ball's
    }
    // a focal station, or contacts that meet, judge nothing further
    if station.enclosed <= focal || !(chord.length() > approx_tol) {
        return Ok(station);
    }

    // 2. the spine's tangent: O_i = s_i + r n_i
    let (rp, rpp) = (ar[1], ar[2]);
    let ou = [j0.su + j0.nu * d_r, j1.su + j1.nu * d_r];
    let ov = [j0.sv + j0.nv * d_r, j1.sv + j1.nv * d_r];
    let (w, a1) = if on_edge {
        (ac[1], ac[1].dot(ac[1]) + ac[2].dot(ac[0] - c))
    } else {
        let w0 = j0.n.cross(j1.n);
        let dw = w0.length();
        if !(dw > EFF_ZERO) {
            return Ok(station); // antipodal contacts: the section solve is singular here too
        }
        (w0 / dw, 1.0)
    };
    let mut a = [[0.0_f64; 4]; 4];
    let mut b = [0.0_f64; 4];
    for (i, (row, bi)) in a.iter_mut().zip(b.iter_mut()).take(3).enumerate() {
        *row = [
            ou[0].component(i),
            ov[0].component(i),
            -ou[1].component(i),
            -ov[1].component(i),
        ];
        *bi = -rp * (j0.n.component(i) - j1.n.component(i));
    }
    a[3] = [w.dot(ou[0]), w.dot(ov[0]), 0.0, 0.0];
    b[3] = a1 - rp * w.dot(j0.n);
    let x = solve4(&a, &b);
    let xs = x.unwrap_or([0.0; 4]);
    let cp = ou[0] * xs[0] + ov[0] * xs[1] + j0.n * rp;
    let cp2 = cp.length_squared();
    if x.is_none() || !(cp2 > 0.0) {
        return Ok(station); // the offsets tangent: no c'
    }

    // 3. c'': the equations differentiated twice, K_i the terms without u_i'', v_i''
    let uvp = [[xs[0], xs[1]], [xs[2], xs[3]]];
    let mut kv = [Vec3::UNDEF; 2];
    for ((dst, jet), [du, dv]) in kv.iter_mut().zip(&jets).zip(uvp) {
        let ouu = jet.suu + jet.nuu * d_r;
        let ouv = jet.suv + jet.nuv * d_r;
        let ovv = jet.svv + jet.nvv * d_r;
        *dst = ouu * (du * du)
            + ouv * (2.0 * du * dv)
            + ovv * (dv * dv)
            + (jet.nu * du + jet.nv * dv) * (2.0 * rp)
            + jet.n * rpp;
    }
    let mut a2 = 0.0;
    if on_edge {
        a2 = ac[3].dot(ac[0] - c) + 2.0 * ac[2].dot(ac[1] - cp) + ac[1].dot(ac[2]);
    }
    for (i, bi) in b.iter_mut().take(3).enumerate() {
        *bi = -(kv[0].component(i) - kv[1].component(i));
    }
    b[3] = a2 - w.dot(kv[0]);
    let Some(x) = solve4(&a, &b) else {
        return Ok(station);
    };
    let cpp = kv[0] + ou[0] * x[0] + ov[0] * x[1];

    // f_tt on the section: A0 - <p - c, c''>
    let a0 = cp2 - rp * rp - d_r * rpp;
    let mut least = BIG_DOUBLE;
    for jet in &jets {
        let end = a0 - (jet.s - c).dot(cpp);
        if end < least {
            least = end;
        }
    }
    if fsg_circular {
        // the touch circle: centre m on the centre line, through s1 and s2
        let mm = c + cp * ((j0.s - c).dot(cp) / cp2);
        let e1_raw = j0.s - mm;
        let rho = e1_raw.length();
        if rho > EFF_ZERO * d_r {
            let e1 = e1_raw / rho;
            let q = j1.s - mm;
            let e2_raw = q - e1 * q.dot(e1);
            let de2 = e2_raw.length();
            let e2 = if de2 > EFF_ZERO * d_r {
                e2_raw / de2
            } else {
                cp.cross(e1).unitize()?
            };
            let phi = det::atan2(q.dot(e2), q.dot(e1));
            // the most of a cos(phi) + b sin(phi) over [0, phi]
            let da = e1.dot(cpp);
            let db = e2.dot(cpp);
            let mut most = da;
            let at_end = da * det::cos(phi) + db * det::sin(phi);
            if at_end > most {
                most = at_end;
            }
            let star = det::atan2(db, da);
            if star > 0.0 && star < phi {
                most = f64::sqrt(da * da + db * db);
            }
            let arc = a0 - (mm - c).dot(cpp) - rho * most;
            if arc < least {
                least = arc;
            }
        }
    }
    station.progress = least / cp2;
    if !(station.progress > 0.0) {
        station.check = BallCheck::Regressive;
    }
    Ok(station)
}

/// `sm_BallSectionAt`: the solver's section in the plane square to its filleted edge at
/// the edge's `t`, on the faces' surfaces extended as the trace extends them; its guess
/// is the edge point dropped on each face, or where that finds none, `guess`'s contacts.
/// Not the fork's: for a rail rolled over a smooth far edge of its face, the whole length
/// (`fillet_tangent_rollover`), the point dropped is that edge's point nearest the edge
/// point ([`rolled_edge_point`]), on the face beyond: the edge point lies off that face, and
/// dropped on its surface extended it may land on another sheet of it (the far side of a
/// boss), where the solve finds the ball rolling there (#15767). On a seam of that surface the
/// point is taken on the side the ball rolls onto (`fillet_tangent_rollover::section_seeds`).
/// Also not the fork's: with `seam` [`SeamDomain::Wrapped`], a face's surface that closes on
/// itself in a direction is solved over its natural interval there, wrapping across its seam
/// (`FilletSolver::seam_domain`), not over that interval extended past the seam, where the
/// extension is not the closed surface: a contact just past the seam of the face it rolls on
/// is found on the same surface (#15767). [`SeamDomain::Extended`] solves as the trace does,
/// the domain extended past the seam: the proposal of a rollover of a round in a blend of
/// several (`rails_wholly_past`) asks for it: a proposal there that is not accepted after the
/// trace is refused, and the acceptance refuses a rolled rail that comes within the gap of a
/// face across its face's edges (as one ending on such a face does), so wrapping would refuse
/// rails rolled across a seam that the rollover recovery after the trace builds on main.
///
/// [`rolled_edge_point`]: crate::blend::fillet_tangent_rollover::rolled_edge_point
pub(crate) fn ball_section_at(
    k: &Kernel,
    target: &mut Brep,
    solver: &mut SolverObject,
    edge_curve: &Curve,
    t: f64,
    guess: Option<&TsectPnt>,
    seam: SeamDomain,
) -> Result<Option<TsectPnt>> {
    let ops = ops_of(solver);
    let bases: [Surface; 2] = {
        let s0 = ops
            .solver()
            .surface(0)?
            .ok_or_else(offset_surface_missing)?;
        let s1 = ops
            .solver()
            .surface(1)?
            .ok_or_else(offset_surface_missing)?;
        [
            s0.surface.base_surface().clone(),
            s1.surface.base_surface().clone(),
        ]
    };
    // the domains the trace solves on: the natural ones, extended as for the trace
    let mut domains: [Extent2d; 2] = [
        bases[0].natural_uv_domain_with_nurb(k)?,
        bases[1].natural_uv_domain_with_nurb(k)?,
    ];
    for (base, domain) in bases.iter().zip(domains.iter_mut()) {
        ops.setup_offset_extension(k, base, domain)?;
    }
    let pv = edge_curve.evaluate(k, t, 1, true, false)?;
    let (Some(&point), Some(&tangent)) = (pv.first(), pv.get(1)) else {
        return Ok(None);
    };
    if !(tangent.length() > EFF_ZERO) {
        return Ok(None);
    }
    let normal = tangent.unitize()?;
    // where a ball of radius 0 touches each face: the edge's point, or for a rail rolled over a
    // smooth far edge of its face (`fillet_tangent_rollover`) that edge's point nearest it, on
    // the face beyond
    let seeds =
        crate::blend::fillet_tangent_rollover::section_seeds(k, target, ops.solver(), point)?;
    let mut guesses = [Point2::UNDEF; 2];
    let mut dropped = true;
    for (rail, (((base, domain), g), seed)) in bases
        .iter()
        .zip(&domains)
        .zip(guesses.iter_mut())
        .zip(seeds)
        .enumerate()
    {
        if !dropped {
            break;
        }
        let fan = ops
            .solver()
            .rolled_edges
            .get(rail)
            .copied()
            .flatten()
            .map(|rolled| rolled.fan);
        if let Some(guess) =
            crate::blend::fillet_standard_solver::p2::edge_support_guess(k, base, fan, seed.point)?
        {
            *g = guess;
            continue;
        }
        let drop = base.drop_point::<NoObject>(
            k,
            seed.point,
            domain,
            &DropPointOptions {
                tgt_seam_side: seed.seam_side,
                ..DropPointOptions::default()
            },
        )?;
        dropped = drop.success;
        *g = drop.result_uv;
    }
    // the plane solves on the caller's domain (`FilletSolver::seam_domain`): wrapped, a closed
    // base across its seam, as a contact just past the seam lies on the same surface, where the
    // domain extended past the seam is no longer it; the solver's own flag back after, whatever
    // the solves did
    let saved = ops.solver().seam_domain;
    ops.solver_mut().seam_domain = seam;
    let solved = solve_section(
        ops,
        k,
        target,
        (point, normal),
        &domains,
        dropped.then_some(guesses),
        guess,
    );
    ops.solver_mut().seam_domain = saved;
    solved
}

/// [`ball_section_at`]'s plane solves through `plane` (its point and normal) on `domains`: from
/// `guesses` (the dropped seeds), and where that finds none, from `guess`'s contacts.
///
/// # Errors
/// Those of the solves.
fn solve_section(
    ops: &mut dyn FilletSolverOps,
    k: &Kernel,
    target: &mut Brep,
    (point, normal): (Point3, Vec3),
    domains: &[Extent2d; 2],
    guesses: Option<[Point2; 2]>,
    guess: Option<&TsectPnt>,
) -> Result<Option<TsectPnt>> {
    let [d0, d1] = domains;
    let mut found = false;
    let mut section = TsectPnt::new();
    if let Some([g0, g1]) = guesses {
        found = ops.point_on_plane_solve(
            k,
            Some(&mut *target),
            point,
            normal,
            d0,
            d1,
            g0,
            g1,
            &mut section,
        )?;
    }
    if !found {
        if let Some(g) = guess {
            section = TsectPnt::new();
            found = ops.point_on_plane_solve(
                k,
                Some(&mut *target),
                point,
                normal,
                d0,
                d1,
                g.uv_pos(SrfIndex::First),
                g.uv_pos(SrfIndex::Second),
                &mut section,
            )?;
        }
    }
    Ok(found.then_some(section))
}

/// The section near the next one (`rNear`, `rbNear` of the fork).
#[derive(Debug, Clone, Default)]
struct Near(Option<TsectPnt>);

/// `sm_RegularAt`: whether the solver's ball is regular at the section at the edge's `t`,
/// with the ball's radius `radius` for a constant ball (0: the solver's own), its
/// surfaces' offsets back at the solver's own after, and whether a section was found there.
/// `near` is the guess, then this section if found.
fn regular_at(
    k: &Kernel,
    target: &mut Brep,
    solver: &mut SolverObject,
    edge_curve: &Curve,
    t: f64,
    radius: f64,
    near: &mut Near,
) -> Result<(bool, BallStation, bool)> {
    let mut station = BallStation::default();
    let mut own = 0.0;
    if radius > 0.0 {
        let (rolls, on_edge) = rolls_a_ball(solver);
        if !rolls || on_edge {
            return Ok((true, station, false));
        }
        let any = TsectPnt::new();
        own = ball_law(k, solver, &any)?.r[0];
        if !set_ball_radius(solver, radius)? {
            return Ok((true, station, false));
        }
    }
    let mut found = false;
    let result = (|| -> Result<()> {
        if let Some(pnt) = ball_section_at(
            k,
            target,
            solver,
            edge_curve,
            t,
            near.0.as_ref(),
            SeamDomain::Wrapped,
        )? {
            found = true;
            let judged = judge_ball_at(k, solver, &pnt);
            near.0 = Some(pnt);
            station = judged?;
        }
        Ok(())
    })();
    if radius > 0.0 {
        // the solver's own radius back, whatever the solve did
        let _ = set_ball_radius(solver, own);
    }
    result?;
    let regular = if radius > 0.0 && !found {
        false // no section at the trial radius: not one that works
    } else {
        !fails(station.check)
    };
    Ok((regular, station, found))
}

/// The steps of [`climb_up`]'s climb from 0 to the ball's own radius.
const UP_STEPS: usize = 16;

/// Whether a station's check is one that fails (neither regular nor unjudged).
fn fails(check: BallCheck) -> bool {
    check != BallCheck::Regular && check != BallCheck::Unjudged
}

/// What a section shows at a radius of [`climb_up`]'s climb: it holds, or it fails (each with
/// what the caller keeps of it), or none is found.
pub(crate) enum Climb<P> {
    /// The section at the radius passes the caller's check.
    Holds(P),
    /// It does not.
    Fails(P),
    /// No section is found at the radius.
    Unfound,
}

/// What [`climb_up`] finds at a section: the largest radius that holds (0 where none holds
/// below the first that fails) with what the caller kept of it, and what it kept of the
/// least radius found to fail above it (`None`: the section ceased to exist there).
pub(crate) struct Climbed<P> {
    /// The largest radius that holds.
    pub works: f64,
    /// What was kept of it.
    pub held: Option<P>,
    /// What was kept of the least radius found to fail.
    pub failed: Option<P>,
}

/// Not the fork's (solidcore#3459): the first radius at which a constant ball's section at a
/// station stops passing a check, going up from 0 to `own` (the ball's own radius) on the
/// section continued from radius to radius ([`UP_STEPS`] steps, then [`BISECTIONS`]
/// bisections between the last radius that holds and the first that does not): a check that
/// fails, or the section ceasing to exist where it was found at a smaller radius (the faces'
/// offsets pinch apart, where the centre's path has no point). `at` judges the section at a
/// radius from the state the climb carries (the section found last, which it updates); the
/// bisections start each from the state of the last radius that holds.
///
/// `None` where every radius of the climb holds up to `own`, or none finds a section. The fork
/// halves down from the asked radius to the first radius that passes, which from a radius far
/// over the limit can land on another branch of the section, one the ball rolling up from the
/// edge never reaches.
///
/// # Errors
/// Those of `at`.
pub(crate) fn climb_up<S: Clone, P>(
    own: f64,
    start: S,
    mut at: impl FnMut(f64, &mut S) -> Result<Climb<P>>,
) -> Result<Option<Climbed<P>>> {
    let mut state = start.clone();
    let (mut lo, mut held, mut lo_state) = (0.0_f64, None, start);
    let mut seen = false;
    let mut first_fail: Option<(f64, Option<P>)> = None;
    for i in 1..=UP_STEPS {
        let r = own * i as f64 / UP_STEPS as f64;
        match at(r, &mut state)? {
            Climb::Holds(p) => {
                (lo, held, lo_state, seen) = (r, Some(p), state.clone(), true);
            }
            Climb::Unfound if !seen => {} // no section yet at this radius: nothing to follow
            Climb::Unfound => {
                first_fail = Some((r, None));
                break;
            }
            Climb::Fails(p) => {
                first_fail = Some((r, Some(p)));
                break;
            }
        }
    }
    let Some((mut hi, mut failed)) = first_fail else {
        return Ok(None);
    };
    for _ in 0..BISECTIONS {
        let mid = 0.5 * (lo + hi);
        let mut s = lo_state.clone();
        match at(mid, &mut s)? {
            Climb::Holds(p) => (lo, held, lo_state) = (mid, Some(p), s),
            Climb::Fails(p) => (hi, failed) = (mid, Some(p)),
            Climb::Unfound => (hi, failed) = (mid, None),
        }
    }
    Ok(Some(Climbed {
        works: lo,
        held,
        failed,
    }))
}

/// Not the fork's (solidcore#3459): the first radius at which a constant ball stops being
/// regular at the section at the edge's `t`, going up from 0 to `own` ([`climb_up`]): a check
/// that fails, or the section ceasing to exist where it was found at a smaller radius.
///
/// `(works, check)`: the largest radius that is regular there (for a face that does not
/// enclose the ball, its radius of curvature there, as the fork's), and the check that fails
/// first (a section that ceases is the fold's: the centre's path ends where the offsets meet
/// tangentially). `None` where the ball is regular up to `own`, or no section is found at any
/// radius of the climb.
///
/// # Errors
/// Those of the section solves and the evaluations.
fn limit_up(
    k: &Kernel,
    target: &mut Brep,
    solver: &mut SolverObject,
    curve: &Curve,
    t: f64,
    own: f64,
) -> Result<Option<(f64, BallCheck)>> {
    let climbed = climb_up(own, Near::default(), |r, near| {
        let (regular, station, found) = regular_at(k, target, solver, curve, t, r, near)?;
        Ok(if regular {
            Climb::Holds(station)
        } else if found {
            Climb::Fails(station)
        } else {
            Climb::Unfound
        })
    })?;
    let Some(climbed) = climbed else {
        return Ok(None);
    };
    // a section that ceases: the fold at the offsets' tangency
    let check = climbed
        .failed
        .map(|s| s.check)
        .filter(|&c| fails(c))
        .unwrap_or(BallCheck::Regressive);
    let mut lo = climbed.works;
    if let Some(held) = climbed.held {
        if lo > 0.0 && check == BallCheck::NotEnclosed && held.fits < BIG_DOUBLE {
            lo = held.fits;
        }
    }
    Ok(Some((lo, check)))
}

/// The indices of `margins`' least values against their neighbours (no more than the one after
/// and less than the one before; around the ends of a closed edge's list, and at an open
/// edge's ends against the one neighbour there), judged values only (`BIG_DOUBLE`: not judged).
fn local_least(margins: &[f64], closed: bool) -> Vec<usize> {
    let n = margins.len();
    let value = |i: usize| margins.get(i).copied().unwrap_or(BIG_DOUBLE);
    let mut least = Vec::new();
    for (j, &m) in margins.iter().enumerate() {
        if !(m < BIG_DOUBLE) {
            continue;
        }
        let before = match (j, closed) {
            (0, false) => None,
            (0, true) => Some(n - 1),
            _ => Some(j - 1),
        };
        let after = match (j + 1 == n, closed) {
            (true, false) => None,
            (true, true) => Some(0),
            _ => Some(j + 1),
        };
        let under_before = before.is_none_or(|b| b == j || m < value(b));
        let under_after = after.is_none_or(|a| a == j || m <= value(a));
        if under_before && under_after {
            least.push(j);
        }
    }
    least
}

/// `SmFilletSolver::BallIsRegular`: whether this solver's rolling ball is regular along
/// its edge, and where it is not, the station that fails with the radius that works
/// (`works`). A [`BallCheck::Regular`] station where none fails.
///
/// Judged at the middles of 32 equal steps of the edge's parameter, each margin then minimized
/// by golden section about each of its least sections against their neighbours (the fork's:
/// about its least section alone). For a law the radius where it first stops being regular
/// along the edge, as the fork's.
///
/// Not the fork's for a constant ball (solidcore#3459): the radius that works is one number
/// for the edge, whatever radius is asked: the least over the edge of the radius at which the
/// ball first stops being regular going up from 0 on its continued section ([`limit_up`]),
/// minimized about the station where it is least by golden section. Each station is judged so
/// where its section at the ball's own radius is judged (failing or regular: the solve at that
/// radius alone can land on another branch of the section, past where the continued one folds
/// or the offsets pinch apart), and where no section is found at its own radius while one is
/// found at another station (the offsets pinch apart there; the fork counts it regular), and
/// at each margin's least between stations (where the margin is stationary along the edge, at
/// the ball's own radius, the candidates for a fold narrower than a step), whether or not a
/// station fails. The fork halves down from the asked radius and refines about the
/// margins' least sections alone, so the radius it names depends on the radius asked and on
/// where the edge's parameter starts, and it misses a fold narrower than a step away from them.
///
/// `target` holds the solver's edge use.
///
/// # Errors
///
/// Those of the section solves and the evaluations; `SM_ERR_NULL_POINTER` for an edge
/// without a curve.
pub fn ball_is_regular(
    k: &Kernel,
    target: &mut Brep,
    solver: &mut SolverObject,
) -> Result<BallStation> {
    let mut first = BallStation {
        check: BallCheck::Regular,
        ..BallStation::default()
    };
    let base = solver.base();
    if base.surface(0)?.is_none() || base.surface(1)?.is_none() {
        return Ok(first);
    }
    let Some(edgeuse) = base.edgeuse(0)? else {
        return Ok(first);
    };
    let edge_id = eu::edge(target, edgeuse)?.ok_or_else(|| {
        SolidError::blend_at(
            OP,
            BlendFailure::EdgeUseWithoutEdge,
            EntityRef::Edgeuse(edgeuse),
        )
    })?;
    let curve = edge::evaluation_curve(target, edge_id)?
        .ok_or_else(|| {
            SolidError::blend_at(OP, BlendFailure::EdgeWithoutCurve, EntityRef::Edge(edge_id))
        })?
        .clone();
    let ivl = edge::interval(target, edge_id)?;
    let closed = edge::is_closed(target, edge_id)?;
    // a solver that rolls no ball (unequal offsets) has only its offsets judged (check 1)
    let (rolls, _) = rolls_a_ball(solver);
    // a constant ball's own radius (0 for a law's)
    let own = constant_radii(solver).map_or(0.0, |[r, _]| r);
    let mut sections: Vec<Near> = vec![Near::default(); STEPS];
    let mut worst_t = 0.0;

    // the radius that works at a failing section t (judged `fail` at the ball's own radius, or
    // not found there), from a regular one at `pass_t` below it (`pass`) for a law, the solves
    // continuing from `near`
    let fail_at = |solver: &mut SolverObject,
                   target: &mut Brep,
                   first: &mut BallStation,
                   worst_t: &mut f64,
                   t: f64,
                   fail: &BallStation,
                   pass: bool,
                   pass_t: f64,
                   near: &Near|
     -> Result<()> {
        let mut near = near.clone();
        if fail.law {
            let mut onset = *fail;
            if pass {
                let (mut lo, mut hi) = (pass_t, t);
                for _ in 0..BISECTIONS {
                    let mid = 0.5 * (lo + hi);
                    let (ok, st, _) = regular_at(k, target, solver, &curve, mid, 0.0, &mut near)?;
                    if ok {
                        lo = mid;
                    } else {
                        hi = mid;
                        onset = st;
                    }
                }
            }
            if first.check == BallCheck::Regular {
                *first = onset;
                first.works = onset.radius;
            }
            return Ok(());
        }
        if !rolls {
            // unequal offsets: the offset that folds must stay below the face's radius of
            // curvature
            if fail.check == BallCheck::NotEnclosed
                && (first.check == BallCheck::Regular || fail.fits < first.works)
            {
                *first = *fail;
                first.works = fail.fits;
            }
            return Ok(());
        }
        // a constant ball: the first radius going up from 0 that fails there; none (regular up
        // to its own radius on the section continued from the edge) leaves a failure at its own
        // radius on another branch of the section, which the ball rolling from the edge never
        // reaches: not this blend's
        let Some((lo, check)) = limit_up(k, target, solver, &curve, t, own)? else {
            return Ok(());
        };
        if first.check == BallCheck::Regular || lo < first.works {
            *first = BallStation {
                check,
                radius: own,
                works: lo,
                law: false,
                ball: true,
                ..*fail
            };
            *worst_t = t;
        }
        Ok(())
    };

    let refine = |solver: &mut SolverObject,
                  target: &mut Brep,
                  first: &mut BallStation,
                  worst_t: f64|
     -> Result<()> {
        // a constant ball: its limit's least along the edge, about the failing section
        if !rolls || first.law || !(first.works > 0.0) {
            return Ok(());
        }
        let length = ivl.length();
        let wrap = |t: f64| -> f64 {
            if !closed {
                return smos_max(ivl.min(), smos_min(ivl.max(), t));
            }
            let mut d = (t - ivl.min()) % length;
            if d < 0.0 {
                d += length;
            }
            ivl.min() + d
        };
        let limit = |solver: &mut SolverObject, target: &mut Brep, t: f64| -> Result<f64> {
            Ok(limit_up(k, target, solver, &curve, wrap(t), own)?.map_or(own, |(lo, _)| lo))
        };
        let (mut da, mut db) = (worst_t, worst_t);
        for side in 0..2 {
            let mut step = length / (64.0 * STEPS as f64);
            for _ in 0..24 {
                let next = if side == 0 {
                    worst_t - step
                } else {
                    worst_t + step
                };
                let end = if side == 0 { &mut da } else { &mut db };
                if !closed && (next < ivl.min() || next > ivl.max()) {
                    *end = if side == 0 { ivl.min() } else { ivl.max() };
                    break;
                }
                *end = next;
                let lim = limit(solver, target, next)?;
                if !(lim < own) {
                    break;
                }
                step *= 2.0;
            }
        }
        let golden = 0.5 * (f64::sqrt(5.0) - 1.0);
        let mut x1 = db - golden * (db - da);
        let mut x2 = da + golden * (db - da);
        let mut f1 = limit(solver, target, x1)?;
        let mut f2 = limit(solver, target, x2)?;
        for _ in 0..2 * BISECTIONS {
            if f1 < f2 {
                db = x2;
                x2 = x1;
                f2 = f1;
                x1 = db - golden * (db - da);
                f1 = limit(solver, target, x1)?;
            } else {
                da = x1;
                x1 = x2;
                f1 = f2;
                x2 = da + golden * (db - da);
                f2 = limit(solver, target, x2)?;
            }
        }
        let least = smos_min(f1, f2);
        if least > 0.0 && least < first.works {
            first.works = least;
        }
        Ok(())
    };

    let mut ts: Vec<f64> = Vec::with_capacity(STEPS);
    let mut margins: [Vec<f64>; 2] = [Vec::with_capacity(STEPS), Vec::with_capacity(STEPS)];
    let mut found_at: Vec<bool> = Vec::with_capacity(STEPS);
    let mut regular_at_station: Vec<bool> = Vec::with_capacity(STEPS);
    let mut passed = false;
    let mut passed_t = 0.0;
    let mut near = Near::default();
    for (j, section) in sections.iter_mut().enumerate() {
        let t = ivl.evaluate((j as f64 + 0.5) / STEPS as f64);
        let (regular, station, found) = regular_at(k, target, solver, &curve, t, 0.0, &mut near)?;
        *section = near.clone(); // this step's section, or the last one found before it
        ts.push(t);
        found_at.push(found);
        regular_at_station.push(regular);
        margins[0].push(station.enclosed);
        margins[1].push(station.progress);
        if regular {
            passed = true;
            passed_t = t;
            continue;
        }
        fail_at(
            solver,
            target,
            &mut first,
            &mut worst_t,
            t,
            &station,
            passed,
            passed_t,
            &near,
        )?;
        if station.law {
            return Ok(first); // a law: the first failing section along the edge
        }
    }
    // (solidcore#3459) a constant ball is judged at each station going up from 0 on the section
    // continued from the edge ([`limit_up`]): where its section at its own radius is judged
    // regular (the solve at that radius alone can land on another branch of the section, past
    // where the continued one folds or the faces' offsets pinch apart), and where its section
    // is found at some station and not at this one (there the offsets pinch apart at its
    // radius). A section found at its own radius and not judged (a pole, a singular face jet,
    // an offset that collapses) is left as before
    if rolls && own > 0.0 {
        let pinch = found_at.contains(&true);
        for (j, (&t, &found)) in ts.iter().zip(&found_at).enumerate() {
            let judged = margins[0].get(j).is_some_and(|&m| m < BIG_DOUBLE);
            let regular = regular_at_station.get(j).copied().unwrap_or(false);
            if (found && !(judged && regular)) || (!found && !pinch) {
                continue; // failing at its own radius (judged above), or not judged
            }
            let unfound = BallStation {
                radius: own,
                ..BallStation::default()
            };
            fail_at(
                solver,
                target,
                &mut first,
                &mut worst_t,
                t,
                &unfound,
                false,
                0.0,
                &Near::default(),
            )?;
        }
    }
    // a constant ball goes on to its margins' least sections whatever its stations show: a
    // fold narrower than a step lies between stations at every radius (solidcore#3459)
    let constant = rolls && own > 0.0;
    if first.check != BallCheck::Regular && !constant {
        refine(solver, target, &mut first, worst_t)?;
        return Ok(first);
    }

    // (#16768) no station judged (no section of the ball found, a pole, a singular face jet,
    // or contacts that meet at every one) proves nothing by itself: such an edge goes on to
    // be built, as before. It is refused only where the faces prove in closed form why no
    // ball rolls: one face is as wide as the ball by its definition (an analytic cylinder,
    // sphere or torus of the ball's radius, a surface of revolution that is one, or a round
    // of one ball of that radius), so its
    // offset, the surface the ball's centre rolls on, collapses over the whole face. Any other
    // face is not judged so
    if first.check == BallCheck::Regular
        && rolls
        && !ts.is_empty()
        && margins[0].iter().all(|&m| m >= BIG_DOUBLE)
    {
        let (_, on_edge) = rolls_a_ball(solver);
        if !on_edge {
            let radius = ball_law(k, solver, &TsectPnt::new())?.r[0];
            if radius > EFF_ZERO
                && crate::blend::fillet_exact::ball_as_wide_as_a_face_along_the_edge(
                    ops_of(solver),
                    k,
                    target,
                    radius,
                )?
            {
                // no radius is named: sections found at radii a hair under it are the offset's
                // collapsed loop, not a ball that rolls along the edge
                // a section found at some station (the last one found is kept in `near`)
                // that was not judged, or none found at all
                let check = if near.0.is_some() {
                    BallCheck::CollapsedUnjudged
                } else {
                    BallCheck::Collapsed
                };
                return Ok(BallStation {
                    check,
                    radius,
                    fits: radius,
                    ..BallStation::default()
                });
            }
            // The same proof for a ball wider than a face: an analytic cylinder, sphere or
            // torus of a radius less than the ball's with the ball on its inner side curves
            // toward the ball more than the ball does at every point, so no ball of that
            // radius touches it without cutting into it, and none rolls along the edge (the
            // stations found none). A radius below the face's fits it.
            if radius > EFF_ZERO {
                if let Some(width) =
                    crate::blend::fillet_exact::ball_wider_than_a_face_along_the_edge(
                        ops_of(solver),
                        k,
                        target,
                        radius,
                    )?
                {
                    return Ok(BallStation {
                        check: BallCheck::NotEnclosed,
                        radius,
                        works: width,
                        fits: width,
                        ..BallStation::default()
                    });
                }
            }
        }
    }

    // each margin's least between the sections about each of its least sections against their
    // neighbours (every section regular, or a constant ball's); a section there that fails,
    // or (a constant ball's, found at some station) none found, is judged as a station's, and
    // a constant ball's is judged there going up from 0 whatever its check at its own radius
    // (solidcore#3459: there the margin is stationary along the edge, where a fold narrower
    // than a step lies, which the section at its own radius can pass on another branch)
    let golden = 0.5 * (f64::sqrt(5.0) - 1.0);
    let t_at = |j: usize| ts.get(j).copied().unwrap_or(0.0);
    let pinch = rolls && own > 0.0 && found_at.contains(&true);
    for (m, marg) in margins.iter().enumerate() {
        for least_idx in local_least(marg, closed) {
            let mut da = if least_idx > 0 {
                t_at(least_idx - 1)
            } else {
                ivl.min()
            };
            let mut db = if least_idx + 1 < ts.len() {
                t_at(least_idx + 1)
            } else {
                ivl.max()
            };
            let mut near = sections.get(least_idx).cloned().unwrap_or_default();
            let mut margin = |solver: &mut SolverObject,
                              target: &mut Brep,
                              t: f64|
             -> Result<(f64, BallStation, bool)> {
                let (regular, station, found) =
                    regular_at(k, target, solver, &curve, t, 0.0, &mut near)?;
                let ceased = pinch && !found;
                let v = if ceased || (!regular && !constant) {
                    -BIG_DOUBLE // failing: as low as it gets
                } else if m == 0 {
                    station.enclosed
                } else {
                    station.progress
                };
                Ok((v, station, ceased))
            };
            let mut x1 = db - golden * (db - da);
            let mut x2 = da + golden * (db - da);
            let (mut f1, mut s1, mut c1) = margin(solver, target, x1)?;
            let (mut f2, mut s2, mut c2) = margin(solver, target, x2)?;
            let mut i = 0;
            while i < BISECTIONS && f1 > -BIG_DOUBLE && f2 > -BIG_DOUBLE {
                if f1 < f2 {
                    db = x2;
                    x2 = x1;
                    (f2, s2, c2) = (f1, s1, c1);
                    x1 = db - golden * (db - da);
                    (f1, s1, c1) = margin(solver, target, x1)?;
                } else {
                    da = x1;
                    x1 = x2;
                    (f1, s1, c1) = (f2, s2, c2);
                    x2 = da + golden * (db - da);
                    (f2, s2, c2) = margin(solver, target, x2)?;
                }
                i += 1;
            }
            let first_fails = f1 <= f2;
            let fail_t = if first_fails { x1 } else { x2 };
            let mut fail = if first_fails { s1 } else { s2 };
            if if first_fails { c1 } else { c2 } {
                fail.radius = own;
            } else if !fails(fail.check) && !constant {
                continue;
            }
            // a regular section below the failing one: the least section's, or the one before it
            let t_least = t_at(least_idx);
            let pass_t = if t_least < fail_t {
                t_least
            } else if least_idx > 0 {
                t_at(least_idx - 1)
            } else {
                ivl.min()
            };
            let pass = t_least < fail_t || least_idx > 0;
            let near_least = sections.get(least_idx).cloned().unwrap_or_default();
            fail_at(
                solver,
                target,
                &mut first,
                &mut worst_t,
                fail_t,
                &fail,
                pass,
                pass_t,
                &near_least,
            )?;
        }
    }
    if first.check != BallCheck::Regular {
        refine(solver, target, &mut first, worst_t)?;
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solve4_solves_and_flags_singular() {
        let a = [
            [2.0, 0.0, 0.0, 1.0],
            [0.0, 3.0, 0.0, 0.0],
            [0.0, 0.0, 4.0, 0.0],
            [1.0, 0.0, 0.0, 5.0],
        ];
        let x = solve4(&a, &[3.0, 3.0, 4.0, 6.0]).unwrap();
        for v in x {
            assert!((v - 1.0).abs() < 1e-14);
        }
        let s = [
            [1.0, 2.0, 0.0, 0.0],
            [2.0, 4.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert!(solve4(&s, &[1.0; 4]).is_none());
    }

    /// The support of a circle of radius 7 at z 10 over the fan from `normals`, and its pipe.
    fn circle_support(k: &Kernel, normals: [Vec3; 2]) -> (Surface, Surface) {
        use crate::blend::edge_support::edge_support;
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::extent1d::Extent1d;
        use crate::surface::offset_surface::SS_UNKNOWN;

        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical_circle(k, &frame, 7.0, None, None)
            .unwrap()
            .into();
        let ivl = Extent1d::from_min_max(0.0, 360.0);
        let e = edge_support(k, &curve, ivl, normals, 0.0, 10.0)
            .unwrap()
            .unwrap();
        let base = e.surface.clone();
        let pipe: Surface = OffsetSurface::new(
            k,
            e.offset,
            base.clone_for_evaluation().unwrap(),
            false,
            SS_UNKNOWN,
        )
        .unwrap()
        .into();
        (base, pipe)
    }

    /// The tube angle (radians) of an edge jet's normal about the circle of radius 7 at z 10.
    fn tube_angle(j: &FaceJet) -> f64 {
        let planar = Vec3::new(j.s.x, j.s.y, 0.0).unitize().unwrap();
        let n_radial = j.n.dot(planar);
        det::atan2(j.n.z, n_radial)
    }

    /// An edge support's jet at fan parameters 0.25, 0.5 and 0.75 (u its middle) lies on its
    /// circle, its normal is the pipe's, and its curvature toward the centre is `-cos(a) / 7`.
    #[test]
    fn an_edge_support_s_jet_lies_on_its_circle_with_the_pipe_s_normal() {
        let k = Kernel::default();
        let (base, pipe) = circle_support(&k, [Vec3::Z, Vec3::X]);
        let domain = base.natural_uv_domain_with_nurb(&k).unwrap();
        let u = 0.5 * (domain.min().x + domain.max().x);
        for fraction in [0.25, 0.5, 0.75] {
            let v = domain.min().y + fraction * (domain.max().y - domain.min().y);
            let uv = Point2::new(u, v);
            let centre = pipe.evaluate_point(&k, uv).unwrap();
            let jet = support_jet(&k, &base, uv, centre, true).unwrap().unwrap();
            assert!(jet.edge);
            assert!(((jet.s.x * jet.s.x + jet.s.y * jet.s.y).sqrt() - 7.0).abs() < 1e-9);
            assert!((jet.s.z - 10.0).abs() < 1e-9);
            assert!(((centre - jet.s) - jet.n * 10.0).length() < 1e-9);
            let kk = edge_curvature_toward_ball(&jet);
            assert!((kk + det::cos(tube_angle(&jet)) / 7.0).abs() < 1e-9);
            assert!(1.0 - 10.0 * kk > 0.0);
        }
    }

    /// A fan bending toward the ball by 30 degrees (tube angles 90 to 120) has its middle at 105
    /// degrees, so its margin is `1 + 10 cos(105) / 7`.
    #[test]
    fn an_edge_bending_toward_the_ball_leaves_a_smaller_margin() {
        let k = Kernel::default();
        let bend = Vec3::new(-0.5, 0.0, 3.0_f64.sqrt() / 2.0);
        let (base, pipe) = circle_support(&k, [Vec3::Z, bend]);
        let domain = base.natural_uv_domain_with_nurb(&k).unwrap();
        let uv = Point2::new(
            0.5 * (domain.min().x + domain.max().x),
            0.5 * (domain.min().y + domain.max().y),
        );
        let centre = pipe.evaluate_point(&k, uv).unwrap();
        let jet = support_jet(&k, &base, uv, centre, true).unwrap().unwrap();
        let a = tube_angle(&jet);
        assert!((a - 105.0_f64.to_radians()).abs() < 1e-9);
        let kk = edge_curvature_toward_ball(&jet);
        assert!((kk + det::cos(a) / 7.0).abs() < 1e-9);
        let margin = 1.0 - 10.0 * kk;
        assert!((margin - (1.0 + 10.0 * det::cos(105.0_f64.to_radians()) / 7.0)).abs() < 1e-9);
        assert!(margin > 0.0);
    }

    /// The wall of the cylinder of `radius` about `(cx, cy)`, 15 tall along z, its circle
    /// starting at `seam_deg` (a swept arc, as SolidCraft's cylinders), with its offset sign: the
    /// one that moves the wall away from its axis.
    fn wall(k: &mut Kernel, cx: f64, cy: f64, radius: f64, seam_deg: f64) -> (Surface, f64) {
        use crate::surface::surface::SurfaceKind;
        let circle = Curve::from(
            crate::primitive::api_curves::create_arc(
                Point3::new(cx, cy, 0.0),
                radius,
                seam_deg - 360.0,
                seam_deg,
            )
            .unwrap(),
        );
        let b = crate::sweep::api_brep::create_linear_sweep(
            k,
            &[Some(&circle)],
            Vec3::new(0.0, 0.0, 1.0),
            15.0,
            true,
        )
        .unwrap();
        // the wall's surface, on its own (not owned by the face)
        let mut surface = b
            .face_list()
            .iter()
            .find_map(|&f| {
                let s = crate::topology::face::p2::surface(&b, f).unwrap()?;
                matches!(s.kind(), SurfaceKind::Cone(_)).then(|| s.clone_for_evaluation().unwrap())
            })
            .unwrap();
        surface.set_owner(None);
        let domain = surface.natural_uv_domain_with_nurb(k).unwrap();
        let uv = domain.evaluate(0.5, 0.5);
        let p = surface.evaluate_point(k, uv).unwrap();
        let n = surface
            .evaluate_normal(k, uv, Side::Left, Side::Left)
            .unwrap();
        let outward = (p - Point3::new(cx, cy, p.z)).dot(n);
        (surface, if outward > 0.0 { 1.0 } else { -1.0 })
    }

    /// SolidCraft #17345's lobes (ø82 at (40, 0), ø60 at (-20, 15), each with its seam at 35.13
    /// deg about its axis): the R10 ball along their crossing near (8.036, 25.677) touches the
    /// ø60 wall at 41.16 deg about its axis, 6 deg past its seam, where the wall's domain ends.
    /// The ball's section there is found on the same closed surface across its seam, on either
    /// rail (the solve's own first surface, and the second the solver sets up), at the closed
    /// form's contacts: on each wall towards the ball's centre (10.115, 41.327), its distances
    /// 51 and 40 from the centres. Before, the solve stopped at the domain's end: its contact on
    /// the ø60 wall was the seam's point (4.536, 32.262), not the ball's.
    #[test]
    fn a_ball_section_past_a_closed_surface_s_seam_is_found_across_it() {
        use crate::blend::fillet_custom_solver::{
            ConstantRadiusAssistedFs, OffsetSurface as SolverOffset, SurfaceId,
        };
        use crate::surface::offset_surface::SS_UNKNOWN;
        let mut k = Kernel::default();
        let seam = 0.6131_f64.to_degrees();
        let r = 10.0;
        let lobes = [((-20.0, 15.0), 30.0), ((40.0, 0.0), 41.0)];
        // the crossing on the ball's side and the ball's centre, in closed form
        let cross = |(a, ra): ((f64, f64), f64), (b, rb): ((f64, f64), f64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let d = (dx * dx + dy * dy).sqrt();
            let along = (d * d + ra * ra - rb * rb) / (2.0 * d);
            let h = (ra * ra - along * along).sqrt();
            let (ux, uy) = (dx / d, dy / d);
            (a.0 + ux * along - uy * h, a.1 + uy * along + ux * h)
        };
        let p = cross(lobes[0], lobes[1]);
        assert!(
            (p.0 - 8.03584).abs() < 1e-4 && (p.1 - 25.67669).abs() < 1e-4,
            "{p:?}"
        );
        let centre = cross((lobes[0].0, lobes[0].1 + r), (lobes[1].0, lobes[1].1 + r));
        assert!((centre.0 - 10.115).abs() < 1e-3 && (centre.1 - 41.327).abs() < 1e-3);
        let contact = |((cx, cy), radius): ((f64, f64), f64)| {
            let (dx, dy) = (centre.0 - cx, centre.1 - cy);
            let l = (dx * dx + dy * dy).sqrt();
            Point3::new(cx + radius * dx / l, cy + radius * dy / l, 7.5)
        };
        // the premise: the ø60 contact lies past that wall's seam
        let small = contact(lobes[0]);
        let angle = det::atan2(small.y - 15.0, small.x + 20.0).to_degrees();
        assert!(angle > seam + 5.0 && angle < seam + 7.0, "{angle}");
        let edge = Curve::from(
            crate::primitive::api_curves::create_line_segment(
                Point3::new(p.0, p.1, 0.0),
                Point3::new(p.0, p.1, 15.0),
            )
            .unwrap(),
        );
        let walls = lobes.map(|((cx, cy), radius)| wall(&mut k, cx, cy, radius, seam));
        for first in [0, 1] {
            let order = [first, 1 - first];
            let mut surfaces = Vec::new();
            let mut signs = [0.0; 2];
            for (rail, &lobe) in order.iter().enumerate() {
                let (surface, sign) = &walls[lobe];
                let mut s = SolverOffset::new(
                    &k,
                    sign * r,
                    surface.clone_for_evaluation().unwrap(),
                    SurfaceId::Free(rail as u32),
                    SS_UNKNOWN,
                )
                .unwrap();
                s.set_allow_extension(true);
                surfaces.push(Some(s));
                signs[rail] = *sign;
            }
            let s1 = surfaces.pop().unwrap();
            let s0 = surfaces.pop().unwrap();
            let fs = ConstantRadiusAssistedFs::from_parts(
                1e-6,
                30.0_f64.to_radians(),
                2.0_f64.to_radians(),
                [r, r],
                [s0, s1],
                signs,
                [None, None],
            );
            let mut solver = SolverObject::ConstantRadius(Box::new(fs));
            let mut target = crate::sweep::api_brep::create_linear_sweep(
                &mut k,
                &[Some(&edge)],
                Vec3::new(1.0, 0.0, 0.0),
                1.0,
                false,
            )
            .unwrap();
            let t = edge.natural_interval().evaluate(0.5);
            let section = ball_section_at(
                &k,
                &mut target,
                &mut solver,
                &edge,
                t,
                None,
                SeamDomain::Wrapped,
            )
            .unwrap()
            .unwrap_or_else(|| {
                panic!(
                    "ø60 on rail {}: no section",
                    order.iter().position(|&l| l == 0).unwrap()
                )
            });
            assert!(
                ops_of(&mut solver).solver().seam_domain == SeamDomain::Extended,
                "the flag is restored"
            );
            for (rail, &lobe) in order.iter().enumerate() {
                let uv = section.uv_pos(if rail == 0 {
                    SrfIndex::First
                } else {
                    SrfIndex::Second
                });
                let got = walls[lobe].0.evaluate_point(&k, uv).unwrap();
                let want = contact(lobes[lobe]);
                assert!(
                    got.distance(want) < 1e-6,
                    "first {first} rail {rail}: {got:?} vs {want:?}"
                );
            }
        }
    }
}
