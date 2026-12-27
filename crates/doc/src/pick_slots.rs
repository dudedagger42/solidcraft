//! Which pick of a feature each of its bodies comes from (#42077).
//!
//! An Extrude, a Patch and an Extract Faces make a body for each profile or face picked. Named by
//! counting the bodies that come out, the later ones move up a name when an edit makes one drop
//! out, and a feature that names one of them acts on another body. With
//! `Feature::names_by_pick` each body keeps the name slot of its pick, and the slot of a pick that
//! makes no body stays empty (`ModelState::pattern_left_out`). An edit of the picks moves each
//! name with its pick ([`Feature::follow_picks`]).

use crate::{Feature, FeatureKind, ModelState, Operation, Position, ProfileSel, Result, SidedCurve, SolvedSketch, Touching, WholeProfileBoundary};
use solidcraft_geom::prelude::*;
use solidcraft_kernel::Body;

/// The name slot of each body a feature makes, in the order it makes them, and the slots of the
/// picks that make none.
pub(crate) struct PickSlots {
    slots: Vec<usize>,
    left_out: Vec<usize>,
}

impl PickSlots {
    /// `slots` for the bodies of a feature with `picks` picks.
    fn new(slots: Vec<usize>, picks: usize) -> Self {
        let used: std::collections::HashSet<usize> = slots.iter().copied().collect();
        let left_out = (0..picks).filter(|k| !used.contains(k)).collect();
        Self { slots, left_out }
    }

    /// `bodies` put in the order of their slots, with the slots: the names are stored in that order.
    pub(crate) fn sorted<T>(&self, bodies: Vec<T>) -> (Vec<T>, Vec<usize>) {
        let mut both: Vec<(usize, T)> = self.slots.iter().copied().zip(bodies).collect();
        both.sort_by_key(|(slot, _)| *slot);
        let (slots, bodies) = both.into_iter().unzip();
        (bodies, slots)
    }

    /// Keep the empty slots of feature `f` with the state, so its names are stored past them.
    pub(crate) fn note(self, f: &Feature, st: &mut ModelState) {
        st.pattern_left_out.remove(&f.id);
        if !self.left_out.is_empty() {
            st.pattern_left_out.insert(f.id, self.left_out);
        }
    }
}

/// The sketch profiles feature `f` makes a body of each, and how many bodies it makes besides, one
/// for each other pick. `None` for a feature that takes no such picks.
fn profile_picks(f: &Feature) -> Option<(u64, &ProfileSel, usize)> {
    match &f.kind {
        // A thin wall runs along curves, and a cut makes no bodies of its own.
        FeatureKind::Extrude { sketch, profiles, operation: Operation::NewBody | Operation::Join, thin: None, .. }
            if f.touching != Touching::OneBody =>
        {
            Some((sketch.0, profiles, 0))
        }
        FeatureKind::Patch { sketch: Some(sketch), profiles, profiles_3d, edges, .. } => {
            Some((sketch.0, profiles, profiles_3d.len() + usize::from(!edges.is_empty())))
        }
        _ => None,
    }
}

/// The faces an Extract Faces takes out, each picked by a point.
fn face_picks(f: &Feature) -> Option<&[crate::Position]> {
    match &f.kind {
        FeatureKind::Unstitch { faces, edges, .. } if edges.is_empty() => Some(faces),
        _ => None,
    }
}

/// The 3D loops a Patch fills.
fn loop_picks(f: &Feature) -> Option<&[usize]> {
    match &f.kind {
        FeatureKind::Patch { profiles_3d, .. } => Some(profiles_3d),
        _ => None,
    }
}

