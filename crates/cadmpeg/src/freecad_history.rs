//! A FreeCAD file's design history (sketches, features, parameters, placements) read from
//! cadmpeg's decoded model in its wire form, for `crates/io` to rebuild as SolidCraft features.

use std::collections::{HashMap, HashSet};

use cad_values::Vec3;
use cadmpeg_core::decode::{DecodeDepth, WorkBudget};
use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::eval::{admission::EvaluationAdmission, finite_or_refusal, model_curve_point_by_id};
use cadmpeg_ir::index::ModelIndex;
use cadmpeg_ir::products::{ProductDefinition, ProductDefinitionKind};
use serde_json::Value;

use crate::{DesignHistory as Arenas, Mat4};

/// The codecs a FreeCAD or Rhino file is read with (cadmpeg codec ids).
const ACCEPTED: [&str; 2] = ["fcstd", "rhino"];

/// Curve evaluation steps spent placing fillet and chamfer edges, at most.
const EDGE_WORK: usize = 1 << 22;

/// The FreeCAD file `name`'s design history, decoded at full depth as a file of at most
/// `max_bytes` is, with a point on each edge its features' picks resolve to: an edge of the
/// model, or of the stored state a pick is anchored in (the shape a fillet or chamfer rounds).
pub(crate) fn read(name: &str, bytes: &[u8], max_bytes: u64) -> Result<Arenas, String> {
    let (ir, mut arenas) = read_design(name, bytes, max_bytes)?;
    let work = WorkBudget::new(EDGE_WORK);
    let mut ids = Vec::new();
    for feature in &arenas.features {
        resolved_edges(feature, &mut |id| {
            if !ids.iter().any(|known| known == id) {
                ids.push(id.to_string());
            }
        });
    }
    if ids.is_empty() {
        arenas.stored = crate::StoredShapes(Some(std::sync::Arc::new(Decoded(ir))));
        return Ok(arenas);
    }
    place_edges(&ir, &work, &mut ids, &mut arenas.edge_points);
    // The rest are records of stored states, each rebuilt only while an edge is still missing.
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    for evaluation in &ir.design.evaluations {
        if ids.is_empty() {
            break;
        }
        if !matches!(evaluation.of, cadmpeg_ir::design::refs::Evaluated::State(_)) {
            continue;
        }
        let Ok(state) = ir.resolved_evaluation_state(&evaluation.id, &limits) else { continue };
        let records = state.records();
        if !records.edges.iter().any(|e| ids.iter().any(|id| id == e.id.as_str())) {
            continue;
        }
        let mut stored = ir.clone();
        stored.geometry = records.clone();
        place_edges(&stored, &work, &mut ids, &mut arenas.edge_points);
    }
    arenas.stored = crate::StoredShapes(Some(std::sync::Arc::new(Decoded(ir))));
    Ok(arenas)
}

/// A decoded FreeCAD file, kept for the shapes it stores for the states of its design
/// ([`crate::StoredShapes`]).
pub(crate) struct Decoded(CadIr);

/// Whether `at` is the position after feature `id`.
fn after(at: &Position, id: &str) -> bool {
    matches!(at, Position::After(Member::Feature(feature)) if feature.as_str() == id)
}

impl Decoded {
    /// The shape the file keeps for the state after feature `id`, read into B-rep records as the
    /// file's bodies are: a state the design stores (FreeCAD keeps the shape after each member of
    /// a PartDesign body that builds its solid), else a current state of the model at that
    /// position (the shape after a body's Tip is the body's own; an object outside a body has
    /// its own). `None` when the file keeps no state there; an error, the reason, when a body of
    /// the state was not read: the bodies that were read are not the shape.
    pub(crate) fn state_after(&self, id: &str) -> Option<Result<solidcraft_kernel::ImportRecords, String>> {
        let ir = &self.0;
        let limits = cadmpeg_core::decode::ResourceLimits::default();
        let stored = ir
            .design
            .evaluations
            .iter()
            .filter(|e| matches!(&e.of, Evaluated::State(at) if after(at, id)))
            .find_map(|e| ir.resolved_evaluation_state(&e.id, &limits).ok());
        let state = match stored {
            Some(state) => state,
            None => {
                let (scope, current) = ir.design.scopes.iter().find_map(|s| s.current.iter().find(|c| after(&c.at, id)).map(|c| (s, c)))?;
                ir.resolved_current_state(&scope.definition, &current.at).ok()?
            }
        };
        // The state's bodies alone, with none of the file's product structure or meshes.
        let mut shape = CadIr::empty();
        shape.tolerances = ir.tolerances;
        shape.geometry = state.records().clone();
        let product = id.rsplit_once('#').map_or(id, |(_, n)| n);
        let (records, _, refused) = crate::records::traced_records_with(&shape, product, "FreeCAD", false, false, None);
        Some(match refused.into_iter().next() {
            Some(lost) => Err(lost.reason),
            None => Ok(records),
        })
    }
}

