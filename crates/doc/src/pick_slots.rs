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
    /// The index of a 3D loop, with its curves and which loop of them it is where they are stored.
    Loop3d(usize, Option<(&'a [String], usize)>),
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
            (Self::Loop3d(_, Some(a)), Self::Loop3d(_, Some(b))) => a == b,
            (Self::Loop3d(a, _), Self::Loop3d(b, _)) => a == b,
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

/// The picks of `f` in the order of their name slots, with the sketch or the body they are on: picks on
/// another one are not the same. `None` for a feature that does not name its picks one by one.
fn listed(f: &Feature) -> Option<((u64, &str), Vec<Pick<'_>>)> {
    if let Some((sketch, profiles, _)) = profile_picks(f) {
        let count = match profiles {
            ProfileSel::Indices { indices } if indices.is_empty() => 0,
            _ => profiles.pick_count()?,
        };
        let mut picks = (0..count).map(|i| profile_pick(profiles, i)).collect::<Option<Vec<_>>>()?;
        if let FeatureKind::Patch { profiles_3d, loops_3d, edges, .. } = &f.kind {
            picks.extend(profiles_3d.iter().enumerate().map(|(i, &index)| {
                let stored = loops_3d.get(i).filter(|l| l.names(sketch, index));
                Pick::Loop3d(index, stored.map(|l| (l.curves.as_slice(), l.nth)))
            }));
            if !edges.is_empty() {
                picks.push(Pick::Edges);
            }
        }
        return Some(((sketch, ""), picks));
    }
    let faces = face_picks(f).filter(|faces| !faces.is_empty())?;
    let FeatureKind::Unstitch { body, .. } = &f.kind else { return None };
    Some(((0, &body.0), faces.iter().map(Pick::Face).collect()))
}

/// What each pick of `f` takes in the model `st`: profiles of the solved sketch, or a face, those only
/// where `st` is the model `f` is built on (`built`). `None` for a pick that takes nothing there, and
/// past the list for one that can't be looked up.
fn taken_now(f: &Feature, st: &ModelState, built: bool) -> Vec<Option<Vec<usize>>> {
    if let Some((sketch, profiles, _)) = profile_picks(f) {
        let found = st.sketch(sketch).and_then(|ss| crate::profile_refs::profiles_by_pick(ss, profiles)).and_then(Result::ok);
        let sorted = |mut indices: Vec<usize>| {
            indices.sort_unstable();
            Some(indices).filter(|indices| !indices.is_empty())
        };
        return found.unwrap_or_default().into_iter().map(sorted).collect();
    }
    let (Some(faces), FeatureKind::Unstitch { body, .. }) = (face_picks(f), &f.kind) else { return Vec::new() };
    let Some(body) = st.body(&body.0).filter(|_| built) else { return Vec::new() };
    faces.iter().map(|at| body.body.nearest_face(at.0).map(|(_, face)| vec![face])).collect()
}

/// For each pick `i` of `new` still without one, the first of the `old` picks left that is the `same`.
fn pair(from: &mut [Option<usize>], used: &mut [bool], same: impl Fn(usize, usize) -> bool) {
    for (i, from) in from.iter_mut().enumerate().filter(|(_, from)| from.is_none()) {
        if let Some((k, used)) = used.iter_mut().enumerate().find(|(k, used)| !**used && same(i, *k)) {
            *from = Some(k);
            *used = true;
        }
    }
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
    /// was asked for it, moves with its pick. Where the edit only put other picks in the places of
    /// some, the new ones take their names; any other new pick gets a name of its own, which no body or
    /// pick has (`taken` says which are used elsewhere). The names of the picks taken off are returned,
    /// to be kept back, so no new body gets one that later features name.
    ///
    /// `st` is the model before the feature, `built` when it is the one the feature is built on. Where
    /// the picks can't be told apart one by one (all profiles, another sketch), the names of the picks
    /// that make a body (not in `left_out`) are stored one after another, and the bodies counted.
    ///
    /// Names `given` with the edit are those of its picks, unless all after the first are the old ones:
    /// the edit window sends the names of the old picks along with a changed first one.
    pub fn follow_picks(
        &mut self,
        old: &Feature,
        st: &ModelState,
        built: bool,
        left_out: &[usize],
        given: bool,
        taken: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        if !self.names_by_pick || given && !self.asks_for_the_names_of(old) {
            return Vec::new();
        }
        let stored = old.body_names.len().max(old.requested_body_names.len());
        // For each new slot the old one whose name it takes.
        let (from, picks, one_by_one) = match (listed(old), listed(self)) {
            (Some((was_on, before)), Some((on, after))) if was_on == on => {
                let mut from = vec![None; after.len()];
                let mut used = vec![false; before.len()];
                pair(&mut from, &mut used, |i, k| after.get(i).zip(before.get(k)).is_some_and(|(is, was)| is.same(was)));
                if from.contains(&None) {
                    let (is, was) = (taken_now(self, st, built), taken_now(old, st, built));
                    pair(&mut from, &mut used, |i, k| is.get(i).is_some_and(|is| is.is_some() && Some(is) == was.get(k)));
                }
                if from.len() == before.len() && from.iter().enumerate().all(|(to, was)| was.is_none_or(|was| was == to)) {
                    from = (0..before.len()).map(Some).collect();
                }
                // Names past the picks are those of further regions of a pick: they stay past them.
                from.extend((before.len()..stored).map(Some));
                (from, before.len(), Some(after.len()))
            }
            _ if left_out.is_empty() => return Vec::new(),
            _ => ((0..stored).filter(|slot| !left_out.contains(slot)).map(Some).collect(), stored, None),
        };
        if from.len() >= stored.max(picks) && from.iter().enumerate().all(|(to, was)| *was == Some(to)) {
            return Vec::new();
        }
        let moved =
            |names: &[String]| -> Vec<String> { from.iter().map(|was| was.and_then(|k| names.get(k)).cloned().unwrap_or_default()).collect() };
        let mut names = moved(&old.body_names);
        let mut asked = moved(&old.requested_body_names);
        // A changed name the window sends is for the first body.
        let first = self.body_names.first().filter(|name| given && !name.is_empty()).cloned();
        for (list, first) in [(&mut names, &first), (&mut asked, &self.requested_body_names.first().filter(|_| given).cloned())] {
            if let (Some(slot), Some(first)) = (list.first_mut(), first) {
                slot.clone_from(first);
            }
        }
        // A pick without a name is numbered after the first one, `Pin (2)` as `Pin` is.
        let base = first.or_else(|| old.body_names.first().cloned()).filter(|name| !name.is_empty());
        if let (Some(count), Some(base)) = (one_by_one, base) {
            let base = crate::disambiguated_body_name_base(&base).unwrap_or(&base);
            let mut used: std::collections::HashSet<String> =
                [&names, &old.body_names, &old.requested_body_names].into_iter().flatten().cloned().collect();
            for (to, slot) in names.iter_mut().enumerate().take(count).filter(|(_, name)| name.is_empty()) {
                let start = to.saturating_add(1).max(2);
                let free = (start..start.saturating_add(100_000)).map(|n| format!("{base} ({n})")).find(|name| !used.contains(name) && !taken(name));
                if let Some(free) = free {
                    used.insert(free.clone());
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

    /// Whether the names asked for after the first are all those the edit window sends of `old`, the
    /// feature before the edit: what was asked for each, else the name it has, none for one too long.
    fn asks_for_the_names_of(&self, old: &Feature) -> bool {
        let has = |slot: usize| {
            let asked = old.requested_body_names.get(slot).filter(|name| !name.is_empty());
            asked.or_else(|| old.body_names.get(slot)).map_or("", String::as_str)
        };
        (1..old.body_names.len().max(self.requested_body_names.len())).all(|slot| {
            let asked = self.requested_body_names.get(slot).map_or("", String::as_str);
            asked == has(slot) || asked.is_empty() && has(slot).chars().count() > 128
        })
    }
}