/// One pick of a feature, as it is stored.
enum Pick<'a> {
    /// The curves of a loop, with the side of each where that is stored.
    Curves(Vec<&'a str>, Vec<&'a SidedCurve>),
    Sided(Vec<&'a SidedCurve>),
    Whole(&'a WholeProfileBoundary),
    /// An entry of a mixed list in another form.
    Other(&'a ProfileSel),
    Loop3d(&'a [String], usize),
    Index3d(usize),
    /// The edges a Patch fills: one fill, whichever they are.
    Edges,
    Face(&'a Position),
}

impl Pick<'_> {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Curves(a, a_sides), Self::Curves(b, b_sides)) => a == b && (a_sides.is_empty() || b_sides.is_empty() || a_sides == b_sides),
            (Self::Sided(a), Self::Sided(b)) => a == b,
            (Self::Whole(a), Self::Whole(b)) => a == b,
            (Self::Other(a), Self::Other(b)) => a == b,
            (Self::Loop3d(a, i), Self::Loop3d(b, j)) => a == b && i == j,
            (Self::Index3d(a), Self::Index3d(b)) => a == b,
            (Self::Edges, Self::Edges) => true,
            (Self::Face(a), Self::Face(b)) => a == b,
            _ => false,
        }
    }
}

/// Pick `i` of the profiles `selection` names one by one.
fn profile_pick(selection: &ProfileSel, i: usize) -> Option<Pick<'_>> {
    fn sorted<T: Ord>(mut list: Vec<T>) -> Vec<T> {
        list.sort_unstable();
        list
    }
    Some(match selection {
        ProfileSel::Curves { loops, sides, .. } => {
            let curves = sorted(loops.get(i)?.iter().map(String::as_str).collect());
            Pick::Curves(curves, sorted(sides.get(i).into_iter().flatten().collect()))
        }
        ProfileSel::SidedCurves { loops } => Pick::Sided(sorted(loops.get(i)?.iter().collect())),
        ProfileSel::WholeBoundaries { profiles } => Pick::Whole(profiles.get(i)?),
        ProfileSel::Mixed { picks } => {
            let pick = picks.get(i)?;
            match pick.pick_count() {
                Some(1) => profile_pick(pick, 0)?,
                _ => Pick::Other(pick),
            }
        }
        _ => return None,
    })
}

/// The picks of a feature in the order of their name slots, each with what it takes in the model
/// now: profiles of the solved sketch, or a face. `None` for a pick that takes nothing there.
struct Listed<'a> {
    /// The sketch or the body the picks are on: picks on another one are not the same.
    on: (u64, &'a str),
    picks: Vec<(Pick<'a>, Option<Vec<usize>>)>,
}

/// The picks of `f`, looked up in `st`, its faces only when `st` is the model it was built on
/// (`built`). `None` for a feature that does not name its picks one by one.
fn listed<'a>(f: &'a Feature, st: &ModelState, built: bool) -> Option<Listed<'a>> {
    if let Some((sketch, profiles, _)) = profile_picks(f) {
        let count = match profiles {
            ProfileSel::Indices { indices } if indices.is_empty() => 0,
            _ => profiles.pick_count()?,
        };
        let found = st.sketch(sketch).and_then(|ss| crate::profile_refs::profiles_by_pick(ss, profiles)).and_then(Result::ok);
        let mut found = found.unwrap_or_default().into_iter();
        let mut picks = Vec::with_capacity(count);
        for i in 0..count {
            let mut now = found.next().filter(|indices| !indices.is_empty());
            if let Some(indices) = &mut now {
                indices.sort_unstable();
            }
            picks.push((profile_pick(profiles, i)?, now));
        }
        if let FeatureKind::Patch { profiles_3d, loops_3d, edges, .. } = &f.kind {
            picks.extend(profiles_3d.iter().enumerate().map(|(i, &index)| {
                let pick = match loops_3d.get(i).filter(|l| l.names(sketch, index)) {
                    Some(l) => Pick::Loop3d(&l.curves, l.nth),
                    None => Pick::Index3d(index),
                };
                (pick, None)
            }));
            if !edges.is_empty() {
                picks.push((Pick::Edges, None));
            }
        }
        return Some(Listed { on: (sketch, ""), picks });
    }
    let faces = face_picks(f).filter(|faces| !faces.is_empty())?;
    let FeatureKind::Unstitch { body, .. } = &f.kind else { return None };
    let on = st.body(&body.0).filter(|_| built);
    let picks = faces.iter().map(|at| (Pick::Face(at), on.and_then(|b| b.body.nearest_face(at.0)).map(|(_, face)| vec![face]))).collect();
    Some(Listed { on: (0, &body.0), picks })
}

/// For each of the `new` picks, the one of the `old` picks it is: stored the same, else taking the
/// same in the model. Each old pick goes to one new pick.
fn same_picks(old: &[(Pick<'_>, Option<Vec<usize>>)], new: &[(Pick<'_>, Option<Vec<usize>>)]) -> Vec<Option<usize>> {
    let mut from = vec![None; new.len()];
    let mut used = vec![false; old.len()];
    for as_stored in [true, false] {
        for ((pick, now), from) in new.iter().zip(&mut from) {
            if from.is_some() {
                continue;
            }
            let found = old
                .iter()
                .zip(&used)
                .position(|((was, was_now), used)| !*used && if as_stored { pick.same(was) } else { now.is_some() && now == was_now });
            if let Some(k) = found {
                *from = Some(k);
                if let Some(used) = used.get_mut(k) {
                    *used = true;
                }
            }
        }
    }
    from
}