/// Puts a point on each edge of `ids` that `ir`'s geometry holds into `points`, and takes it
/// out of `ids`.
fn place_edges(ir: &CadIr, work: &WorkBudget, ids: &mut Vec<String>, points: &mut HashMap<String, Vec3>) {
    let edges: std::collections::HashSet<&str> = ir.geometry.edges.iter().map(|e| e.id.as_str()).collect();
    if !ids.iter().any(|id| edges.contains(id.as_str())) {
        return;
    }
    let index = ModelIndex::build(ir);
    ids.retain(|id| {
        if !edges.contains(id.as_str()) {
            return true;
        }
        if let Some(p) = edge_point(ir, &index, work, id) {
            points.insert(id.clone(), p);
        }
        false
    });
}

/// Every edge a pick in `value` resolves to (a pick's `resolved` entities), in document order.
fn resolved_edges(value: &Value, found: &mut dyn FnMut(&str)) {
    match value {
        Value::Object(o) => {
            if let Some(Value::Array(resolved)) = o.get("resolved") {
                for entity in resolved {
                    if entity.get("kind").and_then(Value::as_str) == Some("edge")
                        && let Some(id) = entity.get("value").and_then(Value::as_str)
                    {
                        found(id);
                    }
                }
            }
            o.values().for_each(|v| resolved_edges(v, found));
        }
        Value::Array(a) => a.iter().for_each(|v| resolved_edges(v, found)),
        _ => {}
    }
}

/// The design's features in history order: each design scope's containers in order, a
/// container's members in its order (a nested container in its place), then the features no
/// container lists, in the arena's order; and each feature's PartDesign body, its name and its
/// object name.
fn in_history_order(design: &[Value], containers: &[Value], scopes: &[Value]) -> (Vec<Value>, HashMap<String, (String, String)>) {
    let short = |id: &str| id.rsplit_once('#').map_or(id, |(_, n)| n).to_string();
    let by_id: HashMap<&str, &Value> = containers.iter().filter_map(|c| Some((c.pointer("/value/id")?.as_str()?, c))).collect();
    let features: HashMap<&str, &Value> = design.iter().filter_map(|f| Some((f.get("id")?.as_str()?, f))).collect();
    let mut order: Vec<&str> = Vec::new();
    let mut bodies = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    let mut placed: std::collections::HashSet<&str> = std::collections::HashSet::new();
    // The walk: each container's members in order, a nested container walked where it stands
    // in the list (a sketch in a folder before the pad that uses it comes first), each container
    // at most once. A frame is a container, the body it is in, and the next member to visit.
    let roots: Vec<&str> =
        scopes.iter().flat_map(|s| s.get("roots").and_then(Value::as_array).into_iter().flatten()).filter_map(Value::as_str).collect();
    let mut stack: Vec<(&str, Option<(String, String)>, usize)> = roots.into_iter().rev().map(|r| (r, None, 0)).collect();
    while let Some((id, inherited, at)) = stack.pop() {
        if at == 0 && !seen.insert(id) {
            continue;
        }
        let Some(c) = by_id.get(id) else { continue };
        let value = c.get("value").unwrap_or(&Value::Null);
        let body = if value.get("kind").and_then(Value::as_str) == Some("body") {
            let name = value.get("name").and_then(Value::as_str).map_or_else(|| short(id), str::to_string);
            Some((name, short(id)))
        } else {
            inherited.clone()
        };
        let members = value.get("members").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let Some(member) = members.get(at) else { continue };
        // Come back for the next member once this one is done.
        stack.push((id, inherited, at + 1));
        let Some(m) = member.get("value").and_then(Value::as_str) else { continue };
        match member.get("kind").and_then(Value::as_str) {
            Some("feature") if features.contains_key(m) && placed.insert(m) => {
                order.push(m);
                if let Some(b) = &body {
                    bodies.insert(m.to_string(), b.clone());
                }
            }
            Some("container") => stack.push((m, body, 0)),
            _ => {}
        }
    }
    let rest = design.iter().filter(|f| f.get("id").and_then(Value::as_str).is_none_or(|id| !placed.contains(id)));
    let ordered = order.iter().filter_map(|id| features.get(id).map(|f| (*f).clone())).chain(rest.cloned()).collect();
    (ordered, bodies)
}

