//! probe only (#22948): the fixture's export line #8 and every line, to diff two heads.
use solidcraft_kernel::{ExportBody, StepHeader, step_export_bodies, step_import};

#[test]
fn probe_22948_export_lines() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let name = "tests/step-regressions/tube_fitted_edge_seam_vertex.step";
    let text = std::fs::read_to_string(root.join(name)).unwrap();
    let imp = step_import(&text).unwrap();
    println!("PROBE warnings {:?}", imp.warnings);
    let bodies: Vec<ExportBody> = imp.bodies.iter().map(|b| ExportBody { name: b.name.clone(), body: &b.body, color: b.color }).collect();
    let header = StepHeader { file_name: "tube_fitted_edge_seam_vertex.step".into(), ..Default::default() };
    let out = step_export_bodies(&bodies, &header).unwrap();
    for l in String::from_utf8_lossy(&out).lines() {
        if l.starts_with("#8=") || l.contains("UNCERTAINTY") {
            println!("PROBE8 {l}");
        }
        println!("PROBEL {l}");
    }
}