/// How many bodies feature `f` makes when each of its picks makes its own; `None` where its bodies
/// are not picked one by one (all profiles, a whole text).
fn picks(f: &Feature) -> Option<usize> {
    match profile_picks(f) {
        Some((_, profiles, others)) => Some(profiles.pick_count()? + others),
        None => face_picks(f).map(<[_]>::len),
    }
}

/// Whether each pick of `f`, which made as many bodies as it has picks ([`Feature::makes_a_body_per_pick`]),
/// has a body of its own in the state `st` it left. Counted or by pick, its bodies then have the same
/// name slots.
pub fn each_pick_makes_a_body(st: &ModelState, f: &Feature) -> bool {
    let Some((sketch, profiles, _)) = profile_picks(f) else { return true };
    let Some(Ok(found)) = st.sketch(sketch).and_then(|ss| crate::profile_refs::profiles_by_pick(ss, profiles)) else { return false };
    found.iter().all(|pick| pick.len() == 1)
}

/// The slots of the `made` bodies `f` makes of its picked profiles and its other picks. `None` when
/// they cannot be told: the bodies are then counted, as without `Feature::names_by_pick`.
pub(crate) fn of_profiles(st: &ModelState, f: &Feature, made: usize) -> Option<PickSlots> {
    let (sketch, profiles, others) = profile_picks(f).filter(|_| f.names_by_pick)?;
    let ss = st.sketch(sketch)?;
    let found = crate::profile_refs::profiles_by_pick(ss, profiles)?.ok()?;
    let count = found.len() + others;
    if made == count && found.iter().all(|pick| pick.len() == 1) {
        return Some(PickSlots::new((0..count).collect(), count));
    }
    let mut slots = region_slots(ss, profiles, &found, count).ok()??;
    slots.extend(found.len()..count);
    (slots.len() == made).then(|| PickSlots::new(slots, count))
}

/// For each region the picked profiles merge into, the first pick with a profile in it. Another
/// region of the same pick (a line now cuts it in two) comes after all `count` picks.
fn region_slots(ss: &SolvedSketch, profiles: &ProfileSel, found: &[Vec<usize>], count: usize) -> Result<Option<Vec<usize>>> {
    let regions = solidcraft_sketch::merge_regions(&crate::select_profiles(ss, profiles)?);
    let mut first: Vec<Option<usize>> = vec![None; regions.len()];
    for (pick, indices) in found.iter().enumerate() {
        for profile in indices.iter().filter_map(|i| ss.profiles.get(*i)) {
            let at = profile.region.interior_point();
            if let Some(slot) = regions.iter().position(|r| r.contains(at)).and_then(|r| first.get_mut(r)) {
                slot.get_or_insert(pick);
            }
        }
    }
    let mut used = std::collections::HashSet::new();
    let mut extra = count..;
    Ok(first.into_iter().map(|pick| pick.and_then(|pick| if used.insert(pick) { Some(pick) } else { extra.next() })).collect())
}

/// The slots of the `made` faces an Extract Faces took out of `body`: each has that of the first
/// pick on it, as the kernel lists them.
pub(crate) fn of_faces(body: &Body, f: &Feature, made: usize) -> Option<PickSlots> {
    let faces = face_picks(f).filter(|_| f.names_by_pick)?;
    if made == faces.len() {
        return Some(PickSlots::new((0..made).collect(), made));
    }
    let mut seen = std::collections::HashSet::new();
    let mut slots = Vec::with_capacity(made);
    for (pick, at) in faces.iter().enumerate() {
        if seen.insert(body.nearest_face(at.0)?.1) {
            slots.push(pick);
        }
    }
    (slots.len() == made).then(|| PickSlots::new(slots, faces.len()))
}

impl Feature {
    /// Whether this feature has several picks and counts its bodies (no `names_by_pick`).
    pub fn counts_bodies_of_picks(&self) -> bool {
        !self.names_by_pick && picks(self).is_some_and(|picks| picks > 1)
    }

    /// Whether this feature is not marked `names_by_pick` and made as many bodies as it has picks,
    /// several.
    pub fn makes_a_body_per_pick(&self, made: usize) -> bool {
        self.counts_bodies_of_picks() && picks(self) == Some(made)
    }

    /// Whether an edit gave this feature other picks than `old`, the feature before it, has.
    pub fn picks_changed(&self, old: &Feature) -> bool {
        profile_picks(old) != profile_picks(self) || face_picks(old) != face_picks(self) || loop_picks(old) != loop_picks(self)
    }