/// The object a body of `ir` is the shape of, by its id (`fcstd:model:body#<object>:Shape:...`).
fn shape_object(body: &str) -> Option<&str> {
    let (object, property) = body.strip_prefix("fcstd:model:body#")?.split_once(':')?;
    property.starts_with("Shape:").then_some(object)
}

/// The objects whose shape the file hides, and those it hides only by hiding every part they are
/// in ([`Arenas::hidden`], [`Arenas::in_hidden_part`]). A group is a folder: hiding it hides
/// nothing in it.
fn out_of_sight(ir: &CadIr) -> (HashSet<String>, HashSet<String>) {
    let shapes = || ir.geometry.bodies.iter().filter_map(|b| Some((shape_object(b.id.as_str())?, b.visible == Some(false))));
    let shown: HashSet<&str> = shapes().filter(|(_, hidden)| !hidden).map(|(object, _)| object).collect();
    let hidden: HashSet<String> = shapes().map(|(object, _)| object).filter(|o| !shown.contains(o)).map(str::to_string).collect();
    let definitions: HashMap<&str, &ProductDefinition> = ir.model.product_definitions.iter().map(|d| (d.id.as_str(), d)).collect();
    // Each occurrence's definition, and whether it is in sight where it is placed.
    let folder = |d: &str| definitions.get(d).is_some_and(|d| d.kind == Some(ProductDefinitionKind::Group));
    let occurrences: HashMap<&str, (&str, bool)> = ir
        .model
        .occurrences
        .iter()
        .map(|o| (o.id.as_str(), (o.prototype.as_str(), o.visible != Some(false) || folder(o.prototype.as_str()))))
        .collect();
    if occurrences.values().all(|(_, seen)| *seen) {
        return (hidden, HashSet::new());
    }
    let placed: HashSet<&str> = occurrences.values().map(|(definition, _)| *definition).collect();
    let mut reached: HashSet<&str> = HashSet::new();
    let mut next: Vec<&str> = definitions.keys().copied().filter(|d| !placed.contains(d)).collect();
    while let Some(id) = next.pop() {
        if reached.insert(id) {
            let below = definitions.get(id).into_iter().flat_map(|d| &d.occurrences).filter_map(|o| occurrences.get(o.as_str()));
            next.extend(below.filter(|(_, seen)| *seen).map(|(definition, _)| *definition));
        }
    }
    let reached = &reached;
    let objects = |seen: bool| {
        let of = definitions.values().filter(move |d| reached.contains(d.id.as_str()) == seen);
        of.flat_map(|d| &d.bodies).filter_map(|b| shape_object(b.as_str())).map(str::to_string).collect::<HashSet<String>>()
    };
    let seen = objects(true);
    let unseen = objects(false).into_iter().filter(|o| !seen.contains(o) && !hidden.contains(o)).collect();
    (hidden, unseen)
}

