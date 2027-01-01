//! A small MCP client for one CamCraft process: one call at a time, with a stop, a time limit and a
//! plain answer when the process ends.

pub mod child;
pub mod find;
pub mod wire;

use std::io::Write;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use craft_addin::{Value, json};

use crate::tools;
use crate::trouble::Trouble;
use child::{Link, Owner};
use find::Allowed;
use wire::{FromChild, Message};

const PROTOCOL: &str = "2025-06-18";
/// What CamCraft calls itself in its answer to `initialize`.
const SERVER: &str = "camcraft";
/// How often a waiting call looks at Stop.
const POLL: Duration = Duration::from_millis(50);
const TICK: Duration = Duration::from_secs(1);
const START_LIMIT: Duration = Duration::from_secs(60);
/// How long a CamCraft that was just told to stop has to show that it still answers.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);
/// Said while a CamCraft that did not answer in that time is left alone with the job in it.
pub const SILENT: &str = "CamCraft does not answer since then. It was left running with the job in it: try again in a while, or choose Restart CamCraft, which loses what is not saved.";
/// Lines of CamCraft that may wait for us to read them.
const WAITING_LINES: usize = 16;

/// How a call waits.
pub struct Wait<'a> {
    pub limit: Option<Duration>,
    pub cancelled: &'a dyn Fn() -> bool,
    /// Called about once a second with the time so far.
    pub tick: &'a dyn Fn(Duration),
}

impl Wait<'static> {
    pub fn plain(limit: Duration) -> Self {
        Self { limit: Some(limit), cancelled: &|| false, tick: &|_| {} }
    }
}

pub struct Client {
    /// `None` once the connection is over. Dropping it closes CamCraft's input.
    out: Option<Sender<Vec<u8>>>,
    incoming: Receiver<FromChild>,
    owner: Box<dyn Owner>,
    next_id: u64,
    pub version: String,
    /// It did not answer after a stop, so it is asked for a sign of life before the next call.
    silent: bool,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}

