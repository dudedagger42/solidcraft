// Parts with their own timelines (DM-4.4 prototype).
use crate::Session;
use serde_json::json;

fn part_names(s: &Session) -> Vec<String> {
    s.doc.parts().into_iter().filter(|p| *p != 0).filter_map(|p| s.doc.components.iter().find(|c| c.id == p)).map(|c| c.name.clone()).collect()
}

#[test]
fn new_part_is_a_component_with_its_own_timeline_and_one_undo_step() {
    let mut s = Session::default();
    assert!(!s.doc.has_parts(), "a new design is one part, the design");
    let made = s.execute("part.create", &json!({})).unwrap();
    let id = made["part"].as_u64().unwrap();
    assert_eq!(part_names(&s), vec!["Part 2".to_string()]);
    assert_eq!(s.active_component, id, "the new part is active");
    s.execute("solid.box", &json!({"length": 1, "width": 1, "height": 1, "body_name": "A"})).unwrap();
    let f = s.doc.features.last().unwrap();
    assert_eq!(s.doc.part_of(f.component), id, "its features go in it");
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!s.doc.has_parts());
}

#[test]
fn make_part_flags_a_component_and_round_trips() {
    let mut s = Session::default();
    s.execute("component.create", &json!({ "name": "Inner" })).unwrap();
    s.execute("component.create", &json!({ "name": "Deep" })).unwrap();
    let inner = s.doc.components.iter().find(|c| c.name == "Inner").unwrap().id;
    let deep = s.doc.components.iter().find(|c| c.name == "Deep").unwrap().id;
    assert_eq!(s.doc.part_of(deep), 0);
    s.execute("component.make_part", &json!({ "component": "Inner" })).unwrap();
    assert_eq!(s.doc.part_of(deep), inner, "a component inside a part belongs to it");
    assert!(s.execute("component.make_part", &json!({ "component": "root" })).is_err());
    let read = solidcraft_doc::Document::from_json(&s.doc.to_json()).unwrap();
    assert!(read.components.iter().find(|c| c.name == "Inner").unwrap().timeline);
    assert!(!s.doc.to_json().contains("\"timeline\": false"), "the flag is only saved when set");
    let plain = solidcraft_doc::Document::from_json(&Session::default().doc.to_json()).unwrap();
    assert!(!plain.has_parts(), "an old design opens as one part");
}

#[test]
fn move_bodies_to_a_new_part_brings_their_history() {
    let mut s = Session::default();
    s.execute("sketch.create", &json!({"plane": "XY"})).unwrap();
    s.execute("sketch.rectangle.two_point", &json!({"p0": [0, 0], "p1": [10, 10]})).unwrap();
    s.execute("sketch.finish", &json!({})).unwrap();
    s.execute("solid.extrude", &json!({"distance": 2, "operation": "new", "body_name": "Plate"})).unwrap();
    let out = s.execute("part.move_bodies", &json!({"bodies": ["Plate"], "new": true})).unwrap();
    assert_eq!(out["mode"], json!("history"), "{out}");
    let part = out["part"].as_u64().unwrap();
    assert!(s.doc.features.iter().all(|f| s.doc.part_of(f.component) == part), "the sketch and extrude moved");
}

#[test]
fn extrude_into_a_new_part_keeps_the_sketch_where_it_is() {
    let mut s = Session::default();
    s.execute("sketch.create", &json!({"plane": "XY"})).unwrap();
    s.execute("sketch.rectangle.two_point", &json!({"p0": [0, 0], "p1": [10, 10]})).unwrap();
    s.execute("sketch.finish", &json!({})).unwrap();
    let sketch = s.doc.features.last().unwrap().id;
    let part = s.execute("part.create", &json!({"name": "Lid"})).unwrap()["part"].as_u64().unwrap();
    s.execute("solid.extrude", &json!({"sketch": sketch, "distance": 2, "operation": "new", "body_name": "Lid"})).unwrap();
    let f = s.doc.features.last().unwrap();
    assert_eq!(s.doc.part_of(f.component), part);
    assert!(s.model.result(f.id).is_some_and(|r| r.error.is_none()), "the extrude builds from the other part's sketch");
    assert_eq!(s.doc.part_of(s.doc.feature(sketch).unwrap().component), 0);
}

