//! A solve in a process of its own ([`crate::worker`]). The window only looks at it.
use std::io::{self, BufReader, BufWriter};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use crate::worker::{self, Message};
use crate::{Outcome, Task};

/// A task being solved. Dropping it stops it.
pub struct Job {
    child: Child,
    news: Receiver<Stage>,
    last: Stage,
}

/// How far a [`Job`] is.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// What it does now, and the share done when that is known.
    Running {
        doing: String,
        share: Option<f32>,
    },
    Stopped,
    Failed(String),
    Done(Box<Outcome>),
}

/// This program as a worker.
pub fn this_program() -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(worker::ARG);
    Ok(command)
}

impl Job {
    /// Start solving in the worker `command` starts ([`this_program`]). `task` makes the task and
    /// `wake` is called at each piece of news, both on another thread: a large body takes a while to
    /// pack.
    pub fn start(
        task: impl FnOnce() -> Result<Task, String> + Send + 'static,
        mut command: Command,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            /// CREATE_NO_WINDOW: no console flashes up.
            const NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(NO_WINDOW);
        }
        let failed = |e: io::Error| format!("The solver could not start: {e}");
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(failed)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("The solver could not start: it has no input or output.".into());
        };
        let (send, news) = channel();
        let spawned = std::thread::Builder::new().name("fieldcraft-job".into()).spawn(move || {
            // Kept until the end: a worker whose input closes takes it that nobody waits any more.
            let mut input = BufWriter::new(input);
            let mut output = BufReader::new(output);
            let talk = || -> io::Result<Stage> {
                match task() {
                    Ok(task) => {
                        worker::skip_to_start(&mut output)?;
                        task.write(&mut input)?;
                    }
                    Err(why) => return Ok(Stage::Failed(why)),
                }
                loop {
                    match worker::next(&mut output)? {
                        Message::Running { doing, share } => {
                            let _ = send.send(Stage::Running { doing, share });
                            wake();
                        }
                        Message::Ended(Ok(outcome)) => return Ok(Stage::Done(Box::new(outcome))),
                        Message::Ended(Err(why)) => return Ok(Stage::Failed(why)),
                    }
                }
            };
            let end = talk().unwrap_or_else(|e| {
                log::warn!("fieldcraft worker: {e}");
                Stage::Failed("The solver ended unexpectedly, perhaps for lack of memory. The design is unchanged.".into())
            });
            let _ = send.send(end);
            wake();
        });
        if let Err(e) = spawned {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed(e));
        }
        Ok(Self { child, news, last: Stage::Running { doing: String::new(), share: None } })
    }

    /// End it at once.
    pub fn stop(&mut self) {
        if matches!(self.last, Stage::Running { .. }) {
            self.last = Stage::Stopped;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// How far it is.
    pub fn poll(&mut self) -> &Stage {
        while matches!(self.last, Stage::Running { .. }) {
            match self.news.try_recv() {
                Ok(stage) => self.last = stage,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.last = Stage::Failed("The solver ended without an answer.".into()),
            }
        }
        &self.last
    }

    /// The worker's process id.
    pub fn process(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}
