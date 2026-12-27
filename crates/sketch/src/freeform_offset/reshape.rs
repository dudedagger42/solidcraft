//! A chain offset rebuilt at a distance where it has other curves than it holds (#31417): the
//! curves that are still there keep their ids, the others are added and removed. A curve that
//! returns where one was lost gets that one's id back (#41904).
//!
//! Which stretch of the plain offset a curve covers does not depend on the distance, so a fit at
//! the distance the curves were made at says which of the new fit's curves each one is.
use std::collections::{BTreeMap, BTreeSet};

use super::{End, Fit, Fitted, Mode, Out, Raw, Run, Src, crossings, samples, shape_changed, smooth_fitted, spline_kind};
use crate::freeform_offset::lost::LostOffsetCurve;
use crate::freeform_offset::{FreeformChainOffset, OffsetCurveKind, Result, bad};
use crate::{ConstraintKind, CurveKind, LinkSource, Sketch, SketchPatternKind};
use cad_values::Vec2;

/// Where a curve of the new fit goes: the points it takes from the held curves (`None`: a new
/// one is added).
struct Plan<'a> {
    out: &'a Out,
    /// The held curve (by place in the record) this curve is.
    mate: Option<usize>,
    /// The lost curve this one is, returned.
    lost: Option<LostOffsetCurve>,
    /// Its junctions.
    start: usize,
    end: usize,
    interior: Vec<Option<usize>>,
    centre: Option<usize>,
}

/// How much of the plain offset two runs both cover, in piece parameters.
fn overlap(a: &[(usize, f64, f64)], b: &[(usize, f64, f64)]) -> f64 {
    a.iter().flat_map(|(p, from, to)| b.iter().filter(move |(q, ..)| q == p).map(move |(_, f, t)| (to.min(*t) - from.max(*f)).max(0.0))).sum()
}

/// How much of the plain offset `run` covers. Its pieces don't overlap each other.
fn length(run: &Run) -> f64 {
    run.iter().map(|(_, from, to)| to - from).sum()
}

/// Which old curve, held or lost, each new one is: one of the same kind on the same stretch, the
/// most alike first, ties by order. `ids` are the old ones' ids.
///
/// A distance can split one curve in two, or make one of two. Where there is room for both a part
/// and the curve it was split from, each has its own. Of parts that are one curve now, the curve is
/// the one made first, whichever is longer: that one was there before the split.
fn pair(new: &[(&Out, &Run)], old: &[(Option<OffsetCurveKind>, &Run)], ids: &[&str]) -> Vec<Option<usize>> {
    let lengths: Vec<f64> = old.iter().map(|(_, was)| length(was)).collect();
    // How much each new curve shares with each old one, and how alike the two are, up to 1.
    let mut shared: Vec<(f64, f64, usize, usize)> = Vec::new();
    for (j, (out, run)) in new.iter().enumerate() {
        for (i, ((kind, was), whole)) in old.iter().zip(&lengths).enumerate() {
            let common = if *kind == Some(out.kind()) { overlap(run, was) } else { 0.0 };
            if common > 1e-9 {
                shared.push((common / (length(run) + whole - common), common, j, i));
            }
        }
    }
    shared.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    let mut mates: Vec<Option<usize>> = vec![None; new.len()];
    let mut taken = vec![false; old.len()];
    for &(_, _, j, i) in &shared {
        if let (Some(mate), Some(taken)) = (mates.get_mut(j), taken.get_mut(i))
            && mate.is_none()
            && !*taken
        {
            *mate = Some(i);
            *taken = true;
        }
    }
    // An old curve left over whose stretch another took, which can be on a new one left over too.
    // Each round places one more new curve.
    loop {
        let mut spare: Vec<Option<usize>> = vec![None; old.len()];
        for &(_, _, j, i) in &shared {
            if let Some(spare) = spare.get_mut(i).filter(|spare| spare.is_none() && mates.get(j) == Some(&None)) {
                *spare = Some(j);
            }
        }
        let moved = shared.iter().find_map(|&(_, _, j, k)| {
            let i = mates.get(j).copied().flatten().filter(|_| taken.get(k) == Some(&false))?;
            Some((j, k, spare.get(i).copied().flatten()?, i))
        });
        let Some((j, k, free, i)) = moved else { break };
        for (new, old) in [(j, k), (free, i)] {
            if let Some(mate) = mates.get_mut(new) {
                *mate = Some(old);
            }
        }
        if let Some(taken) = taken.get_mut(k) {
            *taken = true;
        }
    }
    let age = |i: usize| ids.get(i).map(|id| (id.len(), *id));
    let most = |common: f64, i: usize| lengths.get(i).is_some_and(|whole| common >= 0.5 * whole);
    let mut on_mate = vec![0.0; new.len()];
    for &(_, common, j, i) in &shared {
        if let Some(on) = on_mate.get_mut(j).filter(|_| mates.get(j) == Some(&Some(i))) {
            *on = common;
        }
    }
    for &(_, common, j, k) in &shared {
        let (Some(slot), Some(on)) = (mates.get_mut(j), on_mate.get_mut(j)) else { continue };
        let Some(i) = slot.filter(|_| taken.get(k) == Some(&false)) else { continue };
        let (Some((_, mate)), Some((_, part))) = (old.get(i), old.get(k)) else { continue };
        // Ids of one prefix are numbered as they are made.
        let parts = most(common, k) && most(*on, i) && age(k) < age(i);
        if parts && overlap(part, mate) <= 0.1 * length(part).min(length(mate)) {
            (*slot, *on) = (Some(k), common);
            for (old, now) in [(k, true), (i, false)] {
                if let Some(taken) = taken.get_mut(old) {
                    *taken = now;
                }
            }
        }
    }
    mates
}

