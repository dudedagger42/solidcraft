//! The narrow parts of a finished record's faces left out ([`without_narrow_parts`]).
//!
//! [`super::slivers`] works as a file is read, on faces narrower than the file's tolerance. An
//! edge's tolerance is raised later, to cover how far it lies off its faces, and a face (or a
//! neck or tail of one) narrower than that is two edges the body holds as coincident: SMLib's
//! check refuses it (`SmFace` test #34) and every operation after it. Here the finished record
//! is read back into an [`Assembly`], and in each face of one loop:
//!
//! * nothing is done unless the largest tolerance of the face's edges is above the record's own (they
//!   are not exact) and two edges of the face lie within the larger of their own two tolerances of
//!   each other, one of them raised: what the check refuses;
//! * the width taken is then [`REACH`] times that largest tolerance, never over the caller's limit: a
//!   part whose two sides, each held to that tolerance, meet. A strip a little wider than the
//!   refused neck it runs into goes with it, or an edge along its end keeps a stretch as short as
//!   the strip is wide, which no chamfer passes (#45615);
//! * an edge that runs past a vertex of the face within that width is split there, and the
//!   vertices of the face within that width of each other are made one;
//! * edges then between the same two vertices, proved within that width of each other over their
//!   whole spans ([`Assembly::edges_together`], [`Assembly::edges_alongside`]), are made one,
//!   and the edges no longer than it are left out ([`Assembly::apply`]);
//! * what is left of the loop is the face, one face for each closed chain left (a face kept in two
//!   parts where its narrow part joined them), and none where nothing is left.
//!
//! What is not proved stays as it is. The record is then finished as any body is.

use std::collections::{BTreeMap, HashMap, HashSet};

use solidcore_ops::pcurve::Trims;
use solidcore_record::Vec3;
use solidcore_record::brep::{Brep, Curve as BCurve, Loop, Shell};

use super::slivers::{Collapse, Pair};
use super::{Assembly, Bound, CHECKED_GAP_FACTOR, Kind, MAX_TOLERANCE, R, go_on, index};
use crate::kernel::{CurveEval, CurveNearest};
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
    /// For each face of `brep`, the face of the record given that it was. A face kept in two parts
    /// is named twice.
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

/// What leaving out one face's narrow part does.
struct Cut<'t> {
    asm: Assembly<'t>,
    claimed: Vec<f64>,
    /// The closed chains left of the face's loop.
    loops: Vec<Vec<(u32, bool)>>,
    width: f64,
    area: f64,
}

