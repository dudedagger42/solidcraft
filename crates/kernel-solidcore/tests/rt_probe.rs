//! Probe, not for a pull request: made-up STEP files read, written and read again.
extern crate solidcraft_kernel_solidcore as solidcraft_kernel;
use solidcraft_kernel::{ExportBody, StepHeader, measure, step_export_bodies, step_import};

fn stated(text: &str) -> &str {
    text.split("LENGTH_MEASURE(").nth(1).and_then(|t| t.split(')').next()).unwrap_or("?")
}

#[test]
fn rt_probe() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rt-probe");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        let first = match step_import(&text) {
            Ok(i) => i,
            Err(e) => {
                println!("RT {name}: not read: {e}");
                continue;
            }
        };
        let sizes = |i: &solidcraft_kernel::StepImport| i.bodies.iter().map(|b| measure(&b.body).map(|m| (m.faces, m.volume)).ok()).collect::<Vec<_>>();
        let bodies: Vec<ExportBody> = first.bodies.iter().map(|b| ExportBody { name: b.name.clone(), body: &b.body, color: b.color }).collect();
        let out = step_export_bodies(&bodies, &StepHeader { file_name: name.clone(), ..Default::default() }).unwrap();
        match step_import(&out) {
            Ok(again) => {
                let (a, b) = (sizes(&first), sizes(&again));
                let same = a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| matches!((x, y), (Some(x), Some(y)) if x.0 == y.0 && (x.1 - y.1).abs() < 1e-3 * x.1.abs().max(1.0)));
                println!("RT {name}: {} in {} out {} {a:?} -> {b:?}", if same { "same" } else { "CHANGED" }, stated(&text), stated(&out));
                if !same {
                    println!("RT-WHY {name}: {:?}", again.warnings);
                }
            }
            Err(e) => println!("RT {name}: CHANGED, does not read back: {e}"),
        }
    }
}
