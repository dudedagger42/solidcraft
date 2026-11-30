//! DM-4.4 prototype: parts in the History bar, the Browser and Extrude.

use serde_json::json;

use crate::scenario::Harness;

#[test]
fn history_bar_shows_one_parts_timeline() {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "Base"})).unwrap();
    assert_eq!(crate::timeline_scope::shown(&h.app), None, "no parts: the whole design");
    let part = h.app.run("part.create", json!({"name": "Lid"})).unwrap()["part"].as_u64().unwrap();
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [0, 0, 10], "body_name": "Cap"})).unwrap();
    h.frames(2);
    assert_eq!(crate::timeline_scope::shown(&h.app), Some(part));
    let within = crate::timeline_scope::components_within(&h.app, part);
    let lid: Vec<_> = h.app.session.doc.features.iter().filter(|f| within.contains(&f.component)).collect();
    assert_eq!(lid.len(), 1, "only the Lid's feature");
    h.app.run("component.activate", json!({"component": "root"})).unwrap();
    h.frames(2);
    assert_eq!(crate::timeline_scope::shown(&h.app), Some(0), "the design's own part");
    assert!(!crate::timeline_scope::components_within(&h.app, 0).contains(&part), "the Lid's timeline is its own");
}

#[test]
fn extrude_new_part_makes_the_part_then_the_feature_in_one_step() {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.run("sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [10, 10]})).unwrap();
    h.app.finish_sketch();
    h.app.start("solid.extrude");
    h.frames(2);
    {
        let d = h.app.dialog.as_mut().expect("Extrude opened");
        d.op_auto.manual = true;
        d.extra.insert("new_part".into(), json!(true));
        d.extra.insert("part_name".into(), json!("Lid"));
    }
    let cmds = crate::dialogs::apply_commands(&h.app, h.app.dialog.as_ref().unwrap()).unwrap();
    assert_eq!(cmds[0].0, "part.create", "{cmds:?}");
    assert_eq!(cmds[0].1["name"], json!("Lid"));
    assert!(cmds.iter().all(|(_, p)| p.get("new_part").is_none()), "the window's own choice is no parameter");
    let done = h.app.session.scratch().compute_commands(&cmds, None).unwrap();
    h.app.session.accept_commands(done).unwrap();
    let lid = h.app.session.doc.components.iter().find(|c| c.name == "Lid").expect("the part").id;
    let last = h.app.session.doc.features.last().unwrap();
    assert_eq!(h.app.session.doc.part_of(last.component), lid);
}

#[test]
fn move_to_part_brings_a_bodys_history() {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "Base"})).unwrap();
    h.app.run("part.create", json!({"name": "Lid", "activate": false})).unwrap();
    h.frames(2);
    let out = h.app.run("part.move_bodies", json!({"bodies": ["Base"], "part": "Lid"})).unwrap();
    assert_eq!(out["mode"], json!("history"), "{out}");
}

#[test]
fn combine_new_part_puts_the_result_in_a_new_part() {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "A"})).unwrap();
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "corner": [5, 0, 0], "body_name": "B"})).unwrap();
    h.app.run("select.set", json!({"items": []})).unwrap();
    h.app.start("solid.combine");
    h.frames(2);
    {
        let d = h.app.dialog.as_mut().expect("Combine opened");
        d.inputs[0].items = vec![solidcraft_engine::Sel::Body { name: "A".into() }];
        d.inputs[1].items = vec![solidcraft_engine::Sel::Body { name: "B".into() }];
        d.extra.insert("combine_part".into(), json!(true));
    }
    let cmds = crate::dialogs::apply_commands(&h.app, h.app.dialog.as_ref().unwrap()).unwrap();
    assert_eq!(cmds.last().unwrap().0, "component.make_part", "{cmds:?}");
    let done = h.app.session.scratch().compute_commands(&cmds, None).unwrap();
    h.app.session.accept_commands(done).unwrap();
    let part = h.app.session.doc.components.iter().find(|c| c.name == "Part 2").expect("the part");
    assert!(part.timeline);
}