#[test]
fn insert_copy_brings_the_files_history_as_a_new_part() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-insert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bracket.sc");
    let mut src = Session::default();
    src.execute("solid.box", &json!({"length": 10, "width": 20, "height": 3, "body_name": "Plate"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let mut s = Session::default();
    s.execute("solid.box", &json!({"length": 1, "width": 1, "height": 1, "body_name": "Mine"})).unwrap();
    let out = s.execute("component.insert_copy", &json!({"path": file})).unwrap();
    let parts: Vec<u64> = out["parts"].as_array().unwrap().iter().filter_map(serde_json::Value::as_u64).collect();
    assert_eq!(parts.len(), 1, "{out}");
    let part = parts[0];
    assert_eq!(s.doc.components.iter().find(|c| c.id == part).unwrap().name, "bracket");
    assert!(s.doc.features.iter().any(|f| s.doc.part_of(f.component) == part), "its history came along");
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!s.doc.has_parts(), "one undo step");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_copy_remembers_its_source_and_sees_it_change() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-source-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bracket.sc");
    let mut src = Session::default();
    src.execute("solid.box", &json!({"length": 10, "width": 20, "height": 3, "body_name": "Plate"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let mut s = Session::default();
    let part = s.execute("component.insert_copy", &json!({"path": file})).unwrap()["parts"][0].as_u64().unwrap();
    let source = s.doc.sources.get(&part).expect("the source is remembered").clone();
    assert_eq!(source.file_sha256.len(), 64);
    assert!(source.base.contains("Plate"), "the copied version is kept as the base");
    let read = solidcraft_doc::Document::from_json(&s.doc.to_json()).unwrap();
    assert_eq!(read.sources.get(&part), Some(&source), "it round-trips");
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["changed"], json!(false), "{links}");
    src.execute("solid.box", &json!({"length": 1, "width": 1, "height": 1, "body_name": "More"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["changed"], json!(true), "{links}");
    s.execute("component.source_relink", &json!({"component": part, "path": dir.join("gone.sc")})).unwrap();
    assert_eq!(s.execute("component.copy_sources", &json!({})).unwrap()["links"][0]["found"], json!(false));
    s.execute("component.source_forget", &json!({"component": part})).unwrap();
    assert!(s.doc.sources.is_empty());
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!s.doc.sources.is_empty(), "Forget Source undoes");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A source file `bracket.sc` with a 10 x 20 x 3 Plate, and a design that inserted a copy of it
/// after a Block of its own, with a cut of the design's through the Plate after that.
fn synced_copy(dir: &std::path::Path) -> (Session, Session, std::path::PathBuf, u64) {
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join("bracket.sc");
    let mut src = Session::default();
    src.execute("solid.box", &json!({"length": 10, "width": 20, "height": 3, "body_name": "Plate", "name": "PlateBox"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let mut s = Session::default();
    s.execute("solid.box", &json!({"length": 1, "width": 1, "height": 1, "corner": [50, 0, 0], "body_name": "Block"})).unwrap();
    let part = s.execute("component.insert_copy", &json!({"path": file})).unwrap()["parts"][0].as_u64().unwrap();
    s.execute("component.activate", &json!({"component": "root"})).unwrap();
    s.execute(
        "solid.box",
        &json!({"length": 2, "width": 2, "height": 10, "corner": [4, 4, -2], "operation": "cut", "targets": ["Plate"], "name": "Notch"}),
    )
    .unwrap();
    (src, s, file, part)
}

fn volume(s: &Session, body: &str) -> f64 {
    s.model.state().body(body).map(|b| solidcraft_kernel::measure(&b.body).unwrap().volume).unwrap_or(0.0)
}

#[test]
fn a_copy_follows_its_source_in_place() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-update-{}", std::process::id()));
    let (mut src, mut s, file, part) = synced_copy(&dir);
    let cut = volume(&s, "Plate");
    assert!((cut - (600.0 - 12.0)).abs() < 1e-6, "the design's notch cuts the copied Plate: {cut}");
    let placed = s.doc.occurrence_of(part).unwrap().id;
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["edited"], json!(false), "{links}");
    // The source gets taller and gains a feature.
    src.execute("timeline.edit", &json!({"feature": "PlateBox", "set": {"height": "5"}})).unwrap();
    src.execute("solid.box", &json!({"length": 2, "width": 2, "height": 2, "corner": [0, 0, 5], "body_name": "Tab", "name": "TabBox"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["changed"], json!(true), "{links}");
    let names: Vec<&str> = links["links"][0]["source_changes"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
    assert!(names.contains(&"PlateBox") && names.contains(&"TabBox"), "{links}");
    s.execute("component.source_update", &json!({"component": part})).unwrap();
    assert_eq!(s.doc.occurrence_of(part).map(|o| o.id), Some(placed), "the same part, in the same placement");
    let cut = volume(&s, "Plate");
    assert!((cut - (1000.0 - 20.0)).abs() < 1e-6, "the taller Plate keeps its name, and the design's notch still cuts it: {cut}");
    assert!(volume(&s, "Tab") > 0.0, "the new feature came along");
    let order: Vec<&str> = s.doc.features.iter().map(|f| f.name.as_str()).collect();
    let notch = order.iter().position(|n| *n == "Notch").unwrap();
    assert!(s.doc.features[..notch].iter().filter(|f| s.doc.component_within(f.component, part)).count() == 2, "in its old place: {order:?}");
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["changed"], json!(false), "{links}");
    s.execute("edit.undo", &json!({})).unwrap();
    assert!((volume(&s, "Plate") - 588.0).abs() < 1e-6, "one undo step back");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_edited_copy_pushes_to_its_source_or_keeps_local() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-push-{}", std::process::id()));
    let (_src, mut s, file, part) = synced_copy(&dir);
    let plate = s.doc.features.iter().find(|f| s.doc.component_within(f.component, part)).unwrap().id;
    s.execute("timeline.edit", &json!({"feature": plate, "set": {"length": "12"}})).unwrap();
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["edited"], json!(true), "{links}");
    assert_eq!(links["links"][0]["local_changes"][0]["change"], json!("changed"), "{links}");
    s.execute("component.source_keep_local", &json!({"component": part})).unwrap();
    assert!(s.doc.sources[&part].keep_local);
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!s.doc.sources[&part].keep_local, "Keep Local undoes");
    s.execute("component.source_push", &json!({"component": part})).unwrap();
    let pushed = Session::opened(super::read_design_bytes(&std::fs::read(&file).unwrap()).unwrap(), None);
    let size = volume(&pushed, "Plate");
    assert!((size - 720.0).abs() < 1e-6, "the source has the edit (and not the design's notch): {size}");
    let links = s.execute("component.copy_sources", &json!({})).unwrap();
    assert_eq!(links["links"][0]["changed"], json!(false), "{links}");
    assert_eq!(links["links"][0]["edited"], json!(false), "{links}");
    let _ = std::fs::remove_dir_all(&dir);
}
