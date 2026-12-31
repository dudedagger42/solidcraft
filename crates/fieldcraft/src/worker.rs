//! The process that solves: this program started again with [`ARG`]. It reads one [`Task`] from its
//! input, writes how far it is and then the result to its output, and ends. A solver that aborts,
//! overflows its stack or runs out of memory ends this process and nothing else.
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use fieldcraft_library::model::progress::{Progress, scoped};
use serde::{Deserialize, Serialize};

use crate::Outcome;
use crate::task::{Task, read_json, write_json};

/// The first argument that makes the program a worker.
pub const ARG: &str = "--fieldcraft-worker";

/// Stands before the first message, so anything printed while the program starts is passed over.
pub(crate) const START: &[u8] = b"\0fieldcraft-worker-1\n";

/// How often the worker says how far it is.
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// FieldCraft's element kernels keep small matrices on the stack.
const STACK: usize = 8 << 20;

#[derive(Serialize, Deserialize)]
pub(crate) enum Message {
    Running { doing: String, share: Option<f32> },
    Ended(Result<Outcome, String>),
}

/// Be the worker, on this process's own input and output. Returns its exit code.
pub fn run() -> i32 {
    match serve(io::stdin(), &mut io::stdout().lock()) {
        Ok(()) => 0,
        Err(e) => {
            log::error!("fieldcraft worker: {e}");
            1
        }
    }
}

fn serve(mut input: impl Read + Send + 'static, output: &mut impl Write) -> io::Result<()> {
    output.write_all(START)?;
    output.flush()?;
    let task = Task::read(&mut input)?;
    // The input stays open as long as the program that asked is there. Without it nobody waits for
    // the answer, however that program ended.
    std::thread::spawn(move || {
        let _ = io::copy(&mut input, &mut io::sink());
        std::process::exit(2);
    });
    let names = task.names();
    let progress = Progress::new();
    let (send, result) = channel();
    let reporter = progress.clone();
    std::thread::Builder::new().name("fieldcraft-solve".into()).stack_size(STACK).spawn(move || {
        let _ = send.send(scoped(Some(reporter), || task.solve()));
    })?;
    let mut said = None;
    let ended = loop {
        match result.recv_timeout(REPORT_EVERY) {
            Ok(result) => break result,
            // A panic between FieldCraft's commands, which catch their own.
            Err(RecvTimeoutError::Disconnected) => break Err("The solver failed. The design is unchanged.".into()),
            Err(RecvTimeoutError::Timeout) => {
                let (doing, share) = how_far(&progress);
                let now = (names.back(&doing), share);
                if said.as_ref() != Some(&now) {
                    write_json(output, &Message::Running { doing: now.0.clone(), share: now.1 })?;
                    output.flush()?;
                    said = Some(now);
                }
            }
        }
    };
    write_json(output, &Message::Ended(ended))?;
    output.flush()
}

fn how_far(progress: &Arc<Progress>) -> (String, Option<f32>) {
    let now = progress.snapshot();
    let share = now.total.filter(|t| *t > 0.0).map(|t| (now.done / t).clamp(0.0, 1.0) as f32);
    (now.stage, share)
}

/// Pass over what comes before [`START`].
pub(crate) fn skip_to_start(from: &mut impl Read) -> io::Result<()> {
    let mut at = 0;
    let mut byte = [0];
    while at < START.len() {
        from.read_exact(&mut byte)?;
        // Its first byte is nowhere else in it, so a break can only start it anew.
        at = if START.get(at) == Some(&byte[0]) { at + 1 } else { usize::from(START.first() == Some(&byte[0])) };
    }
    Ok(())
}

/// The next message; an error once the worker is gone.
pub(crate) fn next(from: &mut impl Read) -> io::Result<Message> {
    read_json(from)
}