#[test]
fn insert_as_copy_runs_beside_the_window_and_makes_a_part() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-ui-insert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bracket.sc");
    let mut src = solidcraft_engine::Session::default();
    src.execute("solid.box", &json!({"length": 10, "width": 20, "height": 3, "body_name": "Plate"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let mut h = Harness::new();
    h.app.home.open = false;
    let mut request = crate::file_load::Request::new(&file.to_string_lossy(), crate::file_load::Kind::InsertDesign);
    request.options.insert("as_copy".into(), json!(true));
    crate::file_load::begin_request(&mut h.app, request).unwrap();
    h.settle();
    let part = h.app.session.doc.components.iter().find(|c| c.name == "bracket").expect("the copy");
    assert!(part.timeline);
    assert!(h.app.session.doc.links.is_empty(), "a copy, not a link");
    let _ = std::fs::remove_dir_all(&dir);
}

fn link_answer(h: &mut Harness) {
    h.frames(1);
    for _ in 0..2000 {
        if !h.app.tree.links.busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.frames(1);
    }
    h.frames(1);
}

#[test]
fn a_copied_part_shows_the_changed_badge_when_its_source_changes() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-ui-badge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bracket.sc");
    let mut src = solidcraft_engine::Session::default();
    src.execute("solid.box", &json!({"length": 10, "width": 20, "height": 3, "body_name": "Plate"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let mut h = Harness::new();
    h.app.home.open = false;
    let part = h.app.run("component.insert_copy", json!({"path": file})).unwrap()["parts"][0].as_u64().unwrap();
    link_answer(&mut h);
    assert_eq!(h.app.tree.links.get(part).map(|b| b.state), Some(crate::browser_links::LinkState::Linked));
    // Kept local, so the change shows rather than being taken in (build 8 sync).
    h.app.run("component.source_keep_local", json!({"component": part})).unwrap();
    link_answer(&mut h);
    src.execute("solid.box", &json!({"length": 1, "width": 1, "height": 1, "body_name": "More"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    h.frame_with(vec![egui::Event::WindowFocused(true)]);
    link_answer(&mut h);
    assert_eq!(h.app.tree.links.get(part).map(|b| b.state), Some(crate::browser_links::LinkState::Changed));
    let items = crate::context_menu::items(&h.app, &crate::context_menu::Target::Component { id: part });
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert!(ids.contains(&"ui.dm44OpenSource") && ids.contains(&"component.source_forget"), "{ids:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_history_can_be_grouped_by_part() {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "Base"})).unwrap();
    h.app.run("part.create", json!({"name": "Lid"})).unwrap();
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [0, 0, 10], "body_name": "Cap"})).unwrap();
    h.frames(2);
    let items = crate::timeline::transport_items(&h.app);
    let toggle = items.iter().find(|i| i.id == "ui.historyPartTree").expect("the option shows with parts");
    crate::context_menu::run_item(&mut h.app, toggle, egui::Pos2::ZERO);
    assert!(h.app.tree.part_tree);
    h.frames(6);
    assert!(crate::scenario::handle_at("history-part:Lid").is_some(), "the Part History window draws the part nodes");
}

/// Two parts with a box each, the Lid active.
fn two_parts() -> Harness {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "Base", "name": "BaseBox"})).unwrap();
    h.app.run("part.create", json!({"name": "Lid"})).unwrap();
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [0, 0, 10], "body_name": "Cap", "name": "CapBox"})).unwrap();
    h
}

/// Holds the rows panel's content at `height` and lets the panel take it.
fn held_at(h: &mut Harness, height: f32) -> serde_json::Value {
    crate::timeline::parts_rows::pin(Some(height));
    h.frames(8);
    crate::timeline::parts_rows::format_state()
}

