//! Curves and edges on their own: the curves of a file's geometric sets that no edge uses, and
//! the edges of its wireframe models that no face uses. The import takes solids and surfaces, so
//! these are left out, and it says so.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::p21::{Entity, Exchange, Param};
use super::usable_identifier;

/// How many names a message gives, and how many characters of each.
const NAMES: usize = 3;
const NAME_CHARS: usize = 60;

/// The curve entities a geometric set may list (a complex instance says `CURVE` itself).
const CURVES: &[&str] = &[
    "LINE",
    "CIRCLE",
    "ELLIPSE",
    "PARABOLA",
    "HYPERBOLA",
    "CLOTHOID",
    "POLYLINE",
    "B_SPLINE_CURVE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "BEZIER_CURVE",
    "UNIFORM_CURVE",
    "QUASI_UNIFORM_CURVE",
    "TRIMMED_CURVE",
    "COMPOSITE_CURVE",
    "OFFSET_CURVE_3D",
    "CURVE_REPLICA",
    "SURFACE_CURVE",
    "SEAM_CURVE",
    "INTERSECTION_CURVE",
    "BOUNDED_CURVE",
    "BOUNDED_SURFACE_CURVE",
];

/// How the note on free curves ends; [`is_curve_note`] knows it by this.
const CURVES_LEFT_OUT: &str = " not imported: curves that belong to no face or edge can't be imported yet";
const EDGES_LEFT_OUT: &str = " not imported: edges that belong to no face can't be imported yet";

const EDGE_BASED: &str = "EDGE_BASED_WIREFRAME_MODEL";
const SHELL_BASED: &str = "SHELL_BASED_WIREFRAME_MODEL";

/// Whether a warning is the note on free curves (not the one on loose edges).
pub(super) fn is_curve_note(warning: &str) -> bool {
    warning.ends_with(CURVES_LEFT_OUT)
}

/// Whether a warning is the note on loose edges.
pub(super) fn is_edge_note(warning: &str) -> bool {
    warning.ends_with(EDGES_LEFT_OUT)
}

/// How many of a kind are left out, and the first names the file gives them.
struct Counted {
    count: usize,
    names: Vec<String>,
    /// Whether there are names beyond these.
    more: bool,
}

impl Counted {
    /// `2 free curve(s) ("A", "B")`.
    fn text(&self, what: &str) -> String {
        let count = self.count;
        if self.names.is_empty() {
            return format!("{count} {what}(s)");
        }
        let more = if self.more { ", …" } else { "" };
        let names: Vec<String> = self.names.iter().map(|n| format!("\"{n}\"")).collect();
        format!("{count} {what}(s) ({}{more})", names.join(", "))
    }
}

/// What the import leaves out because it is no part of a solid or a surface.
pub(super) struct Unimported {
    curves: Option<Counted>,
    edges: Option<Counted>,
    /// Whether the representations hold no geometry but curves, points and wireframe models.
    only: bool,
}

impl Unimported {
    /// The warnings that say what is left out.
    pub(super) fn notes(&self) -> Vec<String> {
        let curves = self.curves.as_ref().map(|c| format!("{}{CURVES_LEFT_OUT}", c.text("free curve")));
        let edges = self.edges.as_ref().map(|e| format!("{}{EDGES_LEFT_OUT}", e.text("loose edge")));
        curves.into_iter().chain(edges).collect()
    }

    /// Why a file holding nothing else gives no bodies; `None` when it holds other geometry, or
    /// nothing is left out.
    pub(super) fn refusal(&self) -> Option<String> {
        let found = [(&self.curves, "free curve"), (&self.edges, "loose edge")];
        let (kinds, counted): (Vec<String>, Vec<String>) =
            found.iter().filter_map(|(c, what)| c.as_ref().map(|c| (format!("{what}s"), c.text(what)))).unzip();
        (self.only && !kinds.is_empty())
            .then(|| format!("the file holds only {}, which can't be imported yet: {}", kinds.join(" and "), counted.join(", ")))
    }
}