impl Client {
    /// Opens the session and checks that this CamCraft has every tool and argument we use.
    pub fn start(link: Link, place: &str) -> Result<Self, Trouble> {
        let Link { mut to_child, from_child, owner } = link;
        let (out, to_write) = mpsc::channel::<Vec<u8>>();
        let (send, incoming) = mpsc::sync_channel(WAITING_LINES);
        let thread = |e: std::io::Error| Trouble::ours(format!("No thread for CamCraft's pipes: {e}"));
        // Writing has its own thread, so a CamCraft that does not read cannot block Stop.
        std::thread::Builder::new()
            .name("camcraft-in".into())
            .spawn(move || {
                for line in to_write {
                    if to_child.write_all(&line).and_then(|()| to_child.flush()).is_err() {
                        return; // The reader sees the end and reports it.
                    }
                }
            })
            .map_err(thread)?;
        std::thread::Builder::new().name("camcraft-out".into()).spawn(move || wire::read_lines(from_child, &send)).map_err(thread)?;

        let mut c = Self { out: Some(out), incoming, owner, next_id: 0, version: String::new(), silent: false };
        let wait = Wait::plain(START_LIMIT);
        let hello = json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": { "name": "camcraft-addin", "version": env!("CARGO_PKG_VERSION") },
        });
        let info = c.request("initialize", hello, &wait, false)?;
        let name = info.get("serverInfo").and_then(|s| s.get("name")).and_then(Value::as_str).unwrap_or("nothing");
        if name != SERVER {
            let name: String = name.chars().take(60).collect();
            return Err(Trouble::ours(format!("The program at {place} is not CamCraft: it calls itself \"{name}\". It was ended.")));
        }
        c.version = info.get("serverInfo").and_then(|s| s.get("version")).and_then(Value::as_str).unwrap_or("unknown").chars().take(60).collect();
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        let list = c.request("tools/list", json!({}), &wait, false)?;
        let missing = tools::missing(&list);
        if !missing.is_empty() {
            return Err(Trouble::ours(format!(
                "This add-in needs CamCraft 0.34 or newer. The CamCraft at {place} is version {} and does not have {}.",
                c.version,
                missing.join(", ")
            )));
        }
        Ok(c)
    }

    pub fn is_open(&self) -> bool {
        self.out.is_some()
    }

    /// Calls one tool and returns its structured answer.
    ///
    /// Stop reaches CamCraft only during `generate`, the one call it can cancel. It sends no answer
    /// to a cancelled call, so this returns at once; other calls are waited for. Over the time limit
    /// `generate` is cancelled in the same way ([`Trouble::Stopped`]), and any other call ends CamCraft.
    pub fn call(&mut self, tool: &str, args: Value, wait: &Wait<'_>, answer_limit: Duration) -> Result<Value, Trouble> {
        tools::allowed(tool, &args).map_err(Trouble::Ours)?;
        if self.silent {
            match self.request("ping", json!({}), &Wait::plain(answer_limit), true) {
                Err(Trouble::Stopped) => return Err(Trouble::ours(SILENT)),
                Err(gone @ Trouble::Lost(_)) => return Err(gone),
                // Any answer is one.
                _ => self.silent = false,
            }
        }
        let answer = self.request("tools/call", json!({ "name": tool, "arguments": args }), wait, tool == "generate")?;
        read_answer(tool, answer)
    }

    /// The same for a look at CamCraft right after a stop, when it may be stuck: without an answer in
    /// time this is `None`, and CamCraft and the job in it stay.
    pub fn look(&mut self, tool: &str, args: Value, answer_limit: Duration) -> Result<Option<Value>, Trouble> {
        tools::allowed(tool, &args).map_err(Trouble::Ours)?;
        match self.request("tools/call", json!({ "name": tool, "arguments": args }), &Wait::plain(answer_limit), true) {
            Err(Trouble::Stopped) => {
                self.silent = true;
                Ok(None)
            }
            answer => read_answer(tool, answer?).map(Some),
        }
    }

    fn request(&mut self, method: &str, params: Value, wait: &Wait<'_>, can_cancel: bool) -> Result<Value, Trouble> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let (start, mut ticked) = (Instant::now(), Duration::ZERO);
        loop {
            match self.incoming.recv_timeout(POLL) {
                Ok(FromChild::Line(line)) => match wire::parse(&line) {
                    Message::Answer { id: got, result } if got == id => {
                        return result.map_err(|text| Trouble::CamCraft { text, findings: vec![] });
                    }
                    // A late answer of a stopped call, or a notification.
                    Message::Answer { .. } | Message::Other => {}
                    Message::Garbage => return Err(self.lost("CamCraft sent something that is not an MCP message, so it was ended.")),
                },
                Ok(FromChild::Ended(Some(why))) => return Err(self.lost(&format!("CamCraft's connection broke ({why})."))),
                Ok(FromChild::Ended(None)) | Err(RecvTimeoutError::Disconnected) => return Err(self.lost("CamCraft ended by itself.")),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let spent = start.elapsed();
            let over = wait.limit.is_some_and(|l| spent > l);
            if can_cancel && (over || (wait.cancelled)()) {
                let reason = if over { "it took too long" } else { "stopped by the user" };
                self.send(&json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id, "reason": reason}}));
                return Err(Trouble::Stopped);
            }
            if over {
                return Err(self.lost(&format!("CamCraft did not answer within {} s, so it was ended.", spent.as_secs())));
            }
            if spent >= ticked + TICK {
                ticked = spent;
                (wait.tick)(spent);
            }
        }
    }

    fn send(&self, message: &Value) {
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        if let Some(out) = &self.out {
            // A closed writer means the process is gone; the reader says so.
            let _ = out.send(line);
        }
    }

    fn close(&mut self) {
        if self.out.take().is_some() {
            self.owner.end();
        }
    }

    fn lost(&mut self, why: &str) -> Trouble {
        self.close();
        let log = self.owner.last_words();
        let last = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
        if last.is_empty() { Trouble::Lost(why.to_owned()) } else { Trouble::Lost(format!("{why} Its last log line: {last}")) }
    }
}

