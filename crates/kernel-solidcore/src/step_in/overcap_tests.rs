//! Scratch, measuring only: what the import does with a solid over the item cap.
use super::*;

fn run(name: &str, n: u32, across: u32, zig: bool) {
    let path = std::env::temp_dir().join(format!("overcap-{name}-{}.step", std::process::id()));
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/src/step_in/plate_gen.py");
    let mut cmd = std::process::Command::new("python3");
    cmd.arg(script).arg(n.to_string()).arg(&path).arg(across.to_string());
    if zig {
        cmd.arg("zig");
    }
    let made = cmd.output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).ok();
    let start = std::time::Instant::now();
    let got = step_import(&text);
    let t = start.elapsed();
    match got {
        Ok(i) => {
            for b in &i.bodies {
                eprintln!("OVERCAP {name}: {t:?}, {} bytes, {} faces, surface {}", text.len(), b.body.face_count(), b.body.is_surface());
            }
            eprintln!(
                "OVERCAP {name}: {t:?}, warnings {:?}",
                i.warnings.iter().map(|w| w.chars().take(300).collect::<String>()).take(4).collect::<Vec<_>>()
            );
        }
        Err(e) => eprintln!("OVERCAP {name}: {t:?}, {} bytes, refused: {}", text.len(), e.to_string().chars().take(500).collect::<String>()),
    }
}

#[test]
fn overcap_a() {
    run("plate 10000", 10000, 100, false);
}

#[test]
fn overcap_b() {
    run("plate 13500", 13500, 135, false);
}

#[test]
fn overcap_c() {
    run("plate 14000", 14000, 140, false);
}

#[test]
fn overcap_d() {
    run("plate 24999", 24999, 200, false);
}


#[test]
fn overcap_e() {
    run("plate 30000", 30_000, 200, false);
}