/// The free curves of the geometric sets, and the loose edges of the wireframe models, that the
/// representations `reps` (each one's id and items) list. A set or model that no representation
/// lists (an annotation's drawing) is not looked at. A curve that an edge uses is that edge's,
/// not a free one, and an edge that a face uses is not a loose one. A model, set or edge the file
/// marks `invisible` is not something the user misses. `product` names the product whose shape a
/// representation is.
pub(super) fn find<'a>(
    ex: &Exchange,
    reps: impl Iterator<Item = (u64, &'a [u64])>,
    invisible: &HashSet<u64>,
    product: impl FnMut(u64) -> Option<String>,
) -> Unimported {
    let mut listed_by: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new(); // item → the representations
    for (rep, items) in reps {
        for &item in items {
            listed_by.entry(item).or_default().insert(rep);
        }
    }
    let mut curves: BTreeMap<u64, u64> = BTreeMap::new(); // curve → the first set listing it
    let mut models: Vec<(u64, BTreeSet<u64>)> = Vec::new();
    let mut only = true;
    for (set, reps) in listed_by {
        let Some(e) = ex.get(set) else { continue };
        if wireframe_kind(e).is_some() {
            if !invisible.contains(&set) {
                models.push((set, reps));
            }
            continue;
        }
        if !(e.has("GEOMETRIC_SET") || e.has("GEOMETRIC_CURVE_SET")) {
            only &= is_point(e) || holds_no_geometry(e);
            continue;
        }
        // A complex instance keeps the list in its `GEOMETRIC_SET` record, without the name.
        for id in listed(e, "GEOMETRIC_SET") {
            let Some(item) = ex.get(id) else { continue };
            if item.has("CURVE") || CURVES.contains(&item.name()) {
                curves.entry(id).or_insert(set);
            } else if !is_point(item) {
                only = false;
            }
        }
    }
    Unimported { curves: free_curves(ex, curves), edges: loose_edges(ex, &models, invisible, product), only }
}

/// Those of `curves` (each with the set listing it) that no edge uses.
fn free_curves(ex: &Exchange, mut curves: BTreeMap<u64, u64>) -> Option<Counted> {
    if curves.is_empty() {
        return None;
    }
    for id in edge_curves(ex) {
        curves.remove(&id);
    }
    if curves.is_empty() {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    for (&curve, &set) in &curves {
        if names.len() == NAMES {
            break;
        }
        if let Some(name) = [curve, set].into_iter().find_map(|id| given_name(ex.get(id)?))
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    let more = curves.len() > names.len() && names.len() == NAMES;
    Some(Counted { count: curves.len(), names, more })
}

/// The edges of the wireframe `models` (each with the representations listing it) that no face
/// uses, each counted once. A name is that of an object, not of an edge: the model's, else its
/// edge set's or wire shell's, else that of a product `product` names (one that is nothing but
/// such edges and curves).
fn loose_edges(
    ex: &Exchange,
    models: &[(u64, BTreeSet<u64>)],
    invisible: &HashSet<u64>,
    mut product: impl FnMut(u64) -> Option<String>,
) -> Option<Counted> {
    if true || models.is_empty() {
        return None;
    }
    let of_faces = face_edges(ex);
    let mut seen: HashSet<u64> = HashSet::new();
    // Each list is read once, however many models or shells name it.
    let mut walked: HashSet<u64> = HashSet::new();
    let mut names: Vec<String> = Vec::new();
    let mut more = false;
    for (model, reps) in models {
        let Some(m) = ex.get(*model) else { continue };
        let Some(kind) = wireframe_kind(m) else { continue };
        for set in listed(m, kind) {
            if invisible.contains(&set) || !walked.insert(set) {
                continue;
            }
            let Some(s) = ex.get(set) else { continue };
            // An edge-based model lists edge sets; a shell-based one wire shells (and vertex
            // shells, which hold no edge), whose loops list the edges.
            let (lists, record): (Vec<u64>, &str) = if kind == EDGE_BASED {
                (vec![set], "CONNECTED_EDGE_SET")
            } else if s.has("WIRE_SHELL") {
                (listed(s, "WIRE_SHELL").filter(|l| !invisible.contains(l) && walked.insert(*l)).collect(), "EDGE_LOOP")
            } else {
                continue;
            };
            let mut fresh = false;
            for list in lists {
                let Some(list) = ex.get(list) else { continue };
                for id in listed(list, record).filter(|id| !invisible.contains(id)) {
                    if let Some(edge) = edge_of(ex, id)
                        && !invisible.contains(&edge)
                        && !of_faces.contains(&edge)
                    {
                        fresh |= seen.insert(edge);
                    }
                }
            }
            if fresh
                && !more
                && let Some(name) = [*model, set]
                    .into_iter()
                    .find_map(|id| given_name(ex.get(id)?))
                    .or_else(|| reps.iter().find_map(|&rep| usable_name(&product(rep)?)))
                && !names.contains(&name)
            {
                if names.len() < NAMES {
                    names.push(name);
                } else {
                    more = true;
                }
            }
        }
    }
    (!seen.is_empty()).then_some(Counted { count: seen.len(), names, more })
}

/// Whether a representation's item draws nothing but edges, curves and points: a product of such
/// items alone is the object its loose edges are, so its name is theirs.
pub(super) fn draws_only_curves(ex: &Exchange, item: u64) -> bool {
    let Some(e) = ex.get(item) else { return true };
    if wireframe_kind(e).is_some() {
        return true;
    }
    if e.has("GEOMETRIC_SET") || e.has("GEOMETRIC_CURVE_SET") {
        return listed(e, "GEOMETRIC_SET").all(|id| ex.get(id).is_none_or(|i| is_point(i) || i.has("CURVE") || CURVES.contains(&i.name())));
    }
    // A mapped item places another representation, which can hold a solid.
    is_point(e) || (holds_no_geometry(e) && e.name() != "MAPPED_ITEM")
}

fn wireframe_kind(e: &Entity) -> Option<&'static str> {
    [EDGE_BASED, SHELL_BASED].into_iter().find(|kind| e.has(kind))
}

/// The references an entity lists: its second attribute, or in a complex instance the first of
/// the `record` that holds the list, which leaves out the name.
fn listed<'a>(e: &'a Entity, record: &str) -> impl Iterator<Item = u64> + use<'a> {
    let list = if e.is_complex() { e.record(record).and_then(|p| p.first()) } else { e.params().get(1) };
    list.and_then(Param::as_list).into_iter().flatten().filter_map(Param::as_ref_id)
}

