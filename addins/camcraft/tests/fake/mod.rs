//! A stand-in for `camcraft-cli mcp`, on in-process pipes or as a program of its own
//! (`examples/camcraft-cli.rs`). Its answers have the form CamCraft's source gives them; it plans nothing.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use camcraft_addin::mcp_client::Connector;
use camcraft_addin::mcp_client::child::{Link, Owner};
use camcraft_addin::tools::NEEDED;
use camcraft_addin::trouble::Trouble;
use craft_addin::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnGenerate {
    #[default]
    Finish,
    /// Works until it is cancelled and then never answers. Like CamCraft, it refuses the next
    /// `generate` too, because the worker has not ended yet; the one after that it takes.
    Hang,
    /// The same, and it does not answer this many requests after it either.
    Deaf(u32),
    /// Ends in the middle of the work.
    Crash,
}

#[derive(Debug, Clone, Default)]
pub struct Manner {
    pub without_tool: Option<&'static str>,
    pub on_generate: OnGenerate,
    pub refuse_post: Option<&'static str>,
    /// The floor appears twice in the feature list.
    pub twin_floor: bool,
    /// Verify answers "not ok".
    pub not_ok: bool,
    /// What it calls itself, when that is not CamCraft.
    pub other_name: Option<&'static str>,
    /// The `warning` of a new operation.
    pub remark: Option<&'static str>,
}

/// What the stand-in was asked, over all its lives.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<(String, Value)>>>);

impl Log {
    fn add(&self, what: &str, args: Value) {
        self.0.lock().unwrap().push((what.to_owned(), args));
    }
    pub fn calls(&self, what: &str) -> Vec<Value> {
        self.0.lock().unwrap().iter().filter(|(w, _)| w == what).map(|(_, a)| a.clone()).collect()
    }
    pub fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().map(|(w, _)| w.clone()).collect()
    }
}

/// Gives a new stand-in each time CamCraft is started; the last manner stays.
pub struct Fakes {
    pub manners: VecDeque<Manner>,
    pub log: Log,
}

struct NoProcess;
impl Owner for NoProcess {
    fn end(&mut self) {}
}

impl Connector for Fakes {
    fn connect(&mut self, _setting: Option<&Path>) -> Result<(Link, String), Trouble> {
        let manner = if self.manners.len() > 1 { self.manners.pop_front() } else { self.manners.front().cloned() }.unwrap_or_default();
        let (child_in, to_child) = std::io::pipe().unwrap();
        let (from_child, child_out) = std::io::pipe().unwrap();
        let log = self.log.clone();
        log.add("(start)", Value::Null);
        let fake = Fake::new(manner, log);
        std::thread::spawn(move || fake.serve(child_in, child_out));
        Ok((Link { to_child: Box::new(to_child), from_child: Box::new(from_child), owner: Box::new(NoProcess) }, "the stand-in".into()))
    }
}

pub struct Fake {
    manner: Manner,
    log: Log,
    status: &'static str,
    params: Value,
    has_pocket: bool,
    /// 1 is G54.
    offset: u64,
    /// A cancelled `generate` has not ended yet.
    worker: bool,
    /// Requests it will not answer.
    deaf: u32,
}

pub const POCKET: &str = "SolidCraft pocket";
/// CamCraft's own name of its built-in "VMC 3-axis", and its label of the post it starts with.
pub const MACHINE: &str = "VMC 3-AXIS";
pub const POST: &str = "Fanuc (built-in)";
pub const BUSY: &str = "generate: another generate is running (SolidCraft pocket) - wait for its worker to finish";

pub const PATH_TEXT: &str = "; HSMW-CL v2 scale=0.001mm moves=5
START 0 0 15000
Rapid 5000 5000 15000
Plunge 5000 5000 5000 F250000
Feed 10000 5000 5000 F800000
Arc 5000 10000 5000 F800000 I5000 J5000 S1
Rapid 5000 10000 15000
";

impl Fake {
    pub fn new(manner: Manner, log: Log) -> Self {
        Self { manner, log, status: "never", params: json!({}), has_pocket: false, offset: 1, worker: false, deaf: 0 }
    }