fn arenas_of(ir: &CadIr) -> Result<Arenas, String> {
    let design = &ir.design;
    let wire = |e: serde_json::Error| format!("could not read the design history: {e}");
    let list = |v: Value| match v {
        Value::Array(a) => a,
        _ => Vec::new(),
    };
    let by_id = |v: Vec<Value>| v.into_iter().filter_map(|x| Some((x.get("id")?.as_str()?.to_string(), x))).collect::<HashMap<_, _>>();
    let features = list(serde_json::to_value(&design.features).map_err(wire)?);
    let containers = list(serde_json::to_value(&design.containers).map_err(wire)?);
    let scopes = list(serde_json::to_value(&design.scopes).map_err(wire)?);
    let (features, bodies) = in_history_order(&features, &containers, &scopes);
    // Each feature's FreeCAD type, from the object it projects.
    let objects: HashMap<String, String> = ir
        .native
        .namespace("fcstd")
        .and_then(|n| n.arenas().get("objects"))
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r.field("id")?.as_str()?.to_string(), r.field("type_name")?.as_str()?.to_string())))
        .collect();
    let types =
        features.iter().filter_map(|f| Some((f.get("id")?.as_str()?.to_string(), objects.get(f.get("native_ref")?.as_str()?)?.clone()))).collect();
    let (hidden, in_hidden_part) = out_of_sight(ir);
    Ok(Arenas {
        features,
        bodies,
        types,
        sketches: by_id(list(serde_json::to_value(&design.sketches).map_err(wire)?)),
        entities: list(serde_json::to_value(&design.sketch_entities).map_err(wire)?),
        constraints: list(serde_json::to_value(&design.sketch_constraints).map_err(wire)?),
        parameters: by_id(list(serde_json::to_value(&design.parameters).map_err(wire)?)),
        placements: HashMap::new(),
        pattern_axes: HashMap::new(),
        edge_points: HashMap::new(),
        faces: ir.geometry.faces.len(),
        hidden,
        in_hidden_part,
        drawings_note: None,
        stored: crate::StoredShapes::default(),
    })
}

/// A FreeCAD file (`name`) decoded at full depth, with its design arenas and placements.
fn read_design(name: &str, bytes: &[u8], max_bytes: u64) -> Result<(CadIr, Arenas), String> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (format, decoded) =
        crate::decode::decode_with_fcstd_depth(name, &ext, bytes, &ACCEPTED, max_bytes, DecodeDepth::Design).map_err(|e| e.to_string())?;
    if format != "fcstd" {
        return Err(format!("{format} files carry no feature history to rebuild"));
    }
    let (ir, _, _) = decoded.into_parts();
    let mut arenas = arenas_of(&ir)?;
    arenas.drawings_note = crate::decode::drawings_note(name, &ir);
    // Each object's placement, from cadmpeg's record of FreeCAD's attachments.
    for r in ir.native.namespace("fcstd").and_then(|n| n.arenas().get("attachments")).into_iter().flatten() {
        let object = r.field("object").and_then(|o| o.as_str().and_then(|o| o.rsplit_once('#')).map(|(_, n)| n.to_string()));
        let placement = r.field("placement").and_then(|m| serde_json::from_value::<Mat4>(m).ok());
        if let (Some(object), Some(m)) = (object, placement)
            && m.iter().flatten().all(|v| v.is_finite())
        {
            arenas.placements.insert(object, m);
        }
    }
    // The origin axes patterns name: an `App::Line` runs along its placement's first column.
    let native = ir.native.namespace("fcstd").map(|n| n.arenas());
    let object_name = |v: &serde_json::Value| v.as_str().and_then(|o| o.rsplit_once('#')).map(|(_, n)| n.to_string());
    let lines: std::collections::HashSet<String> = native
        .and_then(|a| a.get("objects"))
        .into_iter()
        .flatten()
        .filter(|r| r.field("type_name").is_some_and(|t| t == "App::Line"))
        .filter_map(|r| r.field("name").and_then(|n| n.as_str().map(str::to_string)))
        .collect();
    for r in native.and_then(|a| a.get("properties")).into_iter().flatten() {
        if !r.field("name").is_some_and(|n| n == "Direction" || n == "Axis") {
            continue;
        }
        let (Some(owner), Some(links)) = (r.field("owner").as_ref().and_then(object_name), r.field("links")) else { continue };
        let Some([link]) = links.as_array().map(Vec::as_slice) else { continue };
        let whole = link.get("subelements").and_then(|s| s.as_array()).is_none_or(|s| s.iter().all(|e| e.as_str().is_none_or(str::is_empty)));
        let Some(line) = link.get("object").and_then(object_name).filter(|l| whole && lines.contains(l)) else { continue };
        if let Some(m) = arenas.placements.get(&line) {
            let at = Vec3::new(m[0][3], m[1][3], m[2][3]);
            let along = Vec3::new(m[0][0], m[1][0], m[2][0]);
            arenas.pattern_axes.insert(owner, (at, along));
        }
    }
    Ok((ir, arenas))
}

