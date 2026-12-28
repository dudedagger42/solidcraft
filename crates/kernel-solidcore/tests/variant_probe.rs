//! Probe, not for a pull request.
extern crate solidcraft_kernel_solidcore as k;
use k::{ExportBody, IssueKind, StepHeader, measure, step_export_bodies, step_import};
#[test]
fn variant_probe() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rt-probe");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let show = |tag: &str, i: &k::StepImport| {
        let repair = i.report.checks.wait().map(|c| c.iter().filter(|i| i.kind == IssueKind::NeedsRepair).count());
        let b: Vec<_> = i.bodies.iter().map(|b| (b.closed, b.body.face_count(), measure(&b.body).map(|m| format!("{:.4}", m.volume)).ok())).collect();
        println!("{tag} repair {repair:?} {b:?}");
        for b in &i.bodies {
            println!("{tag} CHECK {}", k::probe_check(&b.body));
        }
        for w in i.warnings.iter().filter(|w| w.contains("solid cannot be made")) {
            println!("{tag} NOTE ...{}", w.chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect::<String>());
        }
    };
    for p in files {
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        k::PROBE_VARIANT.store(1, std::sync::atomic::Ordering::Relaxed);
        let first = step_import(&std::fs::read_to_string(&p).unwrap()).unwrap();
        show(&format!("VF {name}"), &first);
        let bodies: Vec<ExportBody> = first.bodies.iter().map(|b| ExportBody { name: b.name.clone(), body: &b.body, color: b.color }).collect();
        let out = step_export_bodies(&bodies, &StepHeader { file_name: name.clone(), ..Default::default() }).unwrap();
        for v in [0u8, 1, 2] {
            k::PROBE_VARIANT.store(v, std::sync::atomic::Ordering::Relaxed);
            show(&format!("V{v} {name}"), &step_import(&out).unwrap());
        }
    }
}
