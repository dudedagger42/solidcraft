//! A `SplitFace` feature made by this build saves `seams_apart: true` (#45901): where its tool runs
//! along an edge the face already had, as the seam of a round face, the pieces on either side stay
//! apart there too, and a later Offset Face, Shell, Draft or Delete Face takes only the picked one.
//! Older designs have no such field, so nothing in them is rewritten and those features go on taking
//! both pieces, because later features stand on what they made. Edit Feature gives
//! it the field where it changes the split. The last release opens a design that has it with a
//! warning about the newer format, takes both pieces, keeps the field it cannot read and saves it back as it was
//! (`crates/doc/src/newer_file.rs`).

#[cfg(test)]
mod tests {
    use crate::{FacePick, FeatureKind, PlaneRef};

    /// A split that has the mark saves it and opens with it again; one without it saves none and
    /// opens without it, as a design saved before the change does.
    #[test]
    fn seams_apart_is_saved_only_on_splits_that_have_it() {
        let mut d = crate::Document::new("A");
        for seams_apart in [false, true] {
            let kind = FeatureKind::SplitFace {
                faces: vec![FacePick(cad_values::Vec3::new(0.0, 0.0, 10.0))],
                body: None,
                face_bodies: Vec::new(),
                plane: PlaneRef::Origin { name: "XY".into() },
                tool: None,
                sketch: None,
                loops: false,
                wires: Vec::new(),
                direction: None,
                drawn_polylines: false,
                whole_curves: false,
                swept_through: false,
                seams_apart,
            };
            d.add_feature(kind, None).unwrap();
        }
        let saved: serde_json::Value = serde_json::from_str(&d.to_json()).unwrap();
        let features = saved["features"].as_array().unwrap();
        assert!(features[0].get("seams_apart").is_none(), "{saved}");
        assert_eq!(features[1]["seams_apart"], true);
        assert_eq!(crate::format::read(&d.to_json()).unwrap().features, d.features);
    }
}