/// A tool answer: the structured content, or the refusal with its text untouched.
fn read_answer(tool: &str, mut answer: Value) -> Result<Value, Trouble> {
    let text = answer.get("content").and_then(Value::as_array).and_then(|c| c.first()).and_then(|c| c.get("text")).and_then(Value::as_str);
    let text = text.map(str::to_owned);
    let structured = answer.get_mut("structuredContent").map(Value::take).filter(|v| !v.is_null());
    if answer.get("isError").and_then(Value::as_bool) == Some(true) {
        let Some(text) = text else {
            return Err(Trouble::ours(format!("CamCraft refused {tool} and gave no text.")));
        };
        let findings = structured.as_ref().and_then(|s| s.get("findings")).and_then(Value::as_array).cloned().unwrap_or_default();
        return Err(Trouble::CamCraft { text, findings });
    }
    structured
        .or_else(|| text.and_then(|t| serde_json::from_str(&t).ok()))
        .ok_or_else(|| Trouble::ours(format!("CamCraft's answer to {tool} was not in the form this add-in knows.")))
}

/// Where a new CamCraft comes from. The real one finds and starts the installed program.
pub trait Connector: Send {
    /// The pipes, and the place to show the user.
    fn connect(&mut self, setting: Option<&std::path::Path>) -> Result<(Link, String), Trouble>;
    /// Why there is nothing to start, without starting anything; `None` when there is a program.
    fn absent(&self, _setting: Option<&std::path::Path>) -> Option<Trouble> {
        None
    }
}

pub struct Installed;

impl Connector for Installed {
    fn connect(&mut self, setting: Option<&std::path::Path>) -> Result<(Link, String), Trouble> {
        let program = find::find(setting, &find::Places::here())?;
        Ok((child::spawn(&program)?, program.display().to_string()))
    }

    fn absent(&self, setting: Option<&std::path::Path>) -> Option<Trouble> {
        find::find(setting, &find::Places::here()).err()
    }
}

/// The current CamCraft, if any: started when first needed, replaced after it ended.
pub struct Session {
    connector: Box<dyn Connector>,
    client: Option<Client>,
    /// The program to start; `None` is the installed one.
    pub setting: Option<Allowed>,
    /// What is at the allowed path now, when a start found another program there than the person
    /// agreed to.
    pub exchanged: Option<Allowed>,
    /// Place and version of the last one started.
    pub program: Option<(String, String)>,
    /// How long a CamCraft that was told to stop has to answer.
    pub answer_limit: Duration,
}

impl Session {
    pub fn new(connector: Box<dyn Connector>) -> Self {
        Self { connector, client: None, setting: None, exchanged: None, program: None, answer_limit: ANSWER_LIMIT }
    }

    /// Why no step can work: no CamCraft runs, and there is none to start.
    pub fn absent(&self) -> Option<Trouble> {
        if self.is_running() { None } else { self.connector.absent(self.setting.as_ref().map(|p| p.path.as_path())) }
    }

    pub fn is_running(&self) -> bool {
        self.client.as_ref().is_some_and(Client::is_open)
    }

    pub fn start(&mut self) -> Result<(), Trouble> {
        self.end();
        // Kept open until the program runs, so what starts is what was looked at.
        let mut held = None;
        if let Some(allowed) = &self.setting {
            let (now, file) = Allowed::now(&allowed.path, &find::Places::here())?;
            if now != *allowed {
                let why = format!("The program at {} is not the one you allowed: it was changed since. It was not started.", now.path.display());
                self.exchanged = Some(now);
                return Err(Trouble::ours(why));
            }
            held = Some(file);
        }
        let (link, place) = self.connector.connect(self.setting.as_ref().map(|allowed| allowed.path.as_path()))?;
        drop(held);
        let client = Client::start(link, &place)?;
        self.program = Some((place, client.version.clone()));
        self.client = Some(client);
        Ok(())
    }

    /// Ends our own child; nothing else.
    pub fn end(&mut self) {
        self.client = None;
    }

    pub fn call(&mut self, tool: &str, args: Value, wait: &Wait<'_>) -> Result<Value, Trouble> {
        match &mut self.client {
            Some(c) => c.call(tool, args, wait, self.answer_limit),
            None => Err(Trouble::ours("CamCraft is not running.")),
        }
    }

    /// [`Client::look`].
    pub fn look(&mut self, tool: &str, args: Value) -> Result<Option<Value>, Trouble> {
        match &mut self.client {
            Some(c) => c.look(tool, args, self.answer_limit),
            None => Err(Trouble::ours("CamCraft is not running.")),
        }
    }

    /// It runs, and has not answered since it was told to stop.
    pub fn is_silent(&self) -> bool {
        self.client.as_ref().is_some_and(|c| c.silent)
    }
}
