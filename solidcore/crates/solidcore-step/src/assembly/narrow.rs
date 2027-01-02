//! The narrow parts of a finished record's faces left out ([`without_narrow_parts`]).
//!
//! [`super::slivers`] works as a file is read, on faces narrower than the file's tolerance. An
//! edge's tolerance is raised later, to cover how far it lies off its faces, and a face (or a
//! neck or tail of one) narrower than that is two edges the body holds as coincident: SMLib's
//! check refuses it (`SmFace` test #34) and every operation after it. Here the finished record
//! is read back into an [`Assembly`], and in each face of one loop:
//!
//! * a seed is two edges of the loop that run together as the check sees it: proved within the
//!   larger of the two tolerances the check holds them to, over the stretch between their feet on
//!   each other, which begins and ends at an end of one of the two and is longer than a point. A
//!   face whose edges are all as exact as the body is has none, however narrow, and a face with
//!   none is left as it is;
//! * the width taken is then [`REACH`] times the largest tolerance of the face's edges in the
//!   record, never over the caller's limit: a part whose two sides, each held to that tolerance,
//!   meet. A strip a little wider than the refused neck it runs into goes with it, or an edge
//!   along its end keeps a stretch as short as the strip is wide, which no chamfer passes
//!   (#45615);
//! * two edges of the loop are a pair where their ends are within that width of each other, the
//!   one's start at the other's end, both ways, and they are proved within it over their whole
//!   spans ([`Assembly::edges_together`], [`Assembly::edges_alongside`]); an edge that runs past
//!   a vertex of the face within that width is split there first;
//! * what goes is what hangs together with a seed: the pairs a seed lies in, and those joined to
//!   them end to end, with the edges no longer than the width that join the two sides of those
//!   pairs. Their ends, and no other vertices, are made one, and their edges made one
//!   ([`Assembly::apply`]). Every other short edge, close pair of vertices or narrow place on the
//!   face stays as it was;
//! * what is left of the loop is the face, or nothing where nothing is left. A face that would be
//!   left in two or more closed chains stays whole.
//!
//! What is not proved stays as it is. The record is then finished as any body is, and nothing is
//! returned unless every face but those left out comes back on its own surface and what the
//! widened edges and merged vertices hold is proved clear of what they do not bound.

use std::collections::{HashMap, HashSet};

use solidcore_ops::pcurve::Trims;
use solidcore_record::Vec3;
use solidcore_record::brep::{Brep, Curve as BCurve, Loop, Shell, Surface as BSurface};

use super::slivers::{Collapse, Pair};
use super::{Assembly, Bound, CHECKED_GAP_FACTOR, Kind, MAX_TOLERANCE, R, go_on, index};
use crate::kernel::{self, CurveEval, CurveNearest};
use crate::vec::Vec3Geom as _;

/// Most edge uses of a face looked at: each vertex is dropped onto each edge.
const MOST_USES: usize = 64;
/// The width taken, over the largest tolerance of the face's edges: that of each of the two sides.
const REACH: f64 = 2.0;
/// Halvings of the width that tighten how far apart two edges made one are proved to lie.
const WIDTH_HALVINGS: u32 = 8;

/// A record with its faces' narrow parts left out ([`without_narrow_parts`]).
#[derive(Debug)]
pub struct NarrowPartsLeftOut {
    /// The record without them.
    pub brep: Brep,
    /// For each face of `brep`, the face of the record given that it was, each named once.
    pub face_source: Vec<usize>,
    /// Faces left out whole.
    pub left_out: usize,
    /// Faces kept with a narrow part of theirs left out.
    pub shortened: usize,
    /// The widest of what was left out (mm), a proved bound.
    pub width: f64,
    /// A bound on the area of what was left out (mm²): each pair of edges made one, its length
    /// bounded by its control polygon, times how far apart the two are proved to lie.
    pub area: f64,
}

/// An edge's tolerances (mm).
#[derive(Clone, Copy)]
struct Held {
    /// The record's.
    claimed: f64,
    /// The one the check holds it to, the kernel's.
    check: f64,
}

/// Two edges of a face that run together as the check sees it, and the stretch of each proved.
struct Seed {
    edges: [u32; 2],
    on: [[f64; 2]; 2],
}

