//! Scratch (lane lf7, never in a PR): runs the goldens binary over every unit.
#[test]
#[ignore = "scratch"]
fn lf7_goldens_all() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_goldens"))
        .args(["--unit", "blend.fillet_executive_p3", "--unit", "blend.fillet_standard_solver_p2", "--unit", "surface.surface_p1", "--goldens", "--no-report"])
        .current_dir(root)
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&out.stdout));
    println!("{}", String::from_utf8_lossy(&out.stderr));
    println!("goldens exit {:?}", out.status.code());
}
