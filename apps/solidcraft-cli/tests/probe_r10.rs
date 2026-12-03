//! PROBE ONLY (t2/probe-r10): screening of fillet/chamfer issues F12 (small chamfers) and F13
//! (speed) on main. Prints wall times and results; asserts nothing. Not for upstream.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe_r10").join(name)
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("probe-r10-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&d);
    d
}

struct Out {
    ms: f64,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Run the CLI with a wall-clock cap; the model cache is never taken.
fn cli(args: &[&str], cap_s: u64) -> Out {
    let out_dir = scratch("out");
    let so = out_dir.join(format!("so-{}", rand_tag()));
    let se = out_dir.join(format!("se-{}", rand_tag()));
    let t = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_solidcraft-cli"))
        .args(args)
        .env("SOLIDCRAFT_NO_MODEL_CACHE", "1")
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&so).unwrap())
        .stderr(std::fs::File::create(&se).unwrap())
        .spawn()
        .unwrap();
    let code = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st.code();
        }
        if t.elapsed() > Duration::from_secs(cap_s) {
            let _ = child.kill();
            let _ = child.wait();
            break Some(-999);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    Out { ms, code, stdout: std::fs::read_to_string(&so).unwrap_or_default(), stderr: std::fs::read_to_string(&se).unwrap_or_default() }
}

fn rand_tag() -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    format!("{}", N.fetch_add(1, Ordering::Relaxed))
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn write_script(tag: &str, v: &Value) -> PathBuf {
    let p = scratch("scripts").join(format!("{tag}.json"));
    std::fs::write(&p, v.to_string()).unwrap();
    p
}

/// `run SCRIPT [--in DESIGN] --timings` `reps` times; prints each command's ms and the wall.
fn timed_run(tag: &str, script: &Path, design: Option<&Path>, extra: &[&str], reps: usize, cap_s: u64) {
    for rep in 0..reps {
        let mut args = vec!["run", script.to_str().unwrap()];
        if let Some(d) = design {
            args.push("--in");
            args.push(d.to_str().unwrap());
        }
        args.extend_from_slice(&["--timings", "--allow-errors"]);
        args.extend_from_slice(extra);
        let o = cli(&args, cap_s);
        let mut per = String::new();
        if let Ok(v) = serde_json::from_str::<Value>(o.stdout.trim()) {
            if let Some(ts) = v.get("timings").and_then(Value::as_array) {
                let mut sorted: Vec<&Value> = ts.iter().collect();
                // the slowest few commands, plus total
                sorted.sort_by(|a, b| b["ms"].as_f64().unwrap_or(0.0).partial_cmp(&a["ms"].as_f64().unwrap_or(0.0)).unwrap());
                for t in sorted.iter().take(6) {
                    per.push_str(&format!(" [{}:{} {:.0}ms]", t["index"], t["command"].as_str().unwrap_or("?"), t["ms"].as_f64().unwrap_or(-1.0)));
                }
                per.push_str(&format!(" total_ms={}", v["total_ms"]));
            }
            if let Some(e) = v.get("error") {
                per.push_str(&format!(" ERROR={e}"));
            }
        } else {
            per.push_str(&format!(" stdout_tail={}", tail(&o.stdout, 3)));
        }
        println!("R10 {tag} rep{rep} wall={:.0}ms code={:?}{per}", o.ms, o.code);
        if o.code != Some(0) || !o.stderr.trim().is_empty() {
            println!("R10 {tag} rep{rep} stderr: {}", tail(&o.stderr, 6).replace('\n', " | "));
        }
    }
}

/// `bench-open DESIGN`: per-feature ms and errors from a full evaluation (no saved model).
fn bench_open(tag: &str, design: &Path, reps: usize, cap_s: u64) {
    for rep in 0..reps {
        let o = cli(&["bench-open", design.to_str().unwrap()], cap_s);
        let mut feats = String::new();
        let mut eval_ms = -1.0;
        for line in o.stdout.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            match v["step"].as_str() {
                Some("evaluate") => eval_ms = v["ms"].as_f64().unwrap_or(-1.0),
                Some("feature") => {
                    let ms = v["ms"].as_f64().unwrap_or(0.0);
                    let err = !v["error"].is_null();
                    if ms >= 100.0 || err {
                        feats.push_str(&format!(" [{} {:.0}ms{}]", v["name"].as_str().unwrap_or("?"), ms, if err { format!(" ERR={}", v["error"]) } else { String::new() }));
                    }
                }
                _ => {}
            }
        }
        println!("R10 {tag} bench-open rep{rep} wall={:.0}ms code={:?} evaluate={eval_ms:.0}ms{feats}", o.ms, o.code);
        if o.code != Some(0) {
            println!("R10 {tag} stderr: {}", tail(&o.stderr, 6).replace('\n', " | "));
        }
    }
}

// ---------------- F12: small chamfers ----------------

#[test]
fn f12_13203_chamfer_through_fillet_arcs() {
    let d = fixture("i13203.sc");
    bench_open("13203", &d, 3, 600);
    let chain = write_script("13203-chain", &json!({"commands": [
        {"command": "solid.chamfer", "params": {"edges": [[0, 16.35, 5.76]], "distance": 0.3}}]}));
    timed_run("13203-chain-d0.3", &chain, Some(&d), &[], 3, 600);
    let single = write_script("13203-single", &json!({"commands": [
        {"command": "solid.chamfer", "params": {"edges": [[0, 16.35, 5.76]], "distance": 0.3, "tangent_chain": false}}]}));
    timed_run("13203-single-d0.3", &single, Some(&d), &[], 3, 600);
}