/// What leaving out one face's narrow part does.
struct Cut<'t> {
    asm: Assembly<'t>,
    held: Vec<Held>,
    /// What is left of the face's loop, `None` for nothing.
    left: Option<Vec<(u32, bool)>>,
    width: f64,
    area: f64,
    /// Where each pair made one had its ends, and how far apart its two edges are proved to lie.
    places: Vec<([Vec3; 4], f64)>,
}

/// One try at a face with these splits.
enum Tried<'t> {
    /// Some splits served nothing that goes: these are the ones that did.
    Fewer(Vec<(u32, f64)>),
    Made(Box<Cut<'t>>),
    Nothing,
}

/// A use of the face's loop, as the loop walks it.
struct Walk {
    edge: u32,
    forward: bool,
    ends: [u32; 2],
    at: [Vec3; 2],
}

/// `record` with the narrow parts of its faces left out (module docs), none wider than `most` (mm),
/// or `None` where it has none that is proved. `check` is, for each edge of `record`, the
/// tolerance SMLib's check holds it to (the kernel's: half the record's, or more where attaching a
/// trim raised it). `trims` makes the pcurves with no closed form.
///
/// # Errors
/// The assembly's refusal of the record read back or without those parts, and a cancelled read.
pub fn without_narrow_parts(record: &Brep, check: &[f64], most: f64, trims: Option<&dyn Trims>) -> R<Option<NarrowPartsLeftOut>> {
    if check.len() != record.edges.len() {
        return Ok(None);
    }
    let Some((mut asm, mut shells, kind)) = read_back(record, trims)? else { return Ok(None) };
    // One for each edge of the assembly: a seam the reading back added is as exact as the body.
    let mut held: Vec<Held> = asm
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| Held {
            claimed: record.edges.get(i).map_or(e.tolerance, |e| e.tolerance),
            check: check.get(i).copied().unwrap_or(0.5 * e.tolerance),
        })
        .collect();
    let mut gone: HashSet<usize> = HashSet::new();
    let (mut shortened, mut width, mut area) = (0, 0.0f64, 0.0);
    let mut places = Vec::new();
    for fi in 0..record.faces.len() {
        go_on()?;
        let Some(cut) = cut(&asm, &held, fi, most)? else { continue };
        let Cut { asm: made, held: now, left, width: w, area: a, places: at } = *cut;
        (asm, held) = (made, now);
        width = width.max(w);
        area += a;
        places.extend(at);
        match left {
            None => {
                gone.insert(fi);
            }
            Some(chain) => {
                shortened += 1;
                let face = asm.faces.get_mut(fi).ok_or("face reference")?;
                face.loops = vec![Bound::Edges(chain)];
                face.outer = None;
            }
        }
    }
    if gone.is_empty() && shortened == 0 {
        return Ok(None);
    }
    let left_out = gone.len();
    asm.drop_faces(&gone, &mut shells)?;
    let solid = asm.finish(0, String::new(), shells, kind)?;
    let face_source = solid.face_origin.iter().map(|&o| usize::try_from(o).map_err(|_| "face reference".to_string())).collect::<R<Vec<_>>>()?;
    // The finish's own repairs neither drop a face more nor cut one in two, and every face is
    // still on its surface.
    let mut seen = HashSet::new();
    let same = face_source.len() + left_out == record.faces.len()
        && face_source.iter().all(|&f| seen.insert(f))
        && solid
            .brep
            .faces
            .iter()
            .zip(&face_source)
            .all(|(made, &f)| record.faces.get(f).is_some_and(|was| same_surface(&was.surface, &made.surface)));
    if !same || !kernel::record_stays_clear(&solid.brep, record, &places)? {
        return Ok(None);
    }
    Ok(Some(NarrowPartsLeftOut { brep: solid.brep, face_source, left_out, shortened, width, area }))
}

/// Whether `made` is the surface `was`: a spline to its last control point, any other by its kind
/// (the finish may turn a round face's frame).
fn same_surface(was: &BSurface, made: &BSurface) -> bool {
    match was {
        BSurface::Spline { .. } | BSurface::RationalSpline { .. } => was == made,
        _ => std::mem::discriminant(was) == std::mem::discriminant(made),
    }
}