impl Sketch {
    /// The new distance's fit in `mode`, holding no curve's form.
    fn refit(&self, raw: &Raw, mode: Mode) -> Result<Vec<Fitted>> {
        if mode == Mode::Smooth
            && let Ok(fitted) = smooth_fitted(raw, Fit::Exact, &[])
        {
            return Ok(fitted);
        }
        let fit = if mode == Mode::Legacy { Fit::Legacy } else { Fit::Exact };
        let us = samples(raw);
        let pts = us.iter().map(|u| raw.point(*u)).collect::<Result<Vec<_>>>()?;
        let crossings = crossings(raw, &us, &pts)?;
        self.kept_curves(raw, &us, &crossings, fit, &[])
    }

    /// Rebuild `record`, whose curves (`held`) are not the ones its offset has at its distance
    /// `raw`, from the ones it had at `previous`. Everything that uses a curve or point the offset
    /// loses refuses it, before anything changes.
    pub(super) fn reshape_chain_offset(
        &mut self,
        record: &FreeformChainOffset,
        raw: &Raw,
        order: &[(usize, bool)],
        held: &[CurveKind],
        previous: Option<f64>,
    ) -> Result<()> {
        let previous = previous.filter(|d| d.to_bits() != raw.d.to_bits()).ok_or_else(shape_changed)?;
        let was = Raw::chain(self, order, previous)?;
        let corner = |p: &Src| matches!(p, Src::Corner { .. });
        if was.pieces.len() != raw.pieces.len() || was.pieces.iter().zip(&raw.pieces).any(|(a, b)| corner(a) != corner(b)) {
            return Err(shape_changed());
        }
        let Ok(Some((old_fit, _, mode))) = self.rebuild_fit(&was, order, held) else { return Err(shape_changed()) };
        let new_fit = self.refit(raw, mode)?;
        fn flat(fitted: &[Fitted]) -> Vec<(&Out, &Run)> {
            fitted.iter().flat_map(|arc| arc.outs.iter().zip(&arc.runs)).collect()
        }
        let (old, new) = (flat(&old_fit), flat(&new_fit));
        let curves =
            record.outputs.iter().map(|id| self.curve_index(id).ok_or_else(|| bad("an offset output vanished"))).collect::<Result<Vec<_>>>()?;
        // Each held curve's end points, the way the chain runs.
        let ends = curves
            .iter()
            .zip(&old)
            .map(|(c, (out, _))| match (self.curves.get(*c).map(|c| &c.kind), out) {
                (Some(CurveKind::Spline { pts, .. }), _) => pts.first().copied().zip(pts.last().copied()).ok_or_else(shape_changed),
                (Some(CurveKind::Line { a, b }), _) => Ok((*a, *b)),
                (Some(CurveKind::Arc { a, b, .. }), Out::Arc { sweep, .. }) => Ok(if *sweep >= 0.0 { (*a, *b) } else { (*b, *a) }),
                _ => Err(shape_changed()),
            })
            .collect::<Result<Vec<_>>>()?;
        let mut remembered = self.lost_curves_of(record).to_vec();
        let lost_runs = LostOffsetCurve::runs(&remembered, raw);
        let was_kinds = held.iter().map(OffsetCurveKind::of).zip(old.iter().map(|(_, run)| *run));
        let known: Vec<_> = was_kinds.chain(remembered.iter().map(|curve| Some(curve.kind)).zip(&lost_runs)).collect();
        let ids: Vec<&str> = record.outputs.iter().chain(remembered.iter().map(|curve| &curve.id)).map(String::as_str).collect();
        let held_mate = |mate: &Option<usize>| mate.filter(|i| *i < held.len());
        let mut found = pair(&new, &known, &ids);
        if !found.iter().any(|mate| held_mate(mate).is_some()) {
            // One held curve at least stays, for what names the offset by it.
            found = pair(&new, known.get(..held.len()).unwrap_or(&known), &ids);
        }
        let mates: Vec<Option<usize>> = found.iter().map(held_mate).collect();
        if mates.iter().all(Option::is_none) {
            return Err(shape_changed());
        }
        // The curves that return where the offset lost one, and have its id again.
        let returned: Vec<Option<LostOffsetCurve>> = found
            .iter()
            .filter(|mate| held_mate(mate).is_none())
            .map(|mate| remembered.get(mate.and_then(|i| i.checked_sub(held.len()))?).cloned())
            .collect();
        remembered.retain(|curve| !returned.iter().flatten().any(|back| back.id == curve.id));

        // The junctions of the new curves, shared as `add_fitted` shares them.
        let mut junctions: Vec<Vec2> = Vec::new();
        let mut corners: BTreeMap<usize, usize> = BTreeMap::new();
        let mut plans: Vec<Plan> = Vec::with_capacity(new.len());
        let mut mate = mates.iter();
        let mut returned = returned.into_iter();
        for arc in &new_fit {
            let mut junction = |end: End, at: Vec2, junctions: &mut Vec<Vec2>| {
                let mut add = || {
                    junctions.push(at);
                    junctions.len() - 1
                };
                match end {
                    End::Crossing(i) => *corners.entry(i).or_insert_with(add),
                    End::Free | End::Seam => add(),
                }
            };
            let (first, _) = arc.outs.first().map(Out::ends).ok_or_else(|| bad("empty offset arc"))?;
            let arc_start = junction(arc.start, first, &mut junctions);
            let mut start = arc_start;
            for (k, out) in arc.outs.iter().enumerate() {
                let (_, at) = out.ends();
                let end = if k + 1 < arc.outs.len() {
                    junction(End::Free, at, &mut junctions)
                } else if arc.end == End::Seam {
                    arc_start
                } else {
                    junction(arc.end, at, &mut junctions)
                };
                let interior = match out {
                    Out::Spline { nodes, .. } => vec![None; nodes.len().saturating_sub(2)],
                    _ => Vec::new(),
                };
                let mate = mate.next().copied().flatten();
                let lost = if mate.is_none() { returned.next().flatten() } else { None };
                plans.push(Plan { out, mate, lost, start, end, interior, centre: None });
                start = end;
            }
        }

        // The old points the new curves take. A junction whose curves agree on one takes it
        // first, so that an unchanged corner keeps its point.
        let mut wanted: Vec<Vec<usize>> = vec![Vec::new(); junctions.len()];
        for plan in &plans {
            let Some(&(a, b)) = plan.mate.and_then(|i| ends.get(i)) else { continue };
            for (junction, point) in [(plan.start, a), (plan.end, b)] {
                if let Some(list) = wanted.get_mut(junction) {
                    list.push(point);
                }
            }
        }
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        let mut at_junction: Vec<Option<usize>> = vec![None; junctions.len()];
        for agreed in [true, false] {
            for (list, slot) in wanted.iter().zip(&mut at_junction) {
                if slot.is_none() && (!agreed || list.windows(2).all(|w| w[0] == w[1])) {
                    *slot = list.iter().copied().find(|p| !taken.contains(p));
                    taken.extend(*slot);
                }
            }
        }
        for plan in &mut plans {
            let Some(kind) = plan.mate.and_then(|i| curves.get(i)).and_then(|c| self.curves.get(*c)).map(|c| &c.kind) else { continue };
            match kind {
                CurveKind::Spline { pts, .. } => {
                    let mut reuse = pts.iter().skip(1).take(pts.len().saturating_sub(2)).copied().filter(|p| !taken.contains(p)).collect::<Vec<_>>();
                    reuse.truncate(plan.interior.len());
                    taken.extend(reuse.iter().copied());
                    for (slot, point) in plan.interior.iter_mut().zip(reuse) {
                        *slot = Some(point);
                    }
                }
                CurveKind::Arc { c, .. } => {
                    plan.centre = Some(*c).filter(|c| !taken.contains(c));
                    taken.extend(plan.centre);
                }
                _ => {}
            }
        }

        let kept: BTreeSet<usize> = plans.iter().filter_map(|p| p.mate.and_then(|i| curves.get(i).copied())).collect();
        let removed: Vec<usize> = curves.iter().copied().filter(|c| !kept.contains(c)).collect();
        let gone: BTreeSet<usize> =
            curves.iter().filter_map(|c| self.curves.get(*c)).flat_map(|c| c.kind.point_ids()).filter(|p| *p != 0 && !taken.contains(p)).collect();
        self.check_offset_loses_nothing_used(record, &curves, &removed, &gone)?;

        // The curves that go are remembered. The ids that return are free from here; the others
        // stay kept, so no new curve takes one.
        for (i, (_, run)) in old.iter().enumerate() {
            let Some(curve) = curves.get(i).filter(|c| removed.contains(c)).and_then(|c| self.curves.get(*c)) else { continue };
            remembered.extend(LostOffsetCurve::new(&was, curve, run));
        }
        for kept in &mut self.lost_offset_curves {
            kept.curves.retain(|curve| !plans.iter().any(|plan| plan.lost.as_ref().is_some_and(|back| back.id == curve.id)));
        }

        // A curve that returns has the line type it had. A new one is a construction or centreline
        // curve where all the offset's curves are.
        let all = |is: fn(&crate::Curve) -> bool| curves.iter().filter_map(|c| self.curves.get(*c)).all(is);
        let (construction, centerline) = (all(|c| c.construction), all(|c| c.centerline));
        let points = at_junction
            .iter()
            .zip(&junctions)
            .map(|(point, at)| match point {
                Some(point) => Ok(*point),
                None => self.add_point(*at, None),
            })
            .collect::<Result<Vec<_>>>()?;
        let mut outputs = Vec::with_capacity(plans.len());
        for plan in &plans {
            let start = *points.get(plan.start).ok_or_else(|| bad("offset junction out of range"))?;
            let end = *points.get(plan.end).ok_or_else(|| bad("offset junction out of range"))?;
            self.hold_point(start, plan.out.ends().0);
            self.hold_point(end, plan.out.ends().1);
            let kind = match plan.out {
                Out::Spline { nodes, periodic, knots, .. } => {
                    let mut pts = vec![start];
                    for (point, at) in plan.interior.iter().zip(nodes.iter().skip(1)) {
                        let point = match point {
                            Some(point) => *point,
                            None => self.add_point(*at, None)?,
                        };
                        self.hold_point(point, *at);
                        pts.push(point);
                    }
                    pts.push(end);
                    spline_kind(pts, *periodic, knots)
                }
                Out::Arc { center, sweep, .. } => {
                    let c = match plan.centre {
                        Some(c) => c,
                        None => self.add_point(*center, None)?,
                    };
                    self.hold_point(c, *center);
                    // Sketch arcs run counter-clockwise from `a` to `b`.
                    if *sweep >= 0.0 { CurveKind::Arc { c, a: start, b: end } } else { CurveKind::Arc { c, a: end, b: start } }
                }
                Out::Line { .. } => CurveKind::Line { a: start, b: end },
            };
            let curve = match plan.mate.and_then(|i| curves.get(i).copied()) {
                Some(curve) => {
                    if let Some(held) = self.curves.get_mut(curve) {
                        held.kind = kind;
                    }
                    curve
                }
                None => {
                    let id = plan.lost.as_ref().map(|back| back.id.as_str()).filter(|id| !self.id_taken(id));
                    let curve = self.add_curve(kind, id)?;
                    if let Some(added) = self.curves.get_mut(curve) {
                        (added.construction, added.centerline, added.infinite) =
                            plan.lost.as_ref().map_or((construction, centerline, false), |back| (back.construction, back.centerline, back.infinite));
                    }
                    curve
                }
            };
            outputs.push(self.curves.get(curve).ok_or_else(|| bad("an offset output vanished"))?.id.clone());
        }

        // The record first, then the dimension: removing a curve drops what still names it.
        let mut updated = record.clone();
        updated.outputs = outputs;
        let held_record = self.freeform_chain_offsets.iter_mut().find(|r| r.outputs == record.outputs);
        held_record.ok_or_else(|| bad("an offset association vanished"))?.outputs.clone_from(&updated.outputs);
        self.move_chain_outputs(&updated, &new_fit)?;
        let lost: BTreeSet<String> = removed.iter().filter_map(|c| self.curves.get(*c)).map(|c| c.id.clone()).collect();
        let survivor = plans.iter().zip(&updated.outputs).find(|(plan, _)| plan.mate.is_some()).map(|(_, id)| id.clone());
        let survivor = survivor.ok_or_else(shape_changed)?;
        for constraint in &mut self.constraints {
            if let ConstraintKind::OffsetDistance { output, .. } = &mut constraint.kind
                && lost.contains(output.as_str())
            {
                output.clone_from(&survivor);
            }
        }
        self.drop_curves(&removed);
        self.remove_points(&gone.into_iter().collect::<Vec<_>>());
        self.keep_lost_curves(record, &survivor, remembered);
        Ok(())
    }