#[test]
fn the_part_rows_follow_the_panels_height() {
    use crate::timeline::parts_rows::{LABEL_STRIP, ROW_HEIGHT};
    let mut h = two_parts();
    h.frames(10);
    assert!(crate::parts_ui::rows_panel(&h.app), "a design with parts: the part rows");
    let rows = crate::timeline::parts_rows::rows(&h.app);
    assert_eq!(rows.len(), 2, "the design's row and the Lid's");
    // Two parts open with both rows showing.
    let state = crate::timeline::parts_rows::format_state();
    assert_eq!(state["layout"], "rows", "{state}");
    let base = crate::scenario::handle_at("timeline:BaseBox").expect("the design's row draws its feature");
    let cap = crate::scenario::handle_at("timeline:CapBox").expect("the Lid's row draws its feature");
    assert!(cap.y > base.y + 30.0, "one row per part: {base:?} {cap:?}");
    assert!((cap.x - base.x - 32.0).abs() < 0.5, "the next place in the one history: {base:?} {cap:?}");
    assert!(crate::scenario::handle_at("part_row:Lid").is_some(), "a label per row");
    // One row: the one bar, each run's label inline before it.
    let state = held_at(&mut h, ROW_HEIGHT);
    assert_eq!(state["layout"], "inline", "{state}");
    let base = crate::scenario::handle_at("timeline:BaseBox").unwrap();
    let cap = crate::scenario::handle_at("timeline:CapBox").unwrap();
    assert!((base.y - cap.y).abs() < 0.5, "one bar: {base:?} {cap:?}");
    assert!(cap.x - base.x > 40.0, "the Lid's label sits between the runs: {base:?} {cap:?}");
    let tag = crate::parts_ui::tag(&h.app, rows[1].0);
    let label = crate::scenario::handle_at(&format!("dm44_run:{tag} Lid")).expect("the Lid's run label");
    assert!(label.x < cap.x && (label.y - cap.y).abs() < 4.0, "inline before its run: {label:?} {cap:?}");
    // A label strip taller: the labels above the bar, the chips at their places.
    let state = held_at(&mut h, ROW_HEIGHT + LABEL_STRIP);
    assert_eq!(state["layout"], "above", "{state}");
    let base = crate::scenario::handle_at("timeline:BaseBox").unwrap();
    let cap = crate::scenario::handle_at("timeline:CapBox").unwrap();
    assert!((base.y - cap.y).abs() < 0.5 && (cap.x - base.x - 32.0).abs() < 0.5, "{base:?} {cap:?}");
    let label = crate::scenario::handle_at(&format!("dm44_run:{tag} Lid")).unwrap();
    assert!(label.y < cap.y - 14.0, "above the bar: {label:?} {cap:?}");
    // Between the formats the rows are part way apart.
    let state = held_at(&mut h, ROW_HEIGHT + LABEL_STRIP + 10.0);
    assert_eq!(state["layout"], "between", "{state}");
    let spread = state["spread"].as_f64().unwrap();
    assert!(spread > 0.2 && spread < 0.8, "{state}");
    crate::timeline::parts_rows::pin(None);
    // (The glide to the nearest notch on release needs the real panel host: checked in the app.)
}

#[test]
fn the_history_has_no_layout_toggles_with_parts() {
    let h = two_parts();
    let ids: Vec<String> = crate::timeline::transport_items(&h.app).iter().map(|i| i.id.clone()).collect();
    for gone in ["ui.dm44RowsStyle", "ui.dm44PartFilter", "ui.dm44Cues", "ui.timeline2dLargeChips"] {
        assert!(!ids.iter().any(|id| id == gone), "{gone} is gone: {ids:?}");
    }
    let ids: Vec<String> = crate::timeline_2d::option_items(&h.app).iter().map(|i| i.id.clone()).collect();
    assert!(!ids.iter().any(|id| id == "ui.timeline2dLargeChips"), "{ids:?}");
}

#[test]
fn a_part_tag_is_its_letters_and_its_size() {
    use crate::parts_ui::{size_char, tag_letters};
    assert_eq!(tag_letters("Bracket"), "BR");
    assert_eq!(tag_letters("Base Plate"), "BP");
    assert_eq!(tag_letters("left side panel"), "LS");
    assert_eq!(tag_letters("dm44-interleaved"), "DI");
    assert_eq!(size_char(5.0), '0');
    assert_eq!(size_char(100.0), '4');
    assert_eq!(size_char(5000.0), 'A');
    assert_eq!(size_char(1.0e12), 'Z');
    let mut h = two_parts();
    h.frames(3);
    let lid = h.app.session.doc.components.iter().find(|c| c.name == "Lid").unwrap().id;
    assert_eq!(crate::parts_ui::tag(&h.app, lid), "LI0", "a 5 mm Lid");
    h.app.run("component.metadata.set", json!({"component": lid, "properties": {"Tag": "CV9"}})).unwrap();
    assert_eq!(crate::parts_ui::tag(&h.app, lid), "CV9", "its Tag property overrides it");
}