/// `record` read back into an assembly, each face's origin and each edge's index its index in the
/// record, its shells and what they make. `None` for a record with wires, a face used on both its
/// sides or by no shell, and for one with a surface this cannot give back as it was: a face on a
/// surface of revolution, a blend, a swept wall, a ball patch or a singular torus is built from
/// its NURBS net alone (as `exact_of` gives it), which would leave the whole record with plain
/// splines where those were, on faces far from any narrow part too.
fn read_back<'t>(record: &Brep, trims: Option<&'t dyn Trims>) -> R<Option<(Assembly<'t>, Vec<Vec<(u32, bool)>>, Kind)>> {
    let mut side: Vec<Option<bool>> = vec![None; record.faces.len()];
    let mut listed = Vec::with_capacity(record.shells.len());
    for s in &record.shells {
        let Shell::Faces { faces, wires } = s else { return Ok(None) };
        if !wires.is_empty() {
            return Ok(None);
        }
        for f in faces {
            let slot = side.get_mut(f.face as usize).ok_or("face reference")?;
            if slot.is_some_and(|was| was != f.forward) {
                return Ok(None);
            }
            *slot = Some(f.forward);
        }
        listed.push(faces.iter().map(|f| f.face).collect::<Vec<u32>>());
    }
    let mut asm = Assembly::new(record.tolerance, trims).cones_as_stored();
    for v in &record.vertices {
        let i = asm.add_vertex(v.point)?;
        if let Some(x) = asm.vertices.get_mut(i as usize) {
            x.tolerance = x.tolerance.max(v.tolerance);
        }
    }
    // Whether each edge runs as the record's does.
    let mut along = Vec::with_capacity(record.edges.len());
    for (i, e) in record.edges.iter().enumerate() {
        // An interval on a conic's NURBS form is not one on the conic: the vertices say.
        let (made, runs) = if e.nurbs.is_some() {
            asm.add_edge_on(i as u64, e.curve.clone(), e.vertices)?
        } else {
            asm.add_edge(i as u64, e.curve.clone(), e.interval, e.vertices)?
        };
        // The faces below name their edges by the record's index.
        if made as usize != i {
            return Ok(None);
        }
        if let Some(x) = asm.edges.get_mut(made as usize) {
            x.tolerance = x.tolerance.max(e.tolerance);
        }
        along.push(runs);
    }
    let mut turned_faces = Vec::with_capacity(record.faces.len());
    for (i, f) in record.faces.iter().enumerate() {
        // As `exact_of` gives a record's face on its label: the loops about the label's natural
        // normal. A face it would give on its net is refused (above).
        let net = crate::write::topology::as_form(f, record.tolerance);
        let turns = if f.nurbs.is_some() && !net { solidcore_ops::label::form_turns(f) } else { Some(false) };
        let Some(turned) = turns.filter(|_| !net) else { return Ok(None) };
        let surface = f.surface.clone();
        let pcurves_hold = f.nurbs.is_none();
        let mut bounds = Vec::with_capacity(f.loops.len());
        let mut pcurves = Vec::new();
        for l in &f.loops {
            match l {
                Loop::Edges { edges } => {
                    let mut uses = Vec::with_capacity(edges.len());
                    let mut given = Vec::with_capacity(edges.len());
                    for u in edges {
                        let runs = *along.get(u.edge as usize).ok_or("edge reference")?;
                        uses.push((u.edge, (u.forward != turned) == runs));
                        let own = pcurves_hold && record.edges.get(u.edge as usize).is_some_and(|e| e.nurbs.is_none());
                        given.push(own.then(|| (*u.pcurve).clone()));
                    }
                    if turned {
                        uses.reverse();
                        given.reverse();
                    }
                    bounds.push(Bound::Edges(uses));
                    pcurves.push(given);
                }
                Loop::Vertex { vertex } => bounds.push(Bound::Vertex(*vertex)),
            }
        }
        let forward = side.get(i).copied().flatten().map(|s| s != turned);
        let Some(forward) = forward else { return Ok(None) };
        if pcurves.iter().flatten().any(Option::is_some) {
            asm.add_face_with_pcurves(i as u64, surface, bounds, None, forward, pcurves)?;
        } else {
            asm.add_face(i as u64, surface, bounds, None, forward)?;
        }
        turned_faces.push(forward);
    }
    let shells = listed
        .iter()
        .map(|s| s.iter().map(|&f| turned_faces.get(f as usize).map(|&forward| (f, forward)).ok_or("face reference")).collect::<Result<Vec<_>, _>>())
        .collect::<Result<Vec<_>, _>>()?;
    let bounded: Vec<_> = record.regions.iter().skip(1).collect();
    let kind = match bounded.as_slice() {
        [solid] if !solid.void && record.shells.len() == 1 => Kind::Solid,
        [solid, voids @ ..] if !solid.void && voids.iter().all(|r| r.void) && solid.shells.len() == record.shells.len() && solid.shells.len() > 1 => {
            Kind::Voids
        }
        _ => Kind::Model,
    };
    Ok(Some((asm, shells, kind)))
}