    /// Refuse, naming it, when something uses a curve (`removed`) or point (`gone`) that the
    /// offset `record`, of the curves `curves`, is about to lose.
    fn check_offset_loses_nothing_used(
        &self,
        record: &FreeformChainOffset,
        curves: &[usize],
        removed: &[usize],
        gone: &BTreeSet<usize>,
    ) -> Result<()> {
        let refuse = |lost: String, user: String| {
            Err(bad(&format!("at this distance the offset loses {lost}, which {user}; remove that or break the offset")))
        };
        // Every lost curve and point by id, as it is named in the refusal.
        let lost: BTreeMap<&str, String> = removed
            .iter()
            .filter_map(|c| self.curves.get(*c))
            .map(|c| (c.id.as_str(), format!("`{}`", c.id)))
            .chain(gone.iter().filter_map(|p| self.points.get(*p)).map(|p| (p.id.as_str(), format!("point `{}`", p.id))))
            .collect();
        let named = |id: &str| lost.get(id).cloned();
        let curve_name = |c: usize| removed.contains(&c).then(|| self.curves.get(c).and_then(|c| named(&c.id))).flatten();
        let point_name = |p: usize| self.points.get(p).filter(|_| gone.contains(&p)).and_then(|p| named(&p.id));
        for constraint in &self.constraints {
            if matches!(&constraint.kind, ConstraintKind::OffsetDistance { output, .. } if record.outputs.contains(output)) {
                continue;
            }
            let (points, lines) = constraint.kind.indices();
            if let Some(what) = lines.into_iter().find_map(curve_name).or_else(|| points.into_iter().find_map(point_name)) {
                return refuse(what, format!("`{}` uses", constraint.id));
            }
        }
        for (index, curve) in self.curves.iter().enumerate() {
            if curves.contains(&index) {
                continue;
            }
            let what = curve.kind.point_ids().into_iter().find_map(point_name).or_else(|| curve.spline_guide_owner().and_then(named));
            if let Some(what) = what {
                return refuse(what, format!("`{}` uses", curve.id));
            }
        }
        for pattern in &self.patterns {
            let mut ids: Vec<&String> = pattern.entities.iter().collect();
            match &pattern.kind {
                SketchPatternKind::Circular { center, .. } => ids.push(center),
                SketchPatternKind::Rectangular { direction, direction2, .. } => ids.extend(direction.iter().chain(direction2)),
            }
            for instance in &pattern.instances {
                ids.extend(&instance.curves);
                ids.extend(instance.points.iter().flat_map(|(a, b)| [a, b]));
            }
            if let Some(what) = ids.into_iter().find_map(|id| named(id)) {
                return refuse(what, format!("pattern `{}` uses", pattern.id));
            }
        }
        for group in &self.groups {
            let open = group.open.iter().flat_map(|o| o.outside.iter().chain(&o.points).chain(&o.own));
            let mut ids = group
                .curves
                .iter()
                .chain([&group.axis])
                .chain(group.points.iter().map(|(p, _)| p))
                .chain(group.radii.iter().map(|(c, _)| c))
                .chain(&group.loose)
                .chain(open);
            if let Some(what) = ids.find_map(|id| named(id)) {
                return refuse(what, format!("group {} uses", group.label()));
            }
        }
        if let Some(what) = self.equations.iter().find_map(|e| named(&e.curve)) {
            return refuse(what, "an equation places".to_string());
        }
        for curve in removed.iter().filter_map(|c| self.curves.get(*c)) {
            if let Some((what, link)) = curve.link.as_ref().and_then(|link| named(&curve.id).zip(Some(link))) {
                return refuse(what, format!("link `{link}` owns"));
            }
        }
        for point in gone.iter().filter_map(|p| self.points.get(*p)) {
            if let Some((what, link)) = point.link.as_ref().and_then(|link| named(&point.id).zip(Some(link))) {
                return refuse(what, format!("link `{link}` owns"));
            }
        }
        for link in &self.links {
            if let LinkSource::Text { style, .. } = &link.source
                && let Some(what) = style.path.as_deref().and_then(named)
            {
                return refuse(what, format!("the text `{}` runs along", link.id));
            }
        }
        let sources = self
            .offsets
            .iter()
            .flat_map(|o| o.sources.iter().map(|(id, _)| id))
            .chain(self.freeform_offsets.iter().map(|o| &o.source))
            .chain(self.freeform_chain_offsets.iter().flat_map(|o| o.sources.iter().map(|(id, _)| id)));
        for source in sources {
            if let Some(what) = named(source) {
                return refuse(what, "another offset follows".to_string());
            }
        }
        Ok(())
    }
}
