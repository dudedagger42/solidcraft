//! Parts with timelines of their own (DM-4.4 prototype): a part is a component flagged
//! `timeline`. New Part, Make Part, Move to part and Insert .sc as an editable copy.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::*;
use solidcraft_doc::{Document, FeatureKind};

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("part.create", "New Part", create).begins_edit().at("SOLID", "ASSEMBLE").icon("box").params(
        "name?: default `Part N`; parent?: component id or name (default: the design); activate?: bool (default true). A part is a \
         component with a timeline of its own",
    ),
    CommandSpec::new("component.make_part", "Make Part", make_part)
        .doc_only()
        .icon("box")
        .params("component: id or name; part?: bool (default true; false makes it a plain component again)"),
    CommandSpec::new("part.move_bodies", "Move to Part", move_bodies).begins_edit().icon("move").params(
        "bodies: [names]; part?: id or name of the part; new?: true makes a new part (name?) for them. Brings the bodies' history \
         when it built only them, else transfers them at the marker",
    ),
    CommandSpec::new("component.copy_sources", "Copied Parts' Sources", copy_sources)
        .noundo()
        .doc_only()
        .icon("link")
        .params("→ links: [{component, file, found, changed}] for each part copied from another design (its file read now)"),
    CommandSpec::new("component.source_relink", "Relink Source", source_relink)
        .doc_only()
        .icon("update")
        .params("component, path: the copied part's source is this file now (its copied version stays the base)"),
    CommandSpec::new("component.source_forget", "Forget Source", source_forget)
        .doc_only()
        .icon("delete")
        .params("component: the copied part no longer remembers its source"),
    CommandSpec::new("component.source_update", "Update from Source", source_update).begins_edit().icon("update").params(
        "component: a part copied from another design → its history becomes the source file's as saved now, in place: its \
         placement, joints and place in the timeline stay, and its bodies keep their names, so features outside it that use \
         them still do. Edits made here are replaced",
    ),
    CommandSpec::new("component.source_push", "Push to Source", source_push).begins_edit().icon("export").params(
        "component: a part copied from another design → its history is saved into its source file (the file it was copied \
         from), which it then follows again; returns the file and its contents as they were before, for an undo",
    ),
    CommandSpec::new("component.source_keep_local", "Keep Local", source_keep_local)
        .doc_only()
        .icon("lock")
        .params("component; keep?: bool (default true; false follows the source again) → a part kept local stops following its source"),
    CommandSpec::new("component.insert_copy", "Insert Design as Copy", insert_copy).begins_edit().at("SOLID", "ASSEMBLE").icon("import").params(
        "path: a .sc file; name?: the new part's name (default: the file's name); translate?: [x, y, z] mm, where its origin goes          (default: where it was). Copies the file's whole history into a new \
         part, editable here; parameters whose names are taken are renamed (`w_2`)",
    ),
];

fn next_part_name(s: &Session) -> String {
    let mut k = s.doc.parts().len() + 1;
    while s.doc.components.iter().any(|c| c.name == format!("Part {k}")) {
        k += 1;
    }
    format!("Part {k}")
}

fn set_timeline(s: &mut Session, id: u64, on: bool) {
    if let Some(c) = s.doc_mut().components.iter_mut().find(|c| c.id == id) {
        c.timeline = on;
    }
}

fn create(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "part.create";
    let name = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| next_part_name(s));
    let parent = if p.get("parent").is_some() { component(s, p, "parent", cmd)? } else { 0 };
    let activate = p.get("activate").and_then(Value::as_bool).unwrap_or(true);
    let mut made = new_component(s, &json!({ "name": name, "parent": parent, "activate": activate }))?;
    let id = made["component"].as_u64().ok_or_else(|| bad(cmd, "no part was made"))?;
    set_timeline(s, id, true);
    made["part"] = json!(id);
    Ok(made)
}

fn make_part(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.make_part";
    let id = component(s, p, "component", cmd)?;
    if id == 0 {
        return Err(bad(cmd, "the design is always a part"));
    }
    let on = p.get("part").and_then(Value::as_bool).unwrap_or(true);
    set_timeline(s, id, on);
    Ok(json!({ "component": id, "part": on }))
}

