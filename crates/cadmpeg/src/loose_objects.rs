//! The objects of a FreeCAD file that an import leaves out for being loose edges (edges that
//! belong to no face), found in cadmpeg's model at either depth. Said from the model because the
//! objects are gone after it: cadmpeg writes one STEP product for the whole file, with unnamed
//! wireframe models. FreeCAD only: a Rhino file's curve objects are left to what the reader says
//! of its curves.

use std::collections::{HashMap, HashSet};

use cadmpeg_core::roxmltree;
use cadmpeg_ir::document::CadIr;

use crate::{LOOSE_BESIDE_FACES, LOOSE_OBJECTS};

/// The most of a file's `Document.xml` read for the labels of the objects to name.
const MAX_XML: u64 = 64 << 20;

/// What [`find`] found.
pub(crate) struct LooseObjects {
    /// What the import says about the shown objects, each named: those made of loose edges only,
    /// then those that have faces and loose edges beside them.
    pub(crate) notes: Vec<String>,
    /// The ids of the bodies of loose edges that are nothing to be imported: the file hides them,
    /// or they are sketches, datums and the like. (cadmpeg hides every member of a PartDesign Body,
    /// so a line drawn inside one counts as hidden too, and is not told of.) An import marks them
    /// hidden, so that no reader after it counts their edges as lost.
    pub(crate) unshown: HashSet<String>,
}

impl LooseObjects {
    /// Mark the bodies of `ir` that are nothing to be imported hidden.
    pub(crate) fn hide(&self, ir: &mut CadIr) {
        for body in &mut ir.geometry.bodies {
            if self.unshown.contains(body.id.as_str()) {
                body.visible = Some(false);
            }
        }
    }
}

/// Objects whose shapes are not something drawn to be a part of the model: sketches (which come
/// in as sketches), datums, the origin's axes and planes, and binders (references to other
/// geometry, which the import leaves out).
fn is_construction(type_name: &str) -> bool {
    matches!(
        type_name,
        "Sketcher::SketchObject"
            | "PartDesign::Plane"
            | "PartDesign::Line"
            | "PartDesign::Point"
            | "PartDesign::CoordinateSystem"
            | "App::Line"
            | "App::Plane"
            | "App::Point"
    ) || type_name.ends_with("ShapeBinder")
}

/// The loose objects of the FreeCAD file `name` (`bytes`, read as `ir`).
pub(crate) fn find(name: &str, ir: &CadIr, bytes: &[u8]) -> LooseObjects {
    let types: HashMap<String, String> = ir
        .native
        .namespace("fcstd")
        .and_then(|n| n.arenas().get("objects"))
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let object = r.field("name").and_then(|n| n.as_str().map(str::to_string))?;
            let type_name = r.field("type_name").and_then(|t| t.as_str().map(str::to_string))?;
            Some((object, type_name))
        })
        .collect();
    // A FreeCAD body's id names its object (`fcstd:model:body#<object>:...`).
    let object = |id: &str| id.strip_prefix("fcstd:model:body#").and_then(|rest| rest.split(':').next()).map(str::to_string);
    let g = &ir.geometry;
    let faced: HashSet<&str> = g.faces.iter().map(|f| f.shell.as_str()).collect();
    let body_of: HashMap<&str, &str> = g.regions.iter().map(|r| (r.id.as_str(), r.body.as_str())).collect();
    let (mut solid, mut wired): (HashSet<&str>, HashSet<&str>) = Default::default();
    for shell in &g.shells {
        let Some(&body) = body_of.get(shell.region.as_str()) else { continue };
        if faced.contains(shell.id.as_str()) {
            solid.insert(body);
        }
        if shell.wire_edges().next().is_some() {
            wired.insert(body);
        }
    }
    let solid_objects: HashSet<String> = solid.iter().filter_map(|b| object(b)).collect();
    let hidden = hidden_by_placement(ir);
    let mut unshown = HashSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    // Each object once, as (its name in the file, the body's own name): those of loose edges
    // only, and those with faces elsewhere.
    let mut whole: Vec<(Option<String>, Option<String>)> = Vec::new();
    let mut beside: Vec<(Option<String>, Option<String>)> = Vec::new();
    for body in &g.bodies {
        let id = body.id.as_str();
        if solid.contains(id) || !wired.contains(id) {
            continue;
        }
        let of = object(id);
        if of.as_ref().and_then(|o| types.get(o)).is_some_and(|t| is_construction(t)) || body.visible == Some(false) || hidden.contains(id) {
            unshown.insert(id.to_string());
            continue;
        }
        if seen.insert(of.clone().unwrap_or_else(|| id.to_string())) {
            let list = if of.as_ref().is_some_and(|o| solid_objects.contains(o)) { &mut beside } else { &mut whole };
            list.push((of, body.name.clone()));
        }
    }
    let wanted: HashSet<&str> = whole.iter().chain(&beside).filter_map(|(of, _)| of.as_deref()).collect();
    // Naming never fails an import: without a label, the object's name in the file serves.
    let labels = if wanted.is_empty() {
        HashMap::new()
    } else {
        solidcraft_kernel::guard("FreeCAD labels", || Ok(labels(bytes, &wanted))).unwrap_or_default()
    };
    let named = |found: &[(Option<String>, Option<String>)]| -> Vec<Option<String>> {
        found.iter().map(|(of, own)| of.as_ref().and_then(|o| labels.get(o).cloned()).or_else(|| own.clone()).or_else(|| of.clone())).collect()
    };
    let notes = [whole_note(name, &named(&whole)), beside_note(name, &named(&beside))].into_iter().flatten().collect();
    let _found = LooseObjects { notes, unshown };
    LooseObjects { notes: Vec::new(), unshown: HashSet::new() }
}