/// Union-find root of `v`.
fn root(parent: &HashMap<u32, u32>, mut v: u32) -> u32 {
    while let Some(&p) = parent.get(&v) {
        if p == v {
            break;
        }
        v = p;
    }
    v
}

/// The edges of face `fi`'s one loop, in order.
fn loop_of<'s>(asm: &'s Assembly<'_>, fi: usize) -> Option<&'s [(u32, bool)]> {
    match asm.faces.get(fi)?.loops.as_slice() {
        [Bound::Edges(es)] => Some(es),
        _ => None,
    }
}

/// An upper bound on the length of `curve` over `[t0, t1]`: a spline's control polygon bounds it.
/// `None` for a curve with no such bound here.
fn length_at_most(curve: &BCurve, [t0, t1]: [f64; 2]) -> Option<f64> {
    let polygon = |points: &[[f64; 3]]| {
        points
            .windows(2)
            .map(|w| match w {
                [a, b] => Vec3::from(*a).dist(Vec3::from(*b)),
                _ => 0.0,
            })
            .sum::<f64>()
    };
    match curve {
        BCurve::Line { start, end } => Some((t1 - t0).abs() * Vec3::from(*start).dist(Vec3::from(*end))),
        BCurve::Circle { radius, .. } => Some((t1 - t0).abs() * radius.abs()),
        BCurve::Ellipse { radii: [a, b], .. } => Some((t1 - t0).abs() * a.abs().max(b.abs())),
        BCurve::Spline { points, .. } | BCurve::Polyline { points } => Some(polygon(points)),
        BCurve::RationalSpline { homogeneous, .. } => {
            let points = homogeneous.iter().map(|&[x, y, z, w]| (w > 0.0).then(|| [x / w, y / w, z / w])).collect::<Option<Vec<_>>>()?;
            Some(polygon(&points))
        }
        BCurve::SurfaceIntersection { .. } => None,
    }
}

/// The seeds (module docs) among the edges `es` of one face's loop.
fn seeds(asm: &Assembly<'_>, held: &[Held], es: &[(u32, bool)]) -> R<Vec<Seed>> {
    let check = |e: u32| held.get(e as usize).map_or(0.0, |h| h.check);
    let mut made = Vec::with_capacity(es.len());
    for &(e, _) in es {
        let edge = asm.edges.get(e as usize).ok_or("edge reference")?;
        let (Some(near), Ok(eval)) = (CurveNearest::new(&edge.curve, edge.interval), CurveEval::new(&edge.curve)) else { continue };
        let [t0, t1] = edge.interval;
        let (Some(p), Some(q)) = (eval.point(t0), eval.point(t1)) else { continue };
        made.push((e, edge, near, eval, [p, q]));
    }
    let mut found = Vec::new();
    for (i, (a, x, near_x, eval_x, ends_x)) in made.iter().enumerate() {
        for (b, y, near_y, eval_y, ends_y) in made.iter().skip(i + 1) {
            go_on()?;
            let t = check(*a).max(check(*b));
            let ([x0, x1], [y0, y1]) = (x.interval, y.interval);
            // Each end of one that lies on the other: the two parameters there.
            let mut feet = Vec::with_capacity(4);
            for (s, &p) in x.interval.into_iter().zip(ends_x) {
                if let Some((u, d)) = near_y.nearest(p, t)
                    && d <= t
                {
                    feet.push([s, u.max(y0).min(y1)]);
                }
            }
            for (u, &p) in y.interval.into_iter().zip(ends_y) {
                if let Some((s, d)) = near_x.nearest(p, t)
                    && d <= t
                {
                    feet.push([s.max(x0).min(x1), u]);
                }
            }
            let span =
                |of: &dyn Fn(&[f64; 2]) -> f64| feet.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], f| [lo.min(of(f)), hi.max(of(f))]);
            let on = [span(&|&[s, _]| s), span(&|&[_, u]| u)];
            let [on_x, on_y] = on;
            // Longer than a point on both (and so finite: there are feet).
            let long =
                |eval: &CurveEval, [lo, hi]: [f64; 2]| lo < hi && matches!((eval.point(lo), eval.point(hi)), (Some(p), Some(q)) if p.dist(q) > t);
            if long(eval_x, on_x) && long(eval_y, on_y) && matches!(kernel::curves_within(&x.curve, on_x, &y.curve, on_y, t), Ok(Some(true))) {
                found.push(Seed { edges: [*a, *b], on });
            }
        }
    }
    Ok(found)
}