    /// An edit gave this feature other picks than `old`, the feature before it: each name, with what
    /// was asked for it, moves with its pick. A new pick in the place of one taken off takes its name, and
    /// any other one gets a name no body or pick has (`taken` says which are used elsewhere). The names of the picks taken off are returned, to be kept
    /// back, so no new body gets one that later features name.
    ///
    /// `st` is the model before the feature, `built` when it is the one the feature is built on. Where
    /// the picks can't be told apart one by one (all profiles, another sketch), the names of the picks
    /// that make a body (not in `left_out`) are stored one after another, and the bodies counted.
    ///
    /// Names `given` with the edit are those of its picks, unless all after the first are still the old
    /// ones: the edit window sends the names of the old picks along with a changed first one.
    pub fn follow_picks(
        &mut self,
        old: &Feature,
        st: &ModelState,
        built: bool,
        left_out: &[usize],
        given: bool,
        taken: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let was = |(slot, name): (usize, &String)| {
            name.is_empty() || [&old.body_names, &old.requested_body_names].iter().any(|names| names.get(slot) == Some(name))
        };
        if !self.names_by_pick || given && !self.requested_body_names.iter().enumerate().skip(1).all(was) {
            return Vec::new();
        }
        let stored = old.body_names.len().max(old.requested_body_names.len());
        // For each new slot the old one whose name it takes.
        let (from, picks, one_by_one) = match (listed(old, st, built), listed(self, st, built)) {
            (Some(before), Some(after)) if before.on == after.on => {
                let mut from = same_picks(&before.picks, &after.picks);
                // A pick put in the place of one taken off replaces it, and takes its name.
                for slot in 0..from.len().min(before.picks.len()) {
                    if !from.contains(&Some(slot))
                        && let Some(was) = from.get_mut(slot)
                    {
                        was.get_or_insert(slot);
                    }
                }
                // Names past the picks are those of further regions of a pick: they stay past them.
                from.extend((before.picks.len()..stored).map(Some));
                (from, before.picks.len(), Some(after.picks.len()))
            }
            _ if left_out.is_empty() => return Vec::new(),
            _ => ((0..stored).filter(|slot| !left_out.contains(slot)).map(Some).collect(), stored, None),
        };
        let first = self.body_names.first().filter(|name| given && !name.is_empty()).cloned();
        // A new pick is numbered after the first name.
        let base = first.clone().or_else(|| old.body_names.first().cloned()).filter(|name| !name.is_empty());
        let number = |to: usize| to.saturating_add(1).max(2);
        let used = |name: &String| old.body_names.contains(name) || old.requested_body_names.contains(name) || taken(name);
        // One added past the others is numbered so without a stored name, where that name is free.
        let counted = |to: usize| to >= stored && !base.as_ref().is_some_and(|base| used(&format!("{base} ({})", number(to))));
        let unmoved = from.iter().enumerate().all(|(to, was)| was.map_or_else(|| counted(to), |was| was == to))
            && (0..picks.min(stored)).all(|slot| from.contains(&Some(slot)));
        if unmoved {
            return Vec::new();
        }
        let moved =
            |names: &[String]| -> Vec<String> { from.iter().map(|was| was.and_then(|k| names.get(k)).cloned().unwrap_or_default()).collect() };
        let mut names = moved(&old.body_names);
        let mut asked = moved(&old.requested_body_names);
        // A changed name the window sends is for the first body.
        for (list, first) in [(&mut names, &first), (&mut asked, &self.requested_body_names.first().filter(|_| given).cloned())] {
            if let (Some(slot), Some(first)) = (list.first_mut(), first) {
                slot.clone_from(first);
            }
        }
        if let (Some(count), Some(base)) = (one_by_one, base) {
            for to in 0..count {
                if from.get(to).is_some_and(Option::is_some) {
                    continue;
                }
                let start = number(to);
                let tries = names.len().saturating_add(old.body_names.len()).saturating_add(10_000);
                let free = (start..start.saturating_add(tries)).map(|n| format!("{base} ({n})")).find(|name| !names.contains(name) && !used(name));
                if let (Some(slot), Some(free)) = (names.get_mut(to).filter(|name| name.is_empty()), free) {
                    *slot = free;
                }
            }
        }
        let freed = if one_by_one.is_some() {
            let gone = (0..picks).filter(|slot| !from.contains(&Some(*slot))).filter_map(|slot| old.body_names.get(slot));
            gone.filter(|name| !name.is_empty() && !names.contains(name)).cloned().collect()
        } else {
            self.names_by_pick = false;
            Vec::new()
        };
        while names.last().is_some_and(String::is_empty) {
            names.pop();
        }
        self.body_names = names;
        self.requested_body_names = Self::requests(&asked);
        freed
    }
}