/// The bodies that only hidden placements show: a definition is shown when a chain of shown
/// occurrences reaches it from the document, so a shown Part in a hidden one is not.
fn hidden_by_placement(ir: &CadIr) -> HashSet<&str> {
    let definitions: HashMap<&str, _> = ir.model.product_definitions.iter().map(|d| (d.id.as_str(), d)).collect();
    let occurrences: HashMap<&str, _> = ir.model.occurrences.iter().map(|o| (o.id.as_str(), o)).collect();
    let placed: HashSet<&str> = ir.model.occurrences.iter().map(|o| o.prototype.as_str()).collect();
    let listed: HashSet<&str> = ir.model.product_definitions.iter().flat_map(|d| d.occurrences.iter().map(|o| o.as_str())).collect();
    // The document, which nothing places, and what an occurrence that no definition lists shows.
    let mut stack: Vec<&str> = definitions.keys().copied().filter(|d| !placed.contains(d)).collect();
    stack.extend(ir.model.occurrences.iter().filter(|o| !listed.contains(o.id.as_str()) && o.visible != Some(false)).map(|o| o.prototype.as_str()));
    let mut shown: HashSet<&str> = stack.iter().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(d) = definitions.get(id) else { continue };
        for o in d.occurrences.iter().filter_map(|o| occurrences.get(o.as_str())) {
            if o.visible != Some(false) && shown.insert(o.prototype.as_str()) {
                stack.push(o.prototype.as_str());
            }
        }
    }
    let (mut seen, mut unseen): (HashSet<&str>, HashSet<&str>) = Default::default();
    for d in &ir.model.product_definitions {
        let of = if shown.contains(d.id.as_str()) { &mut seen } else { &mut unseen };
        of.extend(d.bodies.iter().map(|b| b.as_str()));
    }
    // A body a shown definition also lists is shown.
    unseen.retain(|b| !seen.contains(b));
    unseen
}

/// The `Label` of each object of `wanted` that has one, from the file's `Document.xml`. cadmpeg
/// keeps the properties of objects at design depth only, so they are read from the file.
fn labels(bytes: &[u8], wanted: &HashSet<&str>) -> HashMap<String, String> {
    let Some(text) = document_xml(bytes) else { return HashMap::new() };
    let Ok(xml) = roxmltree::Document::parse(&text) else { return HashMap::new() };
    xml.root_element()
        .children()
        .filter(|n| n.has_tag_name("ObjectData"))
        .flat_map(|data| data.children())
        .filter_map(|object| {
            let name = object.attribute("name").filter(|n| object.has_tag_name("Object") && wanted.contains(*n))?;
            let label = object
                .children()
                .filter(|n| n.has_tag_name("Properties"))
                .flat_map(|properties| properties.children())
                .find(|p| p.has_tag_name("Property") && p.attribute("name") == Some("Label"))?
                .children()
                .find(|s| s.has_tag_name("String"))?
                .attribute("value")?;
            (!label.trim().is_empty()).then(|| (name.to_string(), label.to_string()))
        })
        .collect()
}

/// The text of the `Document.xml` in the archive `bytes`, of at most [`MAX_XML`] bytes.
fn document_xml(bytes: &[u8]) -> Option<String> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let entry = archive.by_name("Document.xml").ok()?;
    let mut text = Vec::new();
    // One byte more than the most, to tell a longer entry from one that just fits: what the
    // archive says of its size is not relied on.
    entry.take(MAX_XML + 1).read_to_end(&mut text).ok()?;
    if u64::try_from(text.len()).ok()? > MAX_XML {
        return None;
    }
    String::from_utf8(text).ok()
}

/// The first few of `objects`, quoted, and the number of the rest.
fn listed(objects: &[Option<String>]) -> String {
    /// How many objects are named, and how many characters of each name.
    const NAMES: usize = 3;
    const NAME_CHARS: usize = 60;
    let mut named: Vec<String> = objects
        .iter()
        .take(NAMES)
        .map(|o| {
            let o: String = o.as_deref().unwrap_or_default().trim().chars().filter(|c| !c.is_control()).take(NAME_CHARS).collect();
            if o.is_empty() { "an object".to_string() } else { format!("\"{o}\"") }
        })
        .collect();
    let more = objects.len().saturating_sub(named.len());
    if more > 0 {
        named.push(format!("{more} more"));
    }
    let last = named.pop().unwrap_or_default();
    if named.is_empty() { last } else { format!("{} and {last}", named.join(", ")) }
}

/// The note on the objects of file `name` made of loose edges only; `None` when there are none.
pub(crate) fn whole_note(name: &str, objects: &[Option<String>]) -> Option<String> {
    let (they, are) = if objects.len() == 1 { ("it", "is") } else { ("they", "are") };
    (!objects.is_empty()).then(|| {
        format!("{name}: {} not imported: {they} {are} {LOOSE_OBJECTS}, and edges that belong to no face can't be imported yet", listed(objects))
    })
}

/// The note on the objects of file `name` that have faces and loose edges beside them; `None` when
/// there are none.
pub(crate) fn beside_note(name: &str, objects: &[Option<String>]) -> Option<String> {
    (!objects.is_empty())
        .then(|| format!("{name}: {LOOSE_BESIDE_FACES} {} not imported: edges that belong to no face can't be imported yet", listed(objects)))
}