/// A point on model edge `id`: its carrier at the middle of its range.
fn edge_point(ir: &CadIr, index: &ModelIndex<'_>, work: &WorkBudget, id: &str) -> Option<Vec3> {
    let edge = ir.geometry.edges.iter().find(|e| e.id.as_str() == id)?;
    let curve = edge.carrier.curve()?;
    let [a, b] = edge.param_range()?.get();
    let t = 0.5 * (a + b);
    let p = finite_or_refusal(EvaluationAdmission::Standard.within_work_slice(work, |adm| model_curve_point_by_id(adm, index, curve, t))).ok()??;
    Some(Vec3::new(p.x, p.y, p.z))
}

#[cfg(test)]
mod tests {
    use cadmpeg_ir::ids::{BodyId, RegionId, ShellId};
    use cadmpeg_ir::topology::Region;

    use super::*;

    const BASED_FCSTD: &[u8] = include_bytes!("../../io/src/native_cad/fixtures/based.FCStd");

    /// #45430: "Blank" is hidden itself. "Stock" is hidden by its placement alone, as an object in a
    /// hidden part is, and by neither when what places it is a folder.
    #[test]
    fn what_is_hidden_by_itself_and_what_by_its_part_are_told_apart() {
        let (mut ir, arenas) = read_design("based.FCStd", BASED_FCSTD, u64::MAX).unwrap();
        assert!(arenas.hidden.contains("Blank") && arenas.in_hidden_part.is_empty(), "{:?} {:?}", arenas.hidden, arenas.in_hidden_part);
        assert!(["Bar", "Body", "Stock"].iter().all(|o| !arenas.hidden.contains(*o)), "{:?}", arenas.hidden);
        let holds_stock = |d: &ProductDefinition| d.bodies.iter().any(|b| shape_object(b.as_str()) == Some("Stock"));
        let at = ir.model.product_definitions.iter().position(holds_stock).unwrap();
        let id = ir.model.product_definitions[at].id.clone();
        for o in ir.model.occurrences.iter_mut().filter(|o| o.prototype == id) {
            o.visible = Some(false);
        }
        assert_eq!(out_of_sight(&ir).1, HashSet::from(["Stock".to_string()]));
        ir.model.product_definitions[at].kind = Some(ProductDefinitionKind::Group);
        assert_eq!(out_of_sight(&ir).1, HashSet::new());
    }

    /// A stored state with a body whose B-rep is not read is an error with the reason: the body
    /// that was read is not given as the whole shape, which a base feature would then be built
    /// from.
    #[test]
    fn a_stored_state_with_a_body_not_read_is_an_error() {
        let (mut ir, _) = read_design("based.FCStd", BASED_FCSTD, u64::MAX).unwrap();
        let id = "fcstd:design:feature#BaseFeature001";
        let whole = Decoded(ir.clone()).state_after(id).unwrap().unwrap();
        assert_eq!(whole.bodies.len(), 1);
        // A second body in that state, on a region the model does not have: not read.
        let mut lost = ir.geometry.bodies[0].clone();
        lost.id = BodyId::try_from("test:lost:body#0".to_string()).unwrap();
        ir.geometry.regions.push(Region::new(
            RegionId::try_from("test:lost:region#0".to_string()).unwrap(),
            lost.id.clone(),
            vec![ShellId::try_from("test:lost:shell#0".to_string()).unwrap()],
        ));
        let state = ir.design.scopes.iter_mut().flat_map(|s| &mut s.current).find(|c| after(&c.at, id)).unwrap();
        state.bodies.push(lost.id.clone());
        ir.geometry.bodies.push(lost);
        let partial = Decoded(ir).state_after(id).unwrap();
        assert!(partial.as_ref().is_err_and(|why| !why.is_empty()), "{:?}", partial.map(|r| r.bodies.len()));
    }
}