    pub fn serve(mut self, input: impl Read, mut out: impl Write) {
        for line in BufReader::new(input).lines() {
            let Ok(line) = line else { return };
            let m: Value = serde_json::from_str(&line).unwrap();
            let method = m["method"].as_str().unwrap_or_default();
            if self.deaf > 0 && m.get("id").is_some() {
                self.deaf -= 1;
                continue;
            }
            let result = match method {
                "ping" => json!({}),
                "initialize" => {
                    json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": self.manner.other_name.unwrap_or("camcraft"), "version": "0.34.0"}})
                }
                "tools/list" => self.tools(),
                "tools/call" => {
                    let (name, args) = (m["params"]["name"].as_str().unwrap_or_default(), m["params"]["arguments"].clone());
                    self.log.add(name, args.clone());
                    if name == "generate" && !self.worker {
                        match self.manner.on_generate {
                            OnGenerate::Finish => {}
                            OnGenerate::Hang => {
                                self.worker = true;
                                self.manner.on_generate = OnGenerate::Finish;
                                continue;
                            }
                            OnGenerate::Deaf(requests) => {
                                self.deaf = requests;
                                self.manner.on_generate = OnGenerate::Finish;
                                continue;
                            }
                            OnGenerate::Crash => return,
                        }
                    }
                    match self.tool(name, &args) {
                        Ok(v) => json!({"content": [{"type": "text", "text": v.to_string()}], "structuredContent": v, "isError": false}),
                        // Only a refusal with findings has structured content.
                        Err((text, Value::Null)) => json!({"content": [{"type": "text", "text": text}], "isError": true}),
                        Err((text, findings)) => json!({
                            "content": [{"type": "text", "text": text}],
                            "structuredContent": {"reason": text, "findings": findings},
                            "isError": true,
                        }),
                    }
                }
                _ => {
                    self.log.add(method, m["params"].clone());
                    continue;
                }
            };
            let answer = json!({"jsonrpc": "2.0", "id": m["id"], "result": result});
            if writeln!(out, "{answer}").and_then(|()| out.flush()).is_err() {
                return;
            }
        }
    }

    fn tools(&self) -> Value {
        let tools: Vec<Value> = NEEDED
            .iter()
            .filter(|n| Some(n.tool) != self.manner.without_tool)
            .map(|n| {
                let props: serde_json::Map<String, Value> = n.args.iter().map(|a| ((*a).to_owned(), json!({}))).collect();
                json!({"name": n.tool, "description": "", "inputSchema": {"type": "object", "properties": props}})
            })
            .collect();
        json!({ "tools": tools })
    }

    fn offset_name(&self) -> String {
        format!("G{}", 53 + self.offset)
    }

    fn row(&self) -> Value {
        json!({"name": POCKET, "key": "op1", "kind": "2D Pocket", "status": self.status, "warnings": 0, "blocking": 0,
               "needs_review": [], "spindle_rpm": null, "params": {"pocket": self.params}})
    }

