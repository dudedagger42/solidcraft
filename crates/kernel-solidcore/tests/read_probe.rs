//! Probe, not for a pull request: every STEP file of the repository read, with its time.
extern crate solidcraft_kernel_solidcore as solidcraft_kernel;
use solidcraft_kernel::{measure, step_import};

#[test]
fn read_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut walk = vec![root.join("tests"), root.join("solidcore/crates/solidcore-step/tests/fixtures"), root.join("crates/kernel-solidcore/tests/rt-probe")];
    let mut files = Vec::new();
    while let Some(dir) = walk.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("step") || x.eq_ignore_ascii_case("stp")) {
                files.push(p);
            }
        }
    }
    files.sort();
    files.dedup();
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).to_string();
        let t = std::time::Instant::now();
        let read = step_import(&text);
        let ms = t.elapsed().as_millis();
        match read {
            Err(e) => println!("RP {name} | {ms} ms | refused: {}", e.to_string().chars().take(160).collect::<String>()),
            Ok(i) => {
                let b: Vec<_> = i.bodies.iter().map(|b| (b.closed, b.body.face_count(), measure(&b.body).map(|m| format!("{:.6}", m.volume)).ok())).collect();
                let open = b.iter().filter(|b| !b.0).count();
                let shown: String = format!("{b:?}").chars().take(300).collect();
                println!("RP {name} | {ms} ms | {} bodies, {open} open {shown}", b.len());
                for w in i.warnings.iter().filter(|w| w.contains("the solid cannot be made")) {
                    println!("RN {name} | {}", w.chars().take(400).collect::<String>());
                }
            }
        }
    }
}
