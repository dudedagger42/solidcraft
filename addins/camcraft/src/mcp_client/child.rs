//! The CamCraft process: started directly (no shell), ended by its own handle only.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::trouble::Trouble;

/// The only arguments CamCraft is ever started with.
pub const ARGS: &[&str] = &["mcp"];

/// How long CamCraft may take to end by itself once its input is closed.
const GRACE: Duration = Duration::from_secs(2);
const TAIL_LINES: usize = 20;
const TAIL_WIDTH: usize = 400;

/// Two pipes and whoever owns the other end of them. Tests give an in-process one.
pub struct Link {
    pub to_child: Box<dyn Write + Send>,
    pub from_child: Box<dyn Read + Send>,
    pub owner: Box<dyn Owner>,
}

pub trait Owner: Send {
    /// Ends the other side; its input is already closed.
    fn end(&mut self);
    /// The last lines of its log, for "it ended" messages.
    fn last_words(&self) -> String {
        String::new()
    }
}

struct Process {
    child: Child,
    tail: Arc<Mutex<VecDeque<String>>>,
    ended: bool,
}

impl Owner for Process {
    fn end(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        let until = Instant::now() + GRACE;
        while Instant::now() < until {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Ok(Some(_)) => return,
                Err(_) => break,
            }
        }
        // Our own handle, so no other CamCraft can be hit. An error means it is already gone.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn last_words(&self) -> String {
        self.tail.lock().map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.end();
    }
}

pub fn spawn(program: &Path) -> Result<Link, Trouble> {
    let mut cmd = Command::new(program);
    cmd.args(ARGS).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Our own channel's variables are not CamCraft's business.
    cmd.env_remove("CRAFT_CHANNEL").env_remove("CRAFT_DATA_DIR");
    no_console(&mut cmd);
    let failed = |why: String| Trouble::ours(format!("CamCraft could not be started ({}): {why}", program.display()));
    let mut child = cmd.spawn().map_err(|e| failed(e.to_string()))?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let owner = Box::new(Process { child, tail: tail.clone(), ended: false });
    let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
        return Err(failed("its pipes were not opened".into()));
    };
    // The log is always drained: a full pipe would stop CamCraft.
    std::thread::Builder::new().name("camcraft-log".into()).spawn(move || keep_tail(stderr, &tail)).map_err(|e| failed(e.to_string()))?;
    Ok(Link { to_child: Box::new(stdin), from_child: Box::new(stdout), owner })
}

fn keep_tail(stderr: impl Read, tail: &Mutex<VecDeque<String>>) {
    let mut reader = BufReader::new(stderr);
    loop {
        let mut line = Vec::new();
        match Read::by_ref(&mut reader).take(64 << 10).read_until(b'\n', &mut line) {
            Ok(0) => return,
            Ok(_) => {
                let text: String = String::from_utf8_lossy(&line).trim_end().chars().take(TAIL_WIDTH).collect();
                if let Ok(mut t) = tail.lock() {
                    if t.len() >= TAIL_LINES {
                        t.pop_front();
                    }
                    t.push_back(text);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(windows)]
fn no_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn no_console(_cmd: &mut Command) {}

#[cfg(test)]
mod tests {
    #[test]
    fn camcraft_is_never_started_with_a_flag_that_loosens_its_checks() {
        assert_eq!(super::ARGS, ["mcp"]);
    }
}