#[test]
fn the_vertical_history_draws_each_part_as_a_node_of_its_tree() {
    let mut h = two_parts();
    let items = crate::timeline::transport_items(&h.app);
    let group = items.iter().find(|i| i.id == "ui.historyPartTree").expect("the option shows with parts");
    crate::context_menu::run_item(&mut h.app, group, egui::Pos2::ZERO);
    h.frames(6);
    assert!(h.app.preferences.timeline_left, "docked at the left");
    let lid = crate::scenario::handle_at("history-part:Lid").expect("the Lid's node");
    let cap = crate::scenario::handle_at("timeline:CapBox").expect("its feature, drawn as a History row");
    assert!(cap.y > lid.y, "inside the node, below its row");
    assert!(cap.x >= lid.x - 200.0);
    assert!(crate::scenario::handle_at("timeline:rollback").is_some(), "the marker");
}

#[test]
fn joints_are_hidden_with_parts_until_asked_for() {
    let h = two_parts();
    crate::parts_ui::set_show_joints(false);
    assert!(!crate::parts_ui::show_joints(&h.app));
    let items = crate::timeline::transport_items(&h.app);
    assert!(items.iter().any(|i| i.id == "ui.dm44Joints"), "Show Joints is in the History's menu");
    let mut h = h;
    let show = items.iter().find(|i| i.id == "ui.dm44Joints").unwrap().clone();
    crate::context_menu::run_item(&mut h.app, &show, egui::Pos2::ZERO);
    assert!(crate::parts_ui::show_joints(&h.app));
    crate::parts_ui::set_show_joints(false);
}

#[test]
fn a_hovered_chip_lights_its_part_in_the_view() {
    let mut h = two_parts();
    h.frames(3);
    let lid = h.app.session.doc.components.iter().find(|c| c.name == "Lid").unwrap().id;
    crate::parts_ui::chip_hover(&mut h.app, Some(lid));
    assert_eq!(crate::parts_ui::chip_hover_part(), Some(lid));
    assert!(h.app.viewport.hover_bodies.iter().any(|b| b == "Cap"), "{:?}", h.app.viewport.hover_bodies);
    crate::parts_ui::chip_hover(&mut h.app, None);
    assert!(!h.app.viewport.hover_bodies.iter().any(|b| b == "Cap"), "taken back");
}

/// Frames until `done`, answering the link checks in between (at most a few hundred).
fn until(h: &mut Harness, done: impl Fn(&Harness) -> bool) -> bool {
    for _ in 0..40 {
        if done(h) {
            return true;
        }
        // The source files are looked at once a second.
        std::thread::sleep(std::time::Duration::from_millis(60));
        h.frame_with(vec![egui::Event::WindowFocused(true)]);
        link_answer(h);
    }
    done(h)
}

