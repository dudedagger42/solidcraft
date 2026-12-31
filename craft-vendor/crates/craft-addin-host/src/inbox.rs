//! What an add-in sent and the host has not taken yet, bounded in number and size.
//!
//! When it is full the reader thread stops reading until the host has taken some: the add-in's own
//! writes then wait, and the host's memory does not grow. Whether an add-in that keeps it full is
//! ended is the host's decision ([`Inbox::waiting`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender, TryRecvError};
use std::time::Duration;

use crate::connection::Incoming;

/// How many messages may wait.
pub const MAX_WAITING: usize = 4096;
/// How many bytes of messages may wait. One message may be larger than what is left.
pub const MAX_WAITING_BYTES: usize = 64 << 20;

/// How long the reader sleeps before it looks for room again.
const LOOK_AGAIN: Duration = Duration::from_millis(2);

#[derive(Default)]
struct Load {
    messages: AtomicUsize,
    bytes: AtomicUsize,
    /// The reader waits for room, so an answer of the add-in may be behind it unread.
    held: AtomicBool,
}

/// The host's end: [`Receiver`]'s calls, and what still waits.
pub struct Inbox {
    rx: Receiver<(Incoming, usize)>,
    load: Arc<Load>,
}

#[derive(Clone)]
pub(crate) struct Feed {
    tx: Sender<(Incoming, usize)>,
    load: Arc<Load>,
}

pub(crate) fn inbox() -> (Feed, Inbox) {
    let (tx, rx) = mpsc::channel();
    let load = Arc::<Load>::default();
    (Feed { tx, load: load.clone() }, Inbox { rx, load })
}

impl Feed {
    /// Passes on a message of `bytes` bytes at once: what the host itself reports is never held up.
    pub fn send(&self, incoming: Incoming, bytes: usize) -> Result<(), SendError<Incoming>> {
        self.load.messages.fetch_add(1, Ordering::SeqCst);
        self.load.bytes.fetch_add(bytes, Ordering::SeqCst);
        self.tx.send((incoming, bytes)).map_err(|SendError((incoming, _))| SendError(incoming))
    }

    /// Waits until there is room, or the connection is `closed`.
    pub fn wait_for_room(&self, closed: &AtomicBool) {
        let full = || self.load.messages.load(Ordering::SeqCst) >= MAX_WAITING || self.load.bytes.load(Ordering::SeqCst) >= MAX_WAITING_BYTES;
        while full() && !closed.load(Ordering::SeqCst) {
            self.load.held.store(true, Ordering::SeqCst);
            std::thread::sleep(LOOK_AGAIN);
        }
        self.load.held.store(false, Ordering::SeqCst);
    }

    pub fn is_held(&self) -> bool {
        self.load.held.load(Ordering::SeqCst)
    }
}

impl Inbox {
    fn took(&self, (incoming, bytes): (Incoming, usize)) -> Incoming {
        self.load.messages.fetch_sub(1, Ordering::SeqCst);
        self.load.bytes.fetch_sub(bytes, Ordering::SeqCst);
        incoming
    }

    pub fn try_recv(&self) -> Result<Incoming, TryRecvError> {
        self.rx.try_recv().map(|m| self.took(m))
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Incoming, RecvTimeoutError> {
        self.rx.recv_timeout(timeout).map(|m| self.took(m))
    }

    /// How many messages have arrived and were not taken.
    pub fn waiting(&self) -> usize {
        self.load.messages.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message() -> Incoming {
        Incoming::Refused { method: "x.y".into() }
    }

    #[test]
    fn a_full_inbox_holds_the_reader_until_the_host_takes_some() {
        for (count, bytes) in [(MAX_WAITING, 1), (1, MAX_WAITING_BYTES)] {
            let (feed, inbox) = inbox();
            let closed = Arc::new(AtomicBool::new(false));
            for _ in 0..count {
                feed.wait_for_room(&closed);
                feed.send(message(), bytes).unwrap();
            }
            assert_eq!(inbox.waiting(), count);
            let (reader, open) = (feed.clone(), closed.clone());
            let held = std::thread::spawn(move || {
                reader.wait_for_room(&open);
                reader.send(message(), 1).unwrap();
            });
            while !feed.is_held() {
                std::thread::yield_now();
            }
            assert_eq!(inbox.waiting(), count, "nothing more came in");
            inbox.try_recv().unwrap();
            held.join().unwrap();
            assert_eq!(inbox.waiting(), count);
            // One that is full when the connection closes does not keep the thread.
            closed.store(true, Ordering::SeqCst);
            feed.wait_for_room(&closed);
        }
    }
}
