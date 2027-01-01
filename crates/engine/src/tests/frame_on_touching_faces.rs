//! A feature control frame goes on the one of two touching faces it is given, such as a pin's or its
//! hole's: by the body, the face's index and the point where its leader ends (#45761).

use super::*;
use solidcraft_derive::json;
use solidcraft_doc::annotations::ModelControls;
use solidcraft_kernel::api::record::Vec3;

fn refused(s: &mut Session, command: &str, params: Value) -> String {
    match s.execute(command, &params) {
        Ok(reply) => panic!("{command} should refuse: {reply}"),
        Err(e) => e.to_string(),
    }
}

/// A 40 x 40 x 20 block with a 10 mm bore through its middle, and a pin that fills the bore, in the
/// part `Fit` moved 60 along x; with an annotation plane of that part.
fn pin_in_its_bore() -> (Session, Value) {
    let mut s = Session::default();
    let part = run(&mut s, "component.create", json!({"name": "Fit", "activate": true, "grounded": false}));
    run(&mut s, "solid.box", json!({"length": 40, "width": 40, "height": 20, "body_name": "Block"}));
    let bore = json!({"diameter": 10, "height": 20, "base": [20, 20, 0], "operation": "cut", "targets": ["Block"]});
    run(&mut s, "solid.cylinder", bore);
    run(&mut s, "solid.cylinder", json!({"diameter": 10, "height": 20, "base": [20, 20, 0], "operation": "new", "body_name": "Pin"}));
    run(&mut s, "component.activate", json!({"component": "root"}));
    run(&mut s, "occurrence.move", json!({"occurrence": "Fit", "translate": [60, 0, 0], "capture": true}));
    let plane = run(&mut s, "annotation.plane.add", json!({"component": part["component"], "on": {"plane": "XY"}}))["plane"].clone();
    (s, plane)
}

/// The face of `body` at `p`, in the part's own coordinates.
fn index_at(s: &Session, body: &str, p: Vec3) -> usize {
    solidcraft_doc::appearance::faces_within(s.model.state().body(body).unwrap(), p, 1e-6)[0]
}

fn frame(plane: &Value, face: Value) -> Value {
    json!({"plane": plane, "controls": {"face": face}, "at": [50, 20], "characteristic": "cylindricity", "tolerance_mm": 0.05})
}

/// The body and the leader's end of the last frame added.
fn last(s: &Session) -> (String, Vec3) {
    match &s.doc.annotations.planes[0].frames.last().unwrap().controls {
        ModelControls::Face { face, at } => (face.body.clone(), *at),
        other => panic!("on a face: {other:?}"),
    }
}

#[test]
fn a_frame_goes_on_the_face_named_where_a_pin_fills_its_bore() {
    let (mut s, plane) = pin_in_its_bore();
    let own = Vec3::new(23.0, 24.0, 10.0);
    let placed = Vec3::new(83.0, 24.0, 10.0);
    // The point alone is on both faces.
    let why = refused(&mut s, "annotation.frame.add", frame(&plane, json!([83, 24, 10])));
    assert!(why.contains("is on 2 faces"), "{why}");
    let mut frames = Vec::new();
    for body in ["Block", "Pin"] {
        let index = index_at(&s, body, own);
        let added = run(&mut s, "annotation.frame.add", frame(&plane, json!({"body": body, "index": index, "point": [83, 24, 10]})));
        assert_eq!(added["status"], "ok", "{added}");
        assert_eq!(last(&s), (body.to_string(), placed));
        frames.push(added["id"].clone());
    }
    // An edit moves the first from the bore to the pin the same way.
    let pin = index_at(&s, "Pin", own);
    let set = json!({"controls": {"face": {"body": "Pin", "index": pin, "point": [83, 24, 10]}}});
    run(&mut s, "annotation.frame.edit", json!({"frame": frames[0], "set": set}));
    let ModelControls::Face { face, .. } = &s.doc.annotations.planes[0].frames[0].controls else { panic!("on a face") };
    assert_eq!(face.body, "Pin");
}

#[test]
fn a_point_off_the_named_face_or_a_curved_face_without_one_is_refused() {
    let (mut s, plane) = pin_in_its_bore();
    let bore = index_at(&s, "Block", Vec3::new(23.0, 24.0, 10.0));
    let off = refused(&mut s, "annotation.frame.add", frame(&plane, json!({"body": "Block", "index": bore, "point": [60, 5, 10]})));
    assert!(off.contains("is not on face") && off.contains("`Block`"), "{off}");
    let bare = refused(&mut s, "annotation.frame.add", frame(&plane, json!({"body": "Block", "index": bore})));
    assert!(bare.contains("{body, index, point}"), "{bare}");
    let half = refused(&mut s, "annotation.frame.add", frame(&plane, json!({"body": "Block", "point": [83, 24, 10]})));
    assert!(half.contains("{body, index, point}"), "{half}");
    assert!(s.doc.annotations.planes[0].frames.is_empty());
}