/// `record` with the narrow parts of its faces left out (module docs), none wider than `most` (mm),
/// or `None` where it has none that is proved. `trims` makes the pcurves with no closed form.
///
/// # Errors
/// The assembly's refusal of the record read back or without those parts, and a cancelled read.
pub fn without_narrow_parts(record: &Brep, most: f64, trims: Option<&dyn Trims>) -> R<Option<NarrowPartsLeftOut>> {
    let Some((mut asm, mut shells, kind)) = read_back(record, trims)? else { return Ok(None) };
    // Each edge's tolerance in the record; a piece of a split edge has its edge's.
    let mut claimed: Vec<f64> = record.edges.iter().map(|e| e.tolerance).collect();
    let mut gone: HashSet<usize> = HashSet::new();
    let (mut shortened, mut width, mut area) = (0, 0.0f64, 0.0);
    for fi in 0..record.faces.len() {
        go_on()?;
        let Some(cut) = cut(&asm, &claimed, fi, most)? else { continue };
        let Cut { asm: made, claimed: now, loops, width: w, area: a } = cut;
        (asm, claimed) = (made, now);
        width = width.max(w);
        area += a;
        let mut loops = loops.into_iter();
        let Some(first) = loops.next() else {
            gone.insert(fi);
            continue;
        };
        shortened += 1;
        let face = asm.faces.get_mut(fi).ok_or("face reference")?;
        face.loops = vec![Bound::Edges(first)];
        face.outer = None;
        let template = face.clone();
        for chain in loops {
            let new = index(asm.faces.len())?;
            let mut face = template.clone();
            face.loops = vec![Bound::Edges(chain)];
            asm.faces.push(face);
            for shell in &mut shells {
                if let Some(&(_, forward)) = shell.iter().find(|(f, _)| *f as usize == fi) {
                    shell.push((new, forward));
                }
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
    Ok(Some(NarrowPartsLeftOut { brep: solid.brep, face_source, left_out, shortened, width, area }))
}

/// `record` read back into an assembly, each face's origin and each edge's index its index in the
/// record, its shells and what they make. `None` for a record with wires, a face used on both its
/// sides or by no shell.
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
        if let Some(x) = asm.edges.get_mut(made as usize) {
            x.tolerance = x.tolerance.max(e.tolerance);
        }
        along.push(runs);
    }
    let mut turned_faces = Vec::with_capacity(record.faces.len());
    for (i, f) in record.faces.iter().enumerate() {
        // As `exact_of` gives a record's face: on its label, the loops about the label's natural
        // normal, or on its net where the label is not the face's geometry.
        let net = crate::write::topology::as_form(f, record.tolerance);
        let turns = if f.nurbs.is_some() && !net { solidcore_ops::label::form_turns(f) } else { Some(false) };
        let on_net = net || turns.is_none();
        let turned = turns.unwrap_or(false);
        let surface = match (&f.surface, f.nurbs.as_deref()) {
            (_, Some(net)) if on_net => net.clone(),
            (s, _) => s.clone(),
        };
        let pcurves_hold = f.nurbs.is_none() || on_net;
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
fn loop_of(asm: &Assembly<'_>, fi: usize) -> Option<&[(u32, bool)]> {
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

/// What leaving out the narrow part of face `fi` does (module docs), made on a copy; `None` where
/// it has none that is proved.
fn cut<'t>(asm: &Assembly<'t>, claimed: &[f64], fi: usize, most: f64) -> R<Option<Cut<'t>>> {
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
    let claim = |claimed: &[f64], e: u32| claimed.get(e as usize).copied().unwrap_or(0.0);
    let largest = edges.iter().fold(0.0f64, |a, &e| a.max(claim(claimed, e)));
    // A face whose edges are as exact as the body is stays, however narrow.
    if !(largest > asm.tol) {
        return Ok(None);
    }
    let limit = (REACH * largest).min(most);
    let mut verts = Vec::new();
    for &e in &edges {
        for v in asm.edges.get(e as usize).ok_or("edge reference")?.vertices {
            if !verts.contains(&v) {
                verts.push(v);
            }
        }
    }
    // Where an edge runs past a vertex of the face: the edge and its parameter there.
    let mut past: Vec<(u32, f64)> = Vec::new();
    for &e in &edges {
        let edge = asm.edges.get(e as usize).ok_or("edge reference")?;
        let [a, b] = edge.vertices;
        let ends = [Vec3::from(asm.point(a)?), Vec3::from(asm.point(b)?)];
        let (Some(near), Ok(eval)) = (CurveNearest::new(&edge.curve, edge.interval), CurveEval::new(&edge.curve)) else { continue };
        let [t0, t1] = edge.interval;
        for &v in &verts {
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
    let mut close = false;
    for (i, &v) in verts.iter().enumerate() {
        let p = Vec3::from(asm.point(v)?);
        for &w in verts.iter().skip(i + 1) {
            close |= p.dist(Vec3::from(asm.point(w)?)) <= limit;
        }
    }
    if past.is_empty() && !close {
        return Ok(None);
    }

    let mut asm = asm.clone();
    let mut claimed = claimed.to_vec();
    // Each edge's splits from its far end back, so the parameters before them hold.
    past.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    past.dedup();
    for (e, s) in past {
        let edge = asm.edges.get(e as usize).ok_or("edge reference")?.clone();
        let [t0, t1] = edge.interval;
        if !(t0 < s && s < t1) {
            continue;
        }
        let q = CurveEval::new(&edge.curve)?.point(s).ok_or("edge point")?;
        let own = claim(&claimed, e);
        let n = asm.add_vertex([q.x, q.y, q.z])?;
        if let Some(x) = asm.vertices.get_mut(n as usize) {
            x.tolerance = x.tolerance.max(own);
        }
        let [a, b] = edge.vertices;
        let new = index(asm.edges.len())?;
        // Each piece is measured anew as the body is finished.
        let mut rest = edge.clone();
        (rest.interval, rest.vertices, rest.tolerance, rest.form) = ([s, t1], [n, b], asm.tol, None);
        asm.edges.push(rest);
        claimed.push(own);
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
        verts.push(n);
    }

    // The vertices within the width of each other, one class each.
    verts.sort_unstable();
    let mut parent: HashMap<u32, u32> = HashMap::new();
    for (i, &v) in verts.iter().enumerate() {
        let p = Vec3::from(asm.point(v)?);
        for &w in verts.iter().skip(i + 1) {
            if p.dist(Vec3::from(asm.point(w)?)) > limit {
                continue;
            }
            let (rv, rw) = (root(&parent, v), root(&parent, w));
            if rv != rw {
                let (lo, hi) = (rv.min(rw), rv.max(rw));
                parent.insert(hi, lo);
                parent.entry(lo).or_insert(lo);
            }
        }
    }
    let merged: HashMap<u32, u32> = parent.keys().map(|&v| (v, root(&parent, v))).filter(|(v, r)| v != r).collect();
    let mut width = 0.0f64;
    for (&v, &r) in &merged {
        let apart = Vec3::from(asm.point(v)?).dist(Vec3::from(asm.point(r)?));
        // A chain of near vertices is not one point.
        if apart > limit {
            return Ok(None);
        }
        width = width.max(apart);
    }
    let class = |v: u32| merged.get(&v).copied().unwrap_or(v);

    let es = loop_of(&asm, fi).ok_or("face reference")?.to_vec();
    let mut short = Vec::new();
    let mut between: BTreeMap<[u32; 2], Vec<(u32, bool)>> = BTreeMap::new();
    for &(e, forward) in &es {
        let [a, b] = asm.edges.get(e as usize).ok_or("edge reference")?.vertices;
        let (p, q) = (class(a), class(b));
        if p == q {
            if !asm.edge_length_within(e, limit)? {
                return Ok(None);
            }
            short.push(e);
        } else {
            between.entry([p.min(q), p.max(q)]).or_default().push((e, forward));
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
    let mut seeded = false;
    let mut area = 0.0;
    for group in between.values() {
        let &[(a, forward_a), (b, forward_b)] = group.as_slice() else {
            if group.len() > 2 {
                return Ok(None);
            }
            continue;
        };
        let (ea, eb) = (asm.edges.get(a as usize).ok_or("edge reference")?, asm.edges.get(b as usize).ok_or("edge reference")?);
        let from = |v: [u32; 2], forward: bool| {
            let [p, q] = v;
            class(if forward { p } else { q })
        };
        // The two of a pair run opposite ways round the loop.
        if from(ea.vertices, forward_a) == from(eb.vertices, forward_b) {
            continue;
        }
        let ([a0, _], [b0, _]) = (ea.vertices, eb.vertices);
        let against = class(a0) != class(b0);
        if asm.edges_together(a, b, limit)?.is_none() || !asm.edges_alongside(a, b, against, limit)? {
            continue;
        }
        match (beside(a), beside(b)) {
            (Some(x), Some(y)) if x != y => {}
            _ => return Ok(None),
        }
        let own = claim(&claimed, a).max(claim(&claimed, b));
        seeded |= own > asm.tol && asm.edges_together(a, b, own.min(limit))?.is_some();
        // The least width the two are proved within, to a few halvings.
        let (mut lo, mut apart) = (0.0, limit);
        for _ in 0..WIDTH_HALVINGS {
            let mid = 0.5 * (lo + apart);
            if asm.edges_together(a, b, mid)?.is_some() {
                apart = mid;
            } else {
                lo = mid;
            }
        }
        let Some(length) = length_at_most(&ea.curve, ea.interval) else { return Ok(None) };
        width = width.max(apart);
        area += length * apart;
        pairs.push(Pair { kept: a, gone: b, against, apart });
    }
    if !seeded {
        return Ok(None);
    }
    // No other edge is made to run from a vertex to itself, and no other loop is left without an
    // edge ([`Assembly::sliver`]'s conditions).
    let short_set: HashSet<u32> = short.iter().copied().collect();
    for (e, x) in asm.edges.iter().enumerate() {
        let e = index(e)?;
        let [a, b] = x.vertices;
        if !short_set.contains(&e) && a != b && class(a) == class(b) && uses.contains_key(&e) {
            return Ok(None);
        }
    }
    for (gi, f) in asm.faces.iter().enumerate() {
        if gi != fi && f.loops.iter().any(|l| matches!(l, Bound::Edges(es) if !es.is_empty() && es.iter().all(|(e, _)| short_set.contains(e)))) {
            return Ok(None);
        }
    }
    let kept: HashSet<u32> = pairs.iter().map(|p| p.kept).collect();
    asm.apply(&Collapse { face: usize::MAX, short, merged: merged.clone(), wide: true, pairs });
    cover_vertices(&mut asm, &merged)?;

    // What is left of the loop, as closed chains.
    let left: Vec<(u32, bool)> = loop_of(&asm, fi).ok_or("face reference")?.iter().copied().filter(|(e, _)| !kept.contains(e)).collect();
    let ends = |(e, forward): (u32, bool)| -> R<[u32; 2]> {
        let [a, b] = asm.edges.get(e as usize).ok_or("edge reference")?.vertices;
        Ok(if forward { [a, b] } else { [b, a] })
    };
    let mut next: HashMap<u32, (u32, bool)> = HashMap::new();
    for &u in &left {
        let [from, _] = ends(u)?;
        if next.insert(from, u).is_some() {
            return Ok(None);
        }
    }
    let mut taken: HashSet<u32> = HashSet::new();
    let mut loops = Vec::new();
    for &first in &left {
        if taken.contains(&first.0) {
            continue;
        }
        let [start, _] = ends(first)?;
        let mut chain = Vec::new();
        let mut u = first;
        loop {
            if !taken.insert(u.0) {
                return Ok(None);
            }
            chain.push(u);
            let [_, to] = ends(u)?;
            if to == start {
                break;
            }
            let Some(&n) = next.get(&to) else { return Ok(None) };
            u = n;
        }
        // Two edges within the width of each other enclose nothing.
        if let [(a, _), (b, _)] = chain.as_slice()
            && asm.edges_together(*a, *b, limit)?.is_some()
        {
            return Ok(None);
        }
        loops.push(chain);
    }
    Ok(Some(Cut { asm, claimed, loops, width, area }))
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