#[test]
fn a_copied_part_follows_its_source_and_asks_when_both_changed() {
    let dir = std::env::temp_dir().join(format!("solidcraft-dm44-ui-sync-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bracket.sc");
    let mut src = solidcraft_engine::Session::default();
    src.execute("solid.box", &json!({"length": 10, "width": 20, "height": 3, "body_name": "Plate", "name": "PlateBox"})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let mut h = Harness::new();
    h.app.home.open = false;
    let part = h.app.run("component.insert_copy", json!({"path": file})).unwrap()["parts"][0].as_u64().unwrap();
    link_answer(&mut h);
    // Saved in the source with no edits here: the part takes it by itself, with a notice.
    src.execute("timeline.edit", &json!({"feature": "PlateBox", "set": {"height": "5"}})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let updated = until(&mut h, |_| crate::part_sync::state()["notice"].as_str().is_some_and(|n| n.contains("updated from bracket.sc")));
    assert!(updated, "{}", crate::part_sync::state());
    let height = |h: &Harness| {
        let feature = h.app.session.doc.features.iter().find(|f| h.app.session.doc.component_within(f.component, part)).unwrap();
        serde_json::to_value(&feature.kind).unwrap().to_string()
    };
    assert!(height(&h).contains('5'), "{}", height(&h));
    // Edited here, then saved in the source too: nothing is overwritten, a dialog asks.
    let feature = h.app.session.doc.features.iter().find(|f| h.app.session.doc.component_within(f.component, part)).unwrap().id;
    h.app.run("timeline.edit", json!({"feature": feature, "set": {"length": "12"}})).unwrap();
    assert!(until(&mut h, |h| crate::part_sync::status(&h.app, part) == Some("Edited here")), "the part says it was edited here");
    src.execute("timeline.edit", &json!({"feature": "PlateBox", "set": {"width": "25"}})).unwrap();
    src.execute("file.save", &json!({"path": file})).unwrap();
    let asked = until(&mut h, |_| crate::part_sync::state()["dialog"]["conflict"] == json!(part));
    assert!(asked, "{}", crate::part_sync::state());
    let sync = h.app.tree.links.get(part).and_then(|b| b.sync.clone()).unwrap();
    assert!(sync.there.iter().any(|c| c.contains("PlateBox")) && !sync.here.is_empty(), "{sync:?}");
    // Keep Both: the part keeps its edit and stops following.
    crate::part_sync::keep_local(&mut h.app, part, true);
    assert!(h.app.session.doc.sources[&part].keep_local);
    assert!(height(&h).contains("12"), "the edit here stays");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Show Joints and what is drawn agree: hidden, neither the History nor the Browser shows the
/// joint and the menu offers Show; shown, both show it and the menu offers Hide. In the bottom
/// rows panel and in the vertical part tree.
#[test]
fn show_joints_and_the_drawn_joints_agree() {
    let mut h = two_parts();
    h.app.run("joint.as_built", json!({"type": "rigid", "a": 0, "b": "Lid", "name": "Hinge"})).unwrap();
    crate::parts_ui::set_show_joints(false);
    let label = |h: &Harness| {
        let items = crate::timeline::transport_items(&h.app);
        items.iter().find(|i| i.id == "ui.dm44Joints").expect("the joints item").label.clone()
    };
    let drawn = |h: &mut Harness| {
        crate::scenario::clear_handles();
        h.frames(4);
        let history = crate::scenario::handle_at("timeline-joint:Hinge").is_some();
        (history, crate::scenario::handle_at("row:Hinge").is_some())
    };
    for left in [false, true] {
        h.app.preferences.timeline_left = left;
        assert_eq!(drawn(&mut h), (false, false), "left {left}: hidden by default");
        assert_eq!(label(&h), "Show Joints");
        let items = crate::timeline::transport_items(&h.app);
        let item = items.iter().find(|i| i.id == "ui.dm44Joints").unwrap().clone();
        crate::context_menu::run_item(&mut h.app, &item, egui::Pos2::ZERO);
        assert_eq!(drawn(&mut h), (true, true), "left {left}: shown in the History and the Browser");
        assert_eq!(label(&h), "Hide Joints");
        let items = crate::timeline::transport_items(&h.app);
        let item = items.iter().find(|i| i.id == "ui.dm44Joints").unwrap().clone();
        crate::context_menu::run_item(&mut h.app, &item, egui::Pos2::ZERO);
        assert_eq!(drawn(&mut h), (false, false), "left {left}: hidden again");
        assert_eq!(label(&h), "Show Joints");
    }
}

/// Bracket (A1, A2, later A3) and Plate (B1, later B2), interleaved in time: A1 A2 B1 A3 B2,
/// shown in the vertical tree grouped by part.
fn interleaved_tree() -> Harness {
    let mut h = Harness::new();
    h.app.home.open = false;
    let bracket = h.app.run("part.create", json!({"name": "Bracket"})).unwrap()["part"].as_u64().unwrap();
    let boxed = |h: &mut Harness, name: &str, x: i32| {
        h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [x, 0, 0], "name": name, "body_name": name})).unwrap();
    };
    boxed(&mut h, "A1", 0);
    boxed(&mut h, "A2", 10);
    let plate = h.app.run("part.create", json!({"name": "Plate"})).unwrap()["part"].as_u64().unwrap();
    boxed(&mut h, "B1", 20);
    h.app.run("component.activate", json!({"component": bracket})).unwrap();
    boxed(&mut h, "A3", 30);
    h.app.run("component.activate", json!({"component": plate})).unwrap();
    boxed(&mut h, "B2", 40);
    h.app.run("component.activate", json!({"component": bracket})).unwrap();
    let items = crate::timeline::transport_items(&h.app);
    let tree = items.iter().find(|i| i.id == "ui.historyPartTree").expect("the part tree option").clone();
    crate::context_menu::run_item(&mut h.app, &tree, egui::Pos2::ZERO);
    h.frames(6);
    assert!(h.app.preferences.timeline_left);
    h
}

fn handle_y(name: &str) -> f32 {
    crate::scenario::handle_at(name).unwrap_or_else(|| panic!("no handle {name}")).y
}

fn redrawn(h: &mut Harness) {
    crate::scenario::clear_handles();
    h.frames(4);
}

/// Option B: the marker shows only in the active part's node, after its last feature that runs;
/// the other nodes show none.
#[test]
fn the_marker_sits_only_in_the_active_parts_node() {
    let mut h = interleaved_tree();
    h.app.run("timeline.roll_to", json!({"position": 2})).unwrap();
    redrawn(&mut h);
    let marker = handle_y("timeline:rollback");
    assert!(handle_y("timeline:A2") < marker && marker < handle_y("timeline:A3"), "after A2, before A3 in the Bracket");
    assert!(marker < handle_y("history-part:Plate"), "not in the Plate's node");
    let plate = h.app.session.doc.components.iter().find(|c| c.name == "Plate").unwrap().id;
    h.app.run("component.activate", json!({"component": plate})).unwrap();
    redrawn(&mut h);
    let marker = handle_y("timeline:rollback");
    assert!(handle_y("history-part:Plate") < marker && marker < handle_y("timeline:B1"), "at the top of the Plate's node");
}

/// Dragged, the marker snaps between the active part's own features: above A3 it goes just after
/// A2 (so B1, later in time, rolls back too); at the node's bottom it rolls to the end.
#[test]
fn the_marker_drag_snaps_between_the_active_parts_features() {
    let mut h = interleaved_tree();
    let a3 = crate::scenario::handle_at("timeline:A3").unwrap();
    let above = handle_y("timeline:A3") - (handle_y("timeline:A3") - handle_y("timeline:A2")) / 2.0;
    h.step(&json!({"drag": [{"handle": "timeline:rollback"}, [a3.x, above]], "steps": 6})).unwrap();
    h.frames(3);
    assert_eq!(h.app.session.doc.marker, Some(2), "just after A2");
    redrawn(&mut h);
    let bottom = handle_y("timeline:A3") + 14.0;
    h.step(&json!({"drag": [{"handle": "timeline:rollback"}, [a3.x, bottom]], "steps": 6})).unwrap();
    h.frames(3);
    assert_eq!(h.app.session.doc.marker, None, "the node's bottom is the end of the history");
    // Over the Plate's rows, the nearest place is still in the Bracket's node.
    redrawn(&mut h);
    h.app.run("timeline.roll_to", json!({"position": 1})).unwrap();
    redrawn(&mut h);
    let b2 = handle_y("timeline:B2");
    h.step(&json!({"drag": [{"handle": "timeline:rollback"}, [a3.x, b2]], "steps": 6})).unwrap();
    h.frames(3);
    assert_eq!(h.app.session.doc.marker, None, "never a place between another part's features");
}

/// Later features dim in every part; a part all later dims whole, one partly rolled back counts
/// k/n, and the status row says how far, with Roll to end.
#[test]
fn rolled_back_parts_dim_count_and_the_status_row_rolls_to_the_end() {
    let mut h = interleaved_tree();
    assert!(crate::scenario::handle_at("history:rolled-back").is_none(), "at the end: no status row");
    h.app.run("timeline.roll_to", json!({"position": 2})).unwrap();
    redrawn(&mut h);
    assert!(crate::scenario::handle_at("history-part-later:Plate").is_some(), "B1 and B2 both come later");
    assert!(crate::scenario::handle_at("history-part-count:Bracket:2/3").is_some(), "the Bracket runs 2 of 3");
    assert!(crate::scenario::handle_at("history-part-later:Bracket").is_none());
    assert!(crate::scenario::handle_at("history:rolled-back").is_some(), "Rolled back 2/5");
    h.app.run("timeline.roll_to", json!({"position": 3})).unwrap();
    redrawn(&mut h);
    assert!(crate::scenario::handle_at("history-part-count:Plate:1/2").is_some(), "B1 runs now");
    h.step(&json!({"click": {"handle": "history:roll-to-end"}})).unwrap();
    h.frames(3);
    assert_eq!(h.app.session.doc.marker, None);
    redrawn(&mut h);
    assert!(crate::scenario::handle_at("history:rolled-back").is_none());
}