/// The features to bring along with `bodies`: those that made them, those that change only them,
/// and the profile sketches only those use.
fn history_of(s: &Session, bodies: &BTreeSet<String>) -> BTreeSet<u64> {
    let mut feats: BTreeSet<u64> = s.body_origins().into_iter().filter(|(b, _)| bodies.contains(b)).map(|(_, f)| f).collect();
    for f in &s.doc.features {
        let inputs = f.kind.input_bodies();
        if !inputs.is_empty() && inputs.iter().chain(f.participants.iter()).all(|b| bodies.contains(b)) {
            feats.insert(f.id);
        }
    }
    for id in feats.clone() {
        let Some(sketch) = s.doc.feature(id).and_then(|f| f.kind.constructor_profile_sketch()) else { continue };
        let shared = s.doc.features.iter().any(|g| !feats.contains(&g.id) && g.kind.constructor_profile_sketch() == Some(sketch));
        if !shared {
            feats.insert(sketch);
        }
    }
    feats
}

fn move_bodies(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "part.move_bodies";
    let bodies = crate::params::string_list(cmd, p, "bodies")?;
    if bodies.is_empty() {
        return Err(bad(cmd, "`bodies` must name bodies"));
    }
    let to = if p.get("new").and_then(Value::as_bool).unwrap_or(false) {
        let made = create(s, &json!({ "name": p.get("name").cloned().unwrap_or(Value::Null), "activate": false }))?;
        made["component"].as_u64().ok_or_else(|| bad(cmd, "no part was made"))?
    } else {
        component(s, p, "part", cmd)?
    };
    let set: BTreeSet<String> = bodies.iter().cloned().collect();
    let features: Vec<u64> =
        history_of(s, &set).into_iter().filter(|id| s.doc.feature(*id).is_some_and(|f| s.doc.part_of(f.component) != to)).collect();
    if !features.is_empty()
        && let Ok(out) = s.execute("component.move_features", &json!({ "features": features, "component": to }))
    {
        return Ok(json!({ "part": to, "mode": "history", "features": features, "moved": out }));
    }
    let out = s.execute("component.move_bodies", &json!({ "bodies": bodies, "component": to }))?;
    Ok(json!({ "part": to, "mode": "transfer", "moved": out }))
}

/// Reads a design file into a session whose design is wrapped in one component, `name`, flagged
/// as a part: the root's features, components and placements move inside it, in place.
fn wrapped_source(path: &std::path::Path, name: &str, cmd: &str) -> Result<(Session, u64, solidcraft_doc::CopySource)> {
    let bytes = std::fs::read(path).map_err(|e| bad(cmd, format!("{}: {e}", path.display())))?;
    let fail = |e: solidcraft_io::IoError| bad(cmd, format!("{}: {e}", path.display()));
    let mut doc = if solidcraft_io::is_design_container(&bytes) {
        let reader = solidcraft_io::DesignContainerReader::new(std::io::Cursor::new(bytes.as_slice())).map_err(fail)?;
        reader.read_document().map_err(fail)?
    } else {
        solidcraft_io::read_design(&bytes).map_err(fail)?
    };
    let source = solidcraft_doc::CopySource {
        path: path.to_string_lossy().into_owned(),
        file_sha256: solidcraft_doc::DesignLink::file_digest(&bytes),
        base: doc.to_json(),
        ..Default::default()
    };
    let old_roots: Vec<u64> = doc.occurrences.iter().filter(|o| o.parent == 0).map(|o| o.id).collect();
    let top: Vec<u64> = doc.components.iter().filter(|c| c.parent == 0).map(|c| c.id).collect();
    let wrap = doc.add_component(Some(name), 0).map_err(|e| bad(cmd, e.to_string()))?;
    for f in doc.features.iter_mut().filter(|f| f.component == 0) {
        f.component = wrap;
    }
    for c in doc.components.iter_mut().filter(|c| top.contains(&c.id)) {
        c.parent = wrap;
    }
    for o in doc.occurrences.iter_mut().filter(|o| old_roots.contains(&o.id)) {
        o.parent = wrap;
    }
    for c in doc.body_components.values_mut().filter(|c| **c == 0) {
        *c = wrap;
    }
    if let Some(c) = doc.components.iter_mut().find(|c| c.id == wrap) {
        c.timeline = true;
    }
    doc.marker = None;
    let mut src = Session::new(doc);
    src.path = Some(path.to_string_lossy().into_owned());
    src.refresh();
    Ok((src, wrap, source))
}