/// Where an edge of `edges` runs past one of the vertices `verts` within `limit`: the edge and its
/// parameter there.
fn runs_past(asm: &Assembly<'_>, edges: &[u32], verts: &[u32], limit: f64) -> R<Vec<(u32, f64)>> {
    let mut past: Vec<(u32, f64)> = Vec::new();
    for &e in edges {
        go_on()?;
        let edge = asm.edges.get(e as usize).ok_or("edge reference")?;
        let [a, b] = edge.vertices;
        let ends = [Vec3::from(asm.point(a)?), Vec3::from(asm.point(b)?)];
        let (Some(near), Ok(eval)) = (CurveNearest::new(&edge.curve, edge.interval), CurveEval::new(&edge.curve)) else { continue };
        let [t0, t1] = edge.interval;
        for &v in verts {
            if v == a || v == b {
                continue;
            }
            let Some((s, d)) = near.nearest(Vec3::from(asm.point(v)?), limit) else { continue };
            if !(d <= limit && t0 < s && s < t1) {
                continue;
            }
            let Some(q) = eval.point(s) else { continue };
            if ends.iter().all(|x| x.dist(q) > limit) {
                past.push((e, s));
            }
        }
    }
    // Each edge's splits from its far end back, so the parameters before them hold.
    past.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    past.dedup();
    Ok(past)
}

/// What leaving out the narrow part of face `fi` does (module docs), made on a copy; `None` where
/// it has none that is proved. A face with no seed is not copied.
fn cut<'t>(asm: &Assembly<'t>, held: &[Held], fi: usize, most: f64) -> R<Option<Box<Cut<'t>>>> {
    let Some(es) = loop_of(asm, fi) else { return Ok(None) };
    if es.len() < 2 || es.len() > MOST_USES {
        return Ok(None);
    }
    let mut edges: Vec<u32> = es.iter().map(|u| u.0).collect();
    edges.sort_unstable();
    edges.dedup();
    // A seam's two uses are no narrow part.
    if edges.len() != es.len() {
        return Ok(None);
    }
    let largest = edges.iter().fold(0.0f64, |a, &e| a.max(held.get(e as usize).map_or(0.0, |h| h.claimed)));
    // A face whose edges are as exact as the body is stays, however narrow.
    if !(largest > asm.tol) {
        return Ok(None);
    }
    let limit = (REACH * largest).min(most);
    let seeds = seeds(asm, held, es)?;
    if seeds.is_empty() {
        return Ok(None);
    }
    let mut verts = Vec::new();
    for &e in &edges {
        for v in asm.edges.get(e as usize).ok_or("edge reference")?.vertices {
            if !verts.contains(&v) {
                verts.push(v);
            }
        }
    }
    let mut past = runs_past(asm, &edges, &verts, limit)?;
    // Each further try has fewer splits.
    loop {
        match attempt(asm, held, fi, &past, &seeds, limit)? {
            Tried::Fewer(used) if used.len() < past.len() => past = used,
            Tried::Made(cut) => return Ok(Some(cut)),
            Tried::Fewer(_) | Tried::Nothing => return Ok(None),
        }
    }
}

