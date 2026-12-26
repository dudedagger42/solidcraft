//! Scratch: how long a plate with many square holes takes to import.
use crate::Session;

fn plate(n: u32, across: u32) {
    let dir = std::env::temp_dir().join(format!("plate-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("plate.step");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/src/cmd/plate_gen.py");
    let made = std::process::Command::new("python3").arg(script).arg(n.to_string()).arg(&path).arg(across.to_string()).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let start = std::time::Instant::now();
    let mut s = Session::default();
    s.execute("file.insert_step", &serde_json::json!({"path": path.to_string_lossy()})).unwrap();
    let inserted = start.elapsed();
    let world = s.world_state().unwrap();
    let measured = s.execute("inspect.measure", &serde_json::json!({})).unwrap();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status.lines().find(|l| l.starts_with("VmHWM")).unwrap_or("").to_string();
    let text: String = measured.to_string().chars().take(400).collect();
    eprintln!("PLATE {n}: insert {inserted:?}, measured {:?}, bodies {}, {peak}, {text}", start.elapsed(), world.bodies.len());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn plate_timing_a() {
    plate(10_000, 100);
    plate(14_000, 140);
}

#[test]
fn plate_timing_b() {
    plate(24_999, 200);
}
