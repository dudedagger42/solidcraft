#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[test]
fn lf28_probe_cli() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lf28-probe");
    let mut names: Vec<_> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    for p in names {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_solidcraft-cli"))
            .arg("eval")
            .arg(&p)
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let keep: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("error") || l.contains("volume_mm3") || l.contains("\"closed\""))
            .take(4)
            .collect();
        println!("LF28 {} rc={:?}: {}", p.file_name().unwrap().to_string_lossy(), out.status.code(), keep.join(" | "));
    }
}