fn insert_copy(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.insert_copy";
    let given = str_(p, "path").ok_or_else(|| bad(cmd, "`path` must name a .sc file"))?;
    let mut path = std::path::PathBuf::from(given);
    if path.is_relative()
        && let Some(here) = s.path.as_deref().and_then(|f| std::path::Path::new(f).parent())
    {
        path = here.join(path);
    }
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Inserted".into());
    let name = str_(p, "name").map(str::to_string).unwrap_or(stem);
    let t = move_vector(p, "translate", Vec3::ZERO, true, cmd)?;
    let (src, wrap, source) = wrapped_source(&path, &name, cmd)?;
    let occurrence = src.doc.occurrence_of(wrap).map(|o| o.id).ok_or_else(|| bad(cmd, "the copy has no placement"))?;
    let copy = crate::ForeignCopy::of(&src, Vec::new(), vec![vec![occurrence]])?;
    let before: BTreeSet<u64> = s.doc.components.iter().map(|c| c.id).collect();
    let had: BTreeSet<String> = s.doc.params.iter().map(|p| p.name.clone()).collect();
    let kept = s.foreign_copy.replace(Arc::new(copy));
    let out = foreign::paste_from_design(s, &json!({ "component": 0, "component_path": [], "placement": "world" }));
    s.foreign_copy = kept;
    let out = out?;
    let brought: Vec<String> = s.doc.params.iter().filter(|p| !had.contains(&p.name)).map(|p| p.name.clone()).collect();
    let made: Vec<u64> = s.doc.components.iter().filter(|c| !before.contains(&c.id) && c.parent == 0).map(|c| c.id).collect();
    if t != Vec3::ZERO {
        for o in s.doc_mut().occurrences.iter_mut().filter(|o| made.contains(&o.component) && o.parent == 0) {
            o.transform = solidcraft_doc::mat_mul(&translation(t), &o.transform);
        }
    }
    for id in &made {
        set_timeline(s, *id, true);
        let mut source = source.clone();
        source.synced = snapshot(&s.doc, *id);
        source.params = brought.clone();
        s.doc_mut().sources.insert(*id, source);
    }
    s.refresh();
    Ok(json!({ "parts": made, "pasted": out, "source": path.display().to_string() }))
}

fn resolved(s: &Session, file: &str) -> std::path::PathBuf {
    let path = std::path::PathBuf::from(file);
    match s.path.as_deref().and_then(|f| std::path::Path::new(f).parent()) {
        Some(here) if path.is_relative() => here.join(path),
        _ => path,
    }
}

fn copy_sources(s: &mut Session, _: &Value) -> Result<Value> {
    let links: Vec<Value> = s
        .doc
        .sources
        .iter()
        .map(|(component, source)| {
            let read = std::fs::read(resolved(s, &source.path)).ok();
            let changed = read.as_ref().map(|bytes| solidcraft_doc::DesignLink::file_digest(bytes) != source.file_sha256);
            // What changed on each side since the last sync, by feature name.
            let local = local_changes(&s.doc, *component, &source.synced);
            let theirs = match (&read, changed) {
                (Some(bytes), Some(true)) => read_design_bytes(bytes).ok().map(|now| source_changes(&source.base, &now)).unwrap_or_default(),
                _ => Vec::new(),
            };
            json!({
                "component": component,
                "file": source.path,
                "found": read.is_some(),
                "changed": changed,
                "copy": true,
                // A copy made before build 8 kept no record of its features: whether it was edited
                // here can't be told, so a change in its source asks rather than replacing it.
                "edited": !local.is_empty() || (source.synced.is_empty() && changed == Some(true)),
                "keep_local": source.keep_local,
                "local_changes": if local.is_empty() && source.synced.is_empty() && changed == Some(true) {
                    vec![json!({ "name": "edits made before this build (not recorded)", "change": "changed" })]
                } else {
                    local
                },
                "source_changes": theirs,
            })
        })
        .collect();
    Ok(json!({ "links": links }))
}