#[test]
fn f12_15082_sailing_block_chamfer() {
    let d = fixture("i15082.sc");
    bench_open("15082", &d, 1, 900);
    let step = write_script("15082", &json!({"commands": [
        {"command": "solid.chamfer", "params": {"body": "Body1", "distance": "1 mm", "edges": [
            [-59.54369805804202, 4.559286156788266, 3.4999999999999982],
            [-59.54369805804202, -4.559286156788257, 3.4999999999999987]]}}]}));
    timed_run("15082-chamfer-1mm", &step, Some(&d), &["--results"], 1, 900);
    let single = write_script("15082-single", &json!({"commands": [
        {"command": "solid.chamfer", "params": {"body": "Body1", "distance": "1 mm", "tangent_chain": false, "edges": [
            [-59.54369805804202, 4.559286156788266, 3.4999999999999982],
            [-59.54369805804202, -4.559286156788257, 3.4999999999999987]]}}]}));
    timed_run("15082-chamfer-1mm-nochain", &single, Some(&d), &[], 1, 900);
}

// ---------------- F13: speed ----------------

#[test]
fn f13_2811_grille_and_hole_rims() {
    timed_run("2811-ribs16", &fixture("i2811_ribs16.json"), None, &[], 3, 900);
    timed_run("2811-ribs32", &fixture("i2811_ribs32.json"), None, &[], 3, 900);
    for n in [30, 60, 120, 180] {
        timed_run(&format!("2811-holes{n}"), &fixture(&format!("holes{n}.json")), None, &[], if n >= 120 { 1 } else { 3 }, 900);
    }
}

#[test]
fn f13_8990_desk_stand_opens() {
    bench_open("8990", &fixture("i8990.sc"), 1, 900);
}

#[test]
fn f13_9267_gimbal_guard() {
    bench_open("9267", &fixture("i9267.sc"), 2, 900);
}

#[test]
fn f13_11995_ballfeeder_fillet() {
    let d = fixture("i11995.sc");
    bench_open("11995", &d, 1, 900);
    let step = write_script("11995", &json!({"commands": [
        {"command": "solid.fillet", "params": {"radius": "2 mm", "edges": [
            [33.91776997405073, 5.0173640028064, 7.5],
            [35.27500000000002, -0.9749991120545733, 7.500000000000001],
            [33.481362456315956, 11.1478525437667, 7.500000000000001],
            [35.84603969560755, 5.302607728913467, 7.5]]}}]}));
    timed_run("11995-fillet-2mm", &step, Some(&d), &["--results"], 2, 900);
}

#[test]
fn f13_13198_lighting_bracket() {
    bench_open("13198", &fixture("i13198.sc"), 2, 900);
}

#[test]
fn f13_13480_modeled_threads() {
    let script = write_script("13480", &json!({"commands": [
        { "command": "solid.box", "params": { "length": "60", "width": "40", "height": "5" } },
        { "command": "solid.hole", "params": { "position": [15, 10, 5], "diameter": "5" } },
        { "command": "solid.hole", "params": { "position": [45, 10, 5], "diameter": "5" } },
        { "command": "solid.hole", "params": { "position": [15, 30, 5], "diameter": "5" } },
        { "command": "solid.hole", "params": { "position": [45, 30, 5], "diameter": "5" } },
        { "command": "solid.thread", "params": { "face": [12.5, 10, 2.5], "designation": "M6", "modeled": true } },
        { "command": "solid.thread", "params": { "face": [42.5, 10, 2.5], "designation": "M6", "modeled": true } },
        { "command": "solid.thread", "params": { "face": [12.5, 30, 2.5], "designation": "M6", "modeled": true } },
        { "command": "solid.thread", "params": { "face": [42.5, 30, 2.5], "designation": "M6", "modeled": true } }
    ]}));
    timed_run("13480-threads", &script, None, &[], 2, 900);
    bench_open("13480", &fixture("i13480.sc"), 1, 900);
}

#[test]
fn f13_13782_rounded_box_rim() {
    let script = write_script("13782", &json!({"commands": [
        {"command": "solid.box", "params": {"corner": [0,0,0], "length": 60, "width": 40, "height": 30, "body_name": "Box"}},
        {"command": "solid.fillet", "params": {"edges": [[0,0,15],[60,0,15],[0,40,15],[60,40,15]], "radius": 5, "name": "Corners"}},
        {"command": "solid.fillet", "params": {"edges": [[30,0,30]], "radius": 3, "name": "Rim"}}
    ]}));
    timed_run("13782", &script, None, &[], 5, 600);
    timed_run("13782-valoff", &script, None, &["--validation", "off"], 3, 600);
}

#[test]
fn f13_18324_flanged_pipe() {
    bench_open("18324", &fixture("i18324.sc"), 2, 1200);
}

#[test]
fn f13_21435_rim_sections() {
    let fil = write_script("21435-fillet", &json!({"commands": [
        {"command": "solid.cylinder", "params": {"base": [0, 0, 0], "radius": 5, "height": 10, "operation": "new", "body_name": "Body1", "name": "C"}},
        {"command": "solid.fillet", "params": {"edges": [[5, 0, 10]], "radius": 1, "name": "R"}}]}));
    timed_run("21435-rim-fillet", &fil, None, &["--validation", "off"], 5, 600);
    let ch = write_script("21435-chamfer", &json!({"commands": [
        {"command": "solid.cylinder", "params": {"base": [0, 0, 0], "radius": 5, "height": 10, "operation": "new", "body_name": "Body1", "name": "C"}},
        {"command": "solid.chamfer", "params": {"edges": [[5, 0, 10]], "distance": 1, "name": "R"}}]}));
    timed_run("21435-rim-chamfer", &ch, None, &["--validation", "off"], 5, 600);
    timed_run("21435-holes100-valoff", &fixture("holes100.json"), None, &["--validation", "off"], 2, 900);
}