/// Makes `v` and `w` one class, both listed in `parent`.
fn join(parent: &mut HashMap<u32, u32>, v: u32, w: u32) {
    let (rv, rw) = (root(parent, v), root(parent, w));
    let (lo, hi) = (rv.min(rw), rv.max(rw));
    parent.entry(lo).or_insert(lo);
    parent.insert(hi, lo);
}

/// [`cut`] of face `fi` with the edges split at `past`.
fn attempt<'t>(asm: &Assembly<'t>, held: &[Held], fi: usize, past: &[(u32, f64)], seeds: &[Seed], limit: f64) -> R<Tried<'t>> {
    let mut asm = asm.clone();
    let mut held = held.to_vec();
    // The edge each piece was cut from, and the vertex each split made.
    let mut from_edge: HashMap<u32, u32> = HashMap::new();
    let mut made_at = Vec::with_capacity(past.len());
    for &(e, s) in past {
        let edge = asm.edges.get(e as usize).ok_or("edge reference")?.clone();
        let [t0, t1] = edge.interval;
        if !(t0 < s && s < t1) {
            continue;
        }
        let q = CurveEval::new(&edge.curve)?.point(s).ok_or("edge point")?;
        let own = *held.get(e as usize).ok_or("edge reference")?;
        let n = asm.add_vertex([q.x, q.y, q.z])?;
        if let Some(x) = asm.vertices.get_mut(n as usize) {
            x.tolerance = x.tolerance.max(own.claimed);
        }
        made_at.push((n, (e, s)));
        let [a, b] = edge.vertices;
        let new = index(asm.edges.len())?;
        // Each piece is measured anew as the body is finished.
        let mut rest = edge.clone();
        (rest.interval, rest.vertices, rest.tolerance, rest.form) = ([s, t1], [n, b], asm.tol, None);
        asm.edges.push(rest);
        held.push(own);
        from_edge.insert(new, from_edge.get(&e).copied().unwrap_or(e));
        let tol = asm.tol;
        let kept = asm.edges.get_mut(e as usize).ok_or("edge reference")?;
        (kept.interval, kept.vertices, kept.tolerance, kept.form) = ([t0, s], [a, n], tol, None);
        for face in &mut asm.faces {
            for l in &mut face.loops {
                let Bound::Edges(es) = l else { continue };
                let mut uses = Vec::with_capacity(es.len() + 1);
                for &(x, forward) in es.iter() {
                    match (x == e, forward) {
                        (true, true) => uses.extend([(e, true), (new, true)]),
                        (true, false) => uses.extend([(new, false), (e, false)]),
                        _ => uses.push((x, forward)),
                    }
                }
                *es = uses;
            }
        }
    }

    let es = loop_of(&asm, fi).ok_or("face reference")?.to_vec();
    let mut walk = Vec::with_capacity(es.len());
    for &(edge, forward) in &es {
        let [a, b] = asm.edges.get(edge as usize).ok_or("edge reference")?.vertices;
        let ends = if forward { [a, b] } else { [b, a] };
        let [p, q] = ends;
        walk.push(Walk { edge, forward, ends, at: [Vec3::from(asm.point(p)?), Vec3::from(asm.point(q)?)] });
    }
    // The pairs: each with whether it is taken.
    let mut candidates = Vec::new();
    for (i, x) in walk.iter().enumerate() {
        for y in walk.iter().skip(i + 1) {
            go_on()?;
            let ([p, q], [r, s]) = (x.at, y.at);
            let opposite = p.dist(s) <= limit && q.dist(r) <= limit && p.dist(q) > limit && r.dist(s) > limit;
            let against = x.forward == y.forward;
            if opposite && asm.edges_together(x.edge, y.edge, limit)?.is_some() && asm.edges_alongside(x.edge, y.edge, against, limit)? {
                candidates.push((x, y, false));
            }
        }
    }
    // Whether a seed lies in these two: of the edges they were cut from, on the stretches proved.
    let seeded = |a: u32, b: u32| -> bool {
        let on = |piece: u32, edge: u32, [lo, hi]: [f64; 2]| {
            from_edge.get(&piece).copied().unwrap_or(piece) == edge
                && asm
                    .edges
                    .get(piece as usize)
                    .is_some_and(|x| x.interval.first().is_some_and(|&t0| t0 < hi) && x.interval.last().is_some_and(|&t1| lo < t1))
        };
        seeds.iter().any(|s| {
            let ([e, f], [on_e, on_f]) = (s.edges, s.on);
            (on(a, e, on_e) && on(b, f, on_f)) || (on(b, e, on_e) && on(a, f, on_f))
        })
    };
    // The pairs a seed lies in, and those joined to them end to end; their ends made one.
    let mut parent: HashMap<u32, u32> = HashMap::new();
    let mut grew = true;
    while grew {
        grew = false;
        for (x, y, taken) in &mut candidates {
            if *taken || !(seeded(x.edge, y.edge) || x.ends.iter().chain(&y.ends).any(|v| parent.contains_key(v))) {
                continue;
            }
            *taken = true;
            grew = true;
            let ([p, q], [r, s]) = (x.ends, y.ends);
            join(&mut parent, p, s);
            join(&mut parent, q, r);
        }
    }
    if parent.is_empty() {
        return Ok(Tried::Nothing);
    }
    // A split whose vertex is no end of a pair taken stays unmade: the face is as it was there.
    let used: Vec<(u32, f64)> = made_at.iter().filter(|(n, _)| parent.contains_key(n)).map(|&(_, at)| at).collect();
    if used.len() < past.len() {
        return Ok(Tried::Fewer(used));
    }
    let merged: HashMap<u32, u32> = parent.keys().map(|&v| (v, root(&parent, v))).filter(|(v, r)| v != r).collect();
    let mut width = 0.0f64;
    for (&v, &r) in &merged {
        let apart = Vec3::from(asm.point(v)?).dist(Vec3::from(asm.point(r)?));
        // A chain of near vertices is not one point.
        if apart > limit {
            return Ok(Tried::Nothing);
        }
        width = width.max(apart);
    }
    let class = |v: u32| merged.get(&v).copied().unwrap_or(v);

    // The edges that join the two sides of the pairs taken.
    let mut short = Vec::new();
    for w in &walk {
        let [p, q] = w.ends;
        if p != q && class(p) == class(q) {
            if !asm.edge_length_within(w.edge, limit)? {
                return Ok(Tried::Nothing);
            }
            short.push(w.edge);
        }
    }
    let mut uses: HashMap<u32, Vec<usize>> = HashMap::new();
    for (gi, f) in asm.faces.iter().enumerate() {
        for l in &f.loops {
            if let Bound::Edges(es) = l {
                for &(e, _) in es {
                    uses.entry(e).or_default().push(gi);
                }
            }
        }
    }
    // The one other face of an edge of this one.
    let beside = |e: u32| match uses.get(&e).map(Vec::as_slice) {
        Some(&[x, y]) if x == fi && y != fi => Some(y),
        Some(&[x, y]) if y == fi && x != fi => Some(x),
        _ => None,
    };
    let mut pairs = Vec::new();
    let mut places = Vec::new();
    let mut paired = HashSet::new();
    let mut area = 0.0;
    for &(x, y, taken) in &candidates {
        if !taken {
            continue;
        }
        let (a, b) = (x.edge, y.edge);
        let [p, q] = x.ends;
        // Three edges together, or a pair whose ends come to one point, is no strip.
        if !paired.insert(a) || !paired.insert(b) || class(p) == class(q) {
            return Ok(Tried::Nothing);
        }
        match (beside(a), beside(b)) {
            (Some(f), Some(g)) if f != g => {}
            _ => return Ok(Tried::Nothing),
        }
        // The least width the two are proved within, to a few halvings.
        let (mut lo, mut apart) = (0.0, limit);
        for _ in 0..WIDTH_HALVINGS {
            go_on()?;
            let mid = 0.5 * (lo + apart);
            if asm.edges_together(a, b, mid)?.is_some() {
                apart = mid;
            } else {
                lo = mid;
            }
        }
        let edge = asm.edges.get(a as usize).ok_or("edge reference")?;
        let Some(length) = length_at_most(&edge.curve, edge.interval) else { return Ok(Tried::Nothing) };
        width = width.max(apart);
        area += length * apart;
        let ([p, q], [r, s]) = (x.at, y.at);
        places.push(([p, q, r, s], apart));
        pairs.push(Pair { kept: a, gone: b, against: x.forward == y.forward, apart });
    }
    // No other edge is made to run from a vertex to itself, and no other loop is left without an
    // edge ([`Assembly::sliver`]'s conditions).
    let short_set: HashSet<u32> = short.iter().copied().collect();
    for (e, x) in asm.edges.iter().enumerate() {
        let e = index(e)?;
        let [a, b] = x.vertices;
        if !short_set.contains(&e) && a != b && class(a) == class(b) && uses.contains_key(&e) {
            return Ok(Tried::Nothing);
        }
    }
    for (gi, f) in asm.faces.iter().enumerate() {
        if gi != fi && f.loops.iter().any(|l| matches!(l, Bound::Edges(es) if !es.is_empty() && es.iter().all(|(e, _)| short_set.contains(e)))) {
            return Ok(Tried::Nothing);
        }
    }
    let kept: HashSet<u32> = pairs.iter().map(|p| p.kept).collect();
    // The edge that stays is held to what either was.
    for p in &pairs {
        let gone = *held.get(p.gone as usize).ok_or("edge reference")?;
        let stays = held.get_mut(p.kept as usize).ok_or("edge reference")?;
        (stays.claimed, stays.check) = (stays.claimed.max(gone.claimed), stays.check.max(gone.check));
    }
    asm.apply(&Collapse { face: usize::MAX, short, merged: merged.clone(), wide: true, pairs });
    cover_vertices(&mut asm, &merged)?;

    // What is left of the loop, as one closed chain.
    let rest: Vec<(u32, bool)> = loop_of(&asm, fi).ok_or("face reference")?.iter().copied().filter(|(e, _)| !kept.contains(e)).collect();
    let ends = |(e, forward): (u32, bool)| -> R<[u32; 2]> {
        let [a, b] = asm.edges.get(e as usize).ok_or("edge reference")?.vertices;
        Ok(if forward { [a, b] } else { [b, a] })
    };
    let mut next: HashMap<u32, (u32, bool)> = HashMap::new();
    for &u in &rest {
        let [from, _] = ends(u)?;
        if next.insert(from, u).is_some() {
            return Ok(Tried::Nothing);
        }
    }
    let left = match rest.first() {
        None => None,
        Some(&first) => {
            let [start, _] = ends(first)?;
            let mut chain = Vec::new();
            let mut u = first;
            loop {
                chain.push(u);
                let [_, to] = ends(u)?;
                if to == start {
                    break;
                }
                let Some(&n) = next.get(&to) else { return Ok(Tried::Nothing) };
                if chain.len() >= rest.len() {
                    return Ok(Tried::Nothing);
                }
                u = n;
            }
            // Two or more chains: the narrow part joins two areas of the face, which stays.
            if chain.len() != rest.len() {
                return Ok(Tried::Nothing);
            }
            // Two edges within the width of each other enclose nothing.
            if let [(a, _), (b, _)] = chain.as_slice()
                && asm.edges_together(*a, *b, limit)?.is_some()
            {
                return Ok(Tried::Nothing);
            }
            Some(chain)
        }
    };
    Ok(Tried::Made(Box::new(Cut { asm, held, left, width, area, places })))
}

/// Each vertex others were made one with covers the ends of the edges that now meet there, by the
/// margin the kernel's check asks ([`CHECKED_GAP_FACTOR`]).
fn cover_vertices(asm: &mut Assembly<'_>, merged: &HashMap<u32, u32>) -> R<()> {
    let reps: HashSet<u32> = merged.values().copied().collect();
    let mut gaps: HashMap<u32, f64> = HashMap::new();
    for edge in &asm.edges {
        if !edge.vertices.iter().any(|v| reps.contains(v)) {
            continue;
        }
        let eval = CurveEval::new(&edge.curve)?;
        for (t, v) in edge.interval.into_iter().zip(edge.vertices) {
            if reps.contains(&v) {
                let gap = eval.point(t).ok_or("edge point")?.dist(Vec3::from(asm.point(v)?));
                let most = gaps.entry(v).or_insert(0.0);
                *most = most.max(gap);
            }
        }
    }
    for (v, gap) in gaps {
        if let Some(x) = asm.vertices.get_mut(v as usize) {
            x.tolerance = x.tolerance.max((CHECKED_GAP_FACTOR * gap).min(MAX_TOLERANCE));
        }
    }
    Ok(())
}