/// The `EDGE_CURVE` that `id` is, or that it orients.
fn edge_of(ex: &Exchange, mut id: u64) -> Option<u64> {
    // A file can orient an oriented edge, or make one orient itself: a few steps are enough.
    for _ in 0..4 {
        let e = ex.get(id)?;
        match e.name() {
            "EDGE_CURVE" => return Some(id),
            "ORIENTED_EDGE" => id = e.params().get(3).and_then(Param::as_ref_id)?,
            _ => return None,
        }
    }
    None
}

/// The edges the loops of the file's face bounds use.
fn face_edges(ex: &Exchange) -> HashSet<u64> {
    let mut used = HashSet::new();
    let mut loops = HashSet::new();
    for bound in ex.entities.values().filter(|e| matches!(e.name(), "FACE_BOUND" | "FACE_OUTER_BOUND")) {
        let Some(id) = bound.params().get(1).and_then(Param::as_ref_id).filter(|id| loops.insert(*id)) else { continue };
        let Some(edge_loop) = ex.get(id).filter(|l| l.name() == "EDGE_LOOP") else { continue };
        used.extend(listed(edge_loop, "EDGE_LOOP").filter_map(|id| edge_of(ex, id)));
    }
    used
}

fn is_point(e: &Entity) -> bool {
    e.has("POINT") || e.name().ends_with("POINT")
}

/// Whether a representation's item places or describes something and draws nothing itself.
fn holds_no_geometry(e: &Entity) -> bool {
    let name = e.name();
    name.starts_with("AXIS")
        || name.starts_with("CARTESIAN_TRANSFORMATION_OPERATOR")
        || name == "MAPPED_ITEM"
        || name.ends_with("STYLED_ITEM")
        || name.ends_with("REPRESENTATION_ITEM")
        || e.has("MEASURE_REPRESENTATION_ITEM")
}

/// The curves the file's edges lie on: each `EDGE_CURVE`'s geometry and, through trimmed,
/// surface and replica curves, the curves that one is made from.
fn edge_curves(ex: &Exchange) -> HashSet<u64> {
    let mut used = HashSet::new();
    for e in ex.entities.values().filter(|e| e.name() == "EDGE_CURVE") {
        let mut next = e.params().get(3).and_then(Param::as_ref_id);
        // A curve seen before ends the walk, so a cycle does too.
        while let Some(id) = next.filter(|id| used.insert(*id)) {
            next = ex.get(id).filter(|c| wraps_a_curve(c.name())).and_then(|c| c.params().get(1)).and_then(Param::as_ref_id);
        }
    }
    used
}

/// Whether a curve of this name is made from the curve its second attribute names.
fn wraps_a_curve(name: &str) -> bool {
    matches!(name, "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" | "BOUNDED_SURFACE_CURVE" | "TRIMMED_CURVE" | "CURVE_REPLICA")
}

/// The name the file gives an item, when it says something.
fn given_name(e: &Entity) -> Option<String> {
    let params = if e.is_complex() { e.record("REPRESENTATION_ITEM")? } else { e.params() };
    usable_name(params.first()?.as_str()?)
}

/// `name` as a message gives it, when it says something.
fn usable_name(name: &str) -> Option<String> {
    let name = name.trim();
    let name: String = name.chars().filter(|c| !c.is_control()).take(NAME_CHARS).collect();
    usable_identifier(&name).then_some(name)
}