fn source_relink(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.source_relink";
    let id = component(s, p, "component", cmd)?;
    let path = str_(p, "path").ok_or_else(|| bad(cmd, "`path` must name a .sc file"))?.to_string();
    let source = s.doc_mut().sources.get_mut(&id).ok_or_else(|| bad(cmd, "that part was not copied from another design"))?;
    source.path = path.clone();
    Ok(json!({ "component": id, "path": path }))
}

fn source_forget(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.source_forget";
    let id = component(s, p, "component", cmd)?;
    s.doc_mut().sources.remove(&id).ok_or_else(|| bad(cmd, "that part was not copied from another design"))?;
    Ok(json!({ "component": id }))
}

/// A feature's hash, for telling whether it changed since a sync.
/// FNV-1a over the feature's JSON: the same on every build (the hash is kept in the file).
fn feature_hash(f: &solidcraft_doc::Feature) -> u64 {
    serde_json::to_string(f).unwrap_or_default().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The features of part `part` and the components inside it, in timeline order.
fn part_features(doc: &Document, part: u64) -> Vec<&solidcraft_doc::Feature> {
    doc.features.iter().filter(|f| doc.component_within(f.component, part)).collect()
}

/// Part `part`'s features as they are now, for the next sync to compare against.
fn snapshot(doc: &Document, part: u64) -> Vec<solidcraft_doc::SyncedFeature> {
    part_features(doc, part).into_iter().map(|f| solidcraft_doc::SyncedFeature { id: f.id, name: f.name.clone(), hash: feature_hash(f) }).collect()
}

/// What changed in part `part` since `synced`: features added, changed or removed here.
fn local_changes(doc: &Document, part: u64, synced: &[solidcraft_doc::SyncedFeature]) -> Vec<Value> {
    if synced.is_empty() {
        return Vec::new();
    }
    let now = part_features(doc, part);
    let mut out: Vec<Value> = Vec::new();
    for f in &now {
        match synced.iter().find(|x| x.id == f.id) {
            None => out.push(json!({ "name": f.name, "change": "added" })),
            Some(x) if x.hash != feature_hash(f) => out.push(json!({ "name": f.name, "change": "changed" })),
            Some(_) => {}
        }
    }
    for x in synced.iter().filter(|x| !now.iter().any(|f| f.id == x.id)) {
        out.push(json!({ "name": x.name, "change": "removed" }));
    }
    out
}

fn read_design_bytes(bytes: &[u8]) -> std::result::Result<Document, String> {
    if solidcraft_io::is_design_container(bytes) {
        let reader = solidcraft_io::DesignContainerReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        reader.read_document().map_err(|e| e.to_string())
    } else {
        solidcraft_io::read_design(bytes).map_err(|e| e.to_string())
    }
}

/// What changed in the source design since it was copied (`base`, its JSON then), by feature.
fn source_changes(base: &str, now: &Document) -> Vec<Value> {
    let Ok(was) = Document::from_json(base) else { return vec![json!({ "name": now.name, "change": "changed" })] };
    let text = |f: &solidcraft_doc::Feature| serde_json::to_string(f).unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for f in &now.features {
        match was.features.iter().find(|x| x.id == f.id) {
            None => out.push(json!({ "name": f.name, "change": "added" })),
            Some(x) if text(x) != text(f) => out.push(json!({ "name": f.name, "change": "changed" })),
            Some(_) => {}
        }
    }
    for x in was.features.iter().filter(|x| !now.features.iter().any(|f| f.id == x.id)) {
        out.push(json!({ "name": x.name, "change": "removed" }));
    }
    out
}

/// Takes part `part`'s history out, in place: its features, the components inside it and their
/// placements and joints. The part, its placements and its joints to the rest stay. Returns where
/// its first feature was.
fn clear_part(s: &mut Session, part: u64) -> usize {
    let doc = s.doc_mut();
    let inside: BTreeSet<u64> = doc.components.iter().filter(|c| c.id != part && doc.component_within(c.id, part)).map(|c| c.id).collect();
    let mut subtree = inside.clone();
    subtree.insert(part);
    let first = doc.features.iter().position(|f| subtree.contains(&f.component)).unwrap_or(doc.features.len());
    let gone: BTreeSet<u64> = doc.features.iter().filter(|f| subtree.contains(&f.component)).map(|f| f.id).collect();
    doc.features.retain(|f| !gone.contains(&f.id));
    // The parameters the copy brought in that nothing uses now go with it (one freed may free
    // another it used), so the new copy takes their names again.
    let brought: Vec<String> = doc.sources.get(&part).map(|s| s.params.clone()).unwrap_or_default();
    loop {
        let unused: Vec<String> =
            brought.iter().filter(|n| doc.params.iter().any(|p| &p.name == *n) && doc.param_users(n).is_empty()).cloned().collect();
        if unused.is_empty() {
            break;
        }
        doc.params.retain(|p| !unused.contains(&p.name));
        for name in &unused {
            doc.param_comments.remove(name);
        }
    }
    let placements: BTreeSet<u64> =
        doc.occurrences.iter().filter(|o| subtree.contains(&o.parent) || inside.contains(&o.component)).map(|o| o.id).collect();
    doc.occurrences.retain(|o| !placements.contains(&o.id));
    doc.components.retain(|c| !inside.contains(&c.id));
    doc.assembly.joints.retain(|j| !j.a.occurrences().chain(j.b.occurrences()).any(|o| placements.contains(&o)));
    doc.body_components.retain(|_, c| !subtree.contains(c));
    for g in &mut doc.timeline_groups {
        g.features.retain(|f| !gone.contains(f));
    }
    doc.marker = doc.marker.map(|m| m.min(doc.features.len()));
    first
}

/// Moves what the paste made, part `made` placed by `placed`, into part `part` placed by `own`:
/// the features, the components inside it and their placements become the part's own, and
/// `made` and its placement go.
fn adopt(s: &mut Session, made: u64, placed: u64, part: u64, own: u64) {
    let doc = s.doc_mut();
    let to = |c: &mut u64| {
        if *c == made {
            *c = part;
        }
    };
    let path = |p: &mut Vec<u64>| {
        for o in p.iter_mut() {
            if *o == placed {
                *o = own;
            }
        }
    };
    for f in &mut doc.features {
        to(&mut f.component);
        match &mut f.kind {
            FeatureKind::BodyTransfer { from, to: into, .. } => {
                to(from);
                to(into);
            }
            FeatureKind::Mirror { placements, .. } | FeatureKind::Pattern { placements, .. } => placements.iter_mut().for_each(path),
            FeatureKind::Emboss { face: Some(face), .. } => {
                path(&mut face.path);
                path(&mut face.author_path);
            }
            FeatureKind::Sketch { plane, .. } | FeatureKind::FramePlate { plane, .. } => {
                if let Some(anchor) = crate::cmd::sketch::face::anchor_mut(plane) {
                    to(&mut anchor.component);
                    path(&mut anchor.path);
                    path(&mut anchor.author_path);
                }
            }
            _ => {}
        }
    }
    for c in &mut doc.components {
        to(&mut c.parent);
    }
    doc.components.retain(|c| c.id != made);
    doc.occurrences.retain(|o| o.id != placed);
    for o in &mut doc.occurrences {
        to(&mut o.parent);
    }
    for c in doc.body_components.values_mut() {
        to(c);
    }
    for c in &mut doc.canvases {
        to(&mut c.component);
    }
    for g in &mut doc.browser_groups {
        to(&mut g.component);
    }
    let order = std::mem::take(&mut doc.browser_order);
    doc.browser_order = order
        .into_iter()
        .map(|(key, items)| match key.split_once('/') {
            Some((c, folder)) if c.parse::<u64>().ok() == Some(made) => (format!("{part}/{folder}"), items),
            _ => (key, items),
        })
        .collect();
    doc.appearances.components.remove(&made);
    doc.sources.remove(&made);
}

fn source_update(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.source_update";
    let part = component(s, p, "component", cmd)?;
    let source = s.doc.sources.get(&part).cloned().ok_or_else(|| bad(cmd, "that part was not copied from another design"))?;
    let own = s.doc.occurrence_of(part).map(|o| o.id).ok_or_else(|| bad(cmd, "the part is not placed"))?;
    let name = s.doc.components.iter().find(|c| c.id == part).map(|c| c.name.clone()).unwrap_or_default();
    let path = resolved(s, &source.path);
    let (src, wrap, fresh) = wrapped_source(&path, &name, cmd)?;
    let occurrence = src.doc.occurrence_of(wrap).map(|o| o.id).ok_or_else(|| bad(cmd, "the source has no placement"))?;
    let copy = crate::ForeignCopy::of(&src, Vec::new(), vec![vec![occurrence]])?;
    let active = s.active_component;
    let marker = s.doc.marker.filter(|m| *m < s.doc.features.len());
    // How many of the part's features were before the marker (active).
    let active_before = marker.map_or(0, |m| s.doc.features[..m].iter().filter(|f| s.doc.component_within(f.component, part)).count());
    // The old history goes first, so the new bodies take the names it gave them.
    let at = clear_part(s, part);
    let marker = marker.map(|m| (m - active_before).min(s.doc.features.len()));
    s.doc_mut().marker = None;
    s.refresh();
    let before_features: BTreeSet<u64> = s.doc.features.iter().map(|f| f.id).collect();
    let before: BTreeSet<u64> = s.doc.components.iter().map(|c| c.id).collect();
    let had: BTreeSet<String> = s.doc.params.iter().map(|p| p.name.clone()).collect();
    let kept = s.foreign_copy.replace(Arc::new(copy));
    let out = foreign::paste_from_design(s, &json!({ "component": 0, "component_path": [], "placement": "world" }));
    s.foreign_copy = kept;
    out?;
    let brought: Vec<String> = s.doc.params.iter().filter(|p| !had.contains(&p.name)).map(|p| p.name.clone()).collect();
    let made = s
        .doc
        .components
        .iter()
        .find(|c| !before.contains(&c.id) && c.parent == 0)
        .map(|c| c.id)
        .ok_or_else(|| bad(cmd, "the source made nothing"))?;
    let placed = s.doc.occurrence_of(made).map(|o| o.id).ok_or_else(|| bad(cmd, "the copy has no placement"))?;
    adopt(s, made, placed, part, own);
    // The new history takes the old one's place in the timeline.
    let doc = s.doc_mut();
    let (new, mut rest): (Vec<_>, Vec<_>) = std::mem::take(&mut doc.features).into_iter().partition(|f| !before_features.contains(&f.id));
    let count = new.len();
    let at = at.min(rest.len());
    rest.splice(at..at, new);
    doc.features = rest;
    // A marker after the part, or inside it with some of it active, stays after the new history.
    doc.marker = marker.map(|m| if m > at || (m == at && active_before > 0) { m + count } else { m });
    let mut fresh = fresh;
    fresh.path = source.path.clone();
    fresh.synced = snapshot(&s.doc, part);
    fresh.params = brought;
    s.doc_mut().sources.insert(part, fresh);
    if active == 0 || s.doc.components.iter().any(|c| c.id == active) {
        s.active_component = active;
    }
    s.refresh();
    Ok(json!({ "component": part, "features": count, "file": source.path }))
}

fn source_push(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.source_push";
    let part = component(s, p, "component", cmd)?;
    let source = s.doc.sources.get(&part).cloned().ok_or_else(|| bad(cmd, "that part was not copied from another design"))?;
    let path = resolved(s, &source.path);
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Part".into());
    let mut design = crate::cmd::component_link::part_design_of(s, part, &stem, cmd)?;
    let previous = std::fs::read(&path).ok();
    design.execute("file.save", &json!({ "path": path }))?;
    let bytes = std::fs::read(&path).map_err(|e| bad(cmd, format!("{}: {e}", path.display())))?;
    let synced = snapshot(&s.doc, part);
    if let Some(entry) = s.doc_mut().sources.get_mut(&part) {
        entry.file_sha256 = solidcraft_doc::DesignLink::file_digest(&bytes);
        entry.base = design.doc.to_json();
        entry.synced = synced;
        entry.keep_local = false;
    }
    Ok(json!({ "component": part, "file": path.display().to_string(), "had_file": previous.is_some() }))
}

fn source_keep_local(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "component.source_keep_local";
    let part = component(s, p, "component", cmd)?;
    let keep = p.get("keep").and_then(Value::as_bool).unwrap_or(true);
    let entry = s.doc_mut().sources.get_mut(&part).ok_or_else(|| bad(cmd, "that part was not copied from another design"))?;
    entry.keep_local = keep;
    Ok(json!({ "component": part, "keep_local": keep }))
}

#[cfg(test)]
#[path = "component_parts_tests.rs"]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
