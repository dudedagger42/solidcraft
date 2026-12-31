//! One JSON message a line, both ways (MCP over stdio).

use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::SyncSender;

use craft_addin::Value;

/// Longer lines end the connection: nothing this add-in asks for comes near it.
pub const MAX_LINE: u64 = 64 << 20;

pub enum FromChild {
    Line(Vec<u8>),
    /// The stream ended; the reason when it ended badly.
    Ended(Option<String>),
}

/// Reads lines until the stream ends or nobody listens any more. The queue is bounded, so a CamCraft
/// that writes without being asked has to wait and cannot fill our memory.
pub fn read_lines(input: impl Read, send: &SyncSender<FromChild>) {
    let mut reader = BufReader::new(input);
    let why = loop {
        let mut line = Vec::new();
        match Read::by_ref(&mut reader).take(MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) => break None,
            Ok(n) if n as u64 == MAX_LINE && line.last() != Some(&b'\n') => break Some(format!("a line of more than {MAX_LINE} bytes")),
            Ok(_) => {
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                if send.send(FromChild::Line(line)).is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => break Some(e.to_string()),
        }
    };
    // Nobody listening means the client is already gone.
    let _ = send.send(FromChild::Ended(why));
}

pub enum Message {
    Answer {
        id: u64,
        /// The result, or the text of a JSON-RPC error.
        result: Result<Value, String>,
    },
    /// A notification or a request to us; this add-in offers nothing and answers nothing.
    Other,
    /// Not JSON-RPC at all.
    Garbage,
}

pub fn parse(line: &[u8]) -> Message {
    let Ok(mut v) = serde_json::from_slice::<Value>(line) else { return Message::Garbage };
    let Some(o) = v.as_object_mut() else { return Message::Garbage };
    if o.contains_key("method") {
        return Message::Other;
    }
    let Some(id) = o.get("id").and_then(Value::as_u64) else { return Message::Other };
    if let Some(e) = o.get("error") {
        let text = e.get("message").and_then(Value::as_str).map_or_else(|| e.to_string(), str::to_owned);
        return Message::Answer { id, result: Err(text) };
    }
    match o.remove("result") {
        Some(r) => Message::Answer { id, result: Ok(r) },
        None => Message::Garbage,
    }
}