    fn tool(&mut self, name: &str, args: &Value) -> Result<Value, (String, Value)> {
        let stale = |s: &'static str| if s == "never" { "never" } else { "stale" };
        Ok(match name {
            "import_model" => {
                self.status = stale(self.status);
                json!({"model": args["name"], "facets": 28, "reduced_fidelity": null})
            }
            "load_machine" => json!({"machine": MACHINE, "path": null, "switch_findings": null, "post_offer": null, "posts_with": POST}),
            "fit_stock" => json!({"stock": {}}),
            "set_wcs" => json!({"origin": [0, 0, 11], "name": self.offset_name(), "word": self.offset_name()}),
            "set_work_offset" => {
                self.offset = args["index"].as_u64().unwrap();
                let name = self.offset_name();
                json!({"index": self.offset, "name": name, "word": name, "label": format!("WCS ({name})")})
            }
            "list_tool_catalog" => {
                let facts = json!({"kind": "end_mill", "diameter": 6.0, "corner_r": 0.0, "flutes": 4});
                let row = if args["compact"] == true {
                    let mut row = facts;
                    row["name"] = json!("EM-0600-4FL");
                    row
                } else {
                    json!({"name": "EM-0600-4FL", "definition": facts})
                };
                json!({"count": 1, "of": 40, "tools": [row]})
            }
            "add_tool" => json!({"tool": args["catalog"], "number": 1, "note": null, "warning": null, "clamp": null}),
            "list_features" => {
                let floor = json!({"id": "face:0x5", "normal": [0.0, 0.0, 1.0], "area": 200.0,
                                   "bounds": {"min": [0.0, 0.0, 5.0], "max": [20.0, 10.0, 5.0]}});
                let mut faces = vec![json!({"id": "face:0x1", "normal": [0.0, 0.0, -1.0], "area": 200.0,
                                            "bounds": {"min": [0.0, 0.0, 0.0], "max": [20.0, 10.0, 0.0]}})];
                faces.push(floor.clone());
                if self.manner.twin_floor {
                    let mut twin = floor;
                    twin["id"] = json!("face:0x6");
                    faces.push(twin);
                }
                json!({"model": args["model"], "frame": "world", "truncated": false, "faces_total": faces.len(), "faces": faces})
            }
            "add_operation" => {
                self.has_pocket = true;
                self.params = json!({"stepdown": 2.0, "stepover": 2.4, "feed": 800.0, "plunge_feed": 250.0});
                let mut answer = json!({"operation": args["name"], "kind": "2D Pocket", "status": "never"});
                if let Some(remark) = self.manner.remark {
                    answer["warning"] = json!(remark);
                }
                answer
            }
            "set_operation_geometry" => {
                self.status = stale(self.status);
                json!({"operation": args["operation"], "kind": "2D Pocket", "notes": []})
            }
            "edit_operation" => {
                let patch = args["params"].as_object().unwrap();
                if patch.get("feed").and_then(Value::as_f64).is_some_and(|f| f <= 0.0) {
                    return Err(("edit_operation: feed must be positive, got 0".into(), Value::Null));
                }
                for (k, v) in patch {
                    self.params[k] = v.clone();
                }
                self.status = stale(self.status);
                json!({"operation": args["name"], "status": self.status})
            }
            "generate" => {
                if std::mem::take(&mut self.worker) {
                    return Err((BUSY.into(), Value::Null));
                }
                self.status = "ok";
                json!({"generated": [self.row()]})
            }
            "verify" => json!({
                // A toolpath that is old or missing is never "ok".
                "ok": self.status == "ok" && !self.manner.not_ok, "operations": [self.row()], "held_by": [], "not_in_program": [],
                "gate": {"ok": !self.manner.not_ok, "problems": [], "problem_kinds": [], "not_judged": "no fixture is modelled"},
                "findings": [{"op": POCKET, "move": 3, "kind": "air_cut", "message": "move 3 cuts air", "blocks_post": false}],
            }),
            "export_sim_job" => {
                let dir = Path::new(args["directory"].as_str().unwrap());
                std::fs::create_dir_all(dir.join("plan")).unwrap();
                std::fs::write(dir.join("plan").join("01.cl"), PATH_TEXT).unwrap();
                let ops = json!([{"name": POCKET, "file": "plan/01.cl"}]);
                std::fs::write(dir.join("setup.json"), json!({"sim_bundle": {"plan": {"operations": ops}}}).to_string()).unwrap();
                json!({"directory": args["directory"], "operations": [POCKET]})
            }
            "list_posts" => json!({"selected": "Fanuc", "builtin": [{"name": "Fanuc"}, {"name": "Haas"}], "user": []}),
            "get_job" => json!({
                "active_setup": null,
                "machine": {"path": null, "definition": {"model": MACHINE, "vendor": "Camcraft"}},
                "setups": [{"name": null, "posts_with": POST,
                            "wcs": {"label": format!("WCS ({})", self.offset_name()), "name": self.offset_name(), "index": self.offset}}],
                "operations": if self.has_pocket { json!([self.row()]) } else { json!([]) },
            }),
            "post" => {
                if let Some(text) = self.manner.refuse_post {
                    return Err((text.into(), json!([{"op": POCKET, "message": "rapid move 7 travels through stock", "blocks_post": true}])));
                }
                std::fs::write(args["output"].as_str().unwrap(), "G0 X0\n").unwrap();
                json!({"path": args["output"], "ops": 1, "lines": 1, "findings": [], "files": [args["output"]]})
            }
            "save_project" => {
                std::fs::write(args["path"].as_str().unwrap(), "{}").unwrap();
                json!({"path": args["path"]})
            }
            "open_project" => {
                self.has_pocket = true;
                json!({"path": args["path"], "operations": 1})
            }
            "new_document" => {
                self.has_pocket = false;
                self.status = "never";
                json!({"new_document": true, "operations": []})
            }
            other => return Err((format!("unknown tool {other}"), Value::Null)),
        })
    }
}
