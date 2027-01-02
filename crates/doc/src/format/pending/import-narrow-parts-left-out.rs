//! An `Import` feature made by this build saves `narrow_parts_left_out: true` (#45615): where the
//! check refuses a solid of its STEP text for a face, or a neck or tail of one, narrower than what the
//! check takes its edges for, the solid comes in without that part. Older designs have no such field,
//! so nothing in them is rewritten and their solids keep every face, as they were read: a sketch or a
//! feature there may name an edge of such a part, or one beside it, by the faces it lies between. The
//! last release opens a design that has it with a warning about the newer format, keeps those faces,
//! keeps the field it cannot read and saves it back as it was (`crates/doc/src/newer_file.rs`).

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// An Import that has the mark saves it and opens with it again; one without it saves none
    /// and opens without it, as a design saved before the change does. A new one has it.
    #[test]
    fn narrow_parts_left_out_is_saved_only_on_imports_that_have_it() {
        let d = crate::Document::new("A");
        let mut file: serde_json::Value = serde_json::from_str(&d.to_json()).unwrap();
        let feature = |id: u64, name: &str| {
            json!({
                "id": id,
                "name": name,
                "suppressed": false,
                "type": "import",
                "file": "block.step",
                "step": "ISO-10303-21;\nEND-ISO-10303-21;",
                "closed_surface_models": true,
                "complex_unit_factors": true,
                "param_names": []
            })
        };
        let mut newer = feature(2, "Import2");
        newer["narrow_parts_left_out"] = json!(true);
        file["features"] = json!([feature(1, "Import1"), newer]);
        let mut opened = crate::format::read(&file.to_string()).unwrap();
        let marked = |d: &crate::Document| d.features.iter().map(|f| f.narrow_parts_left_out).collect::<Vec<_>>();
        assert_eq!(marked(&opened), [false, true]);
        assert_eq!(opened.features.iter().map(|f| f.step_read_mode().narrow_parts_left_out).collect::<Vec<_>>(), [false, true]);
        let saved: serde_json::Value = serde_json::from_str(&opened.to_json()).unwrap();
        let features = saved["features"].as_array().unwrap();
        assert!(features[0].get("narrow_parts_left_out").is_none(), "{saved}");
        assert_eq!(features[1]["narrow_parts_left_out"], true);
        let again = crate::format::read(&opened.to_json()).unwrap();
        assert_eq!(again.features, opened.features);
        let kind = opened.features[0].kind.clone();
        opened.add_feature(kind, Some("New")).unwrap();
        assert_eq!(marked(&opened), [false, true, true]);
    }
}
