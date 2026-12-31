//! What an add-in asks about files (`files@0`): SolidCraft's own dialogs over its window, a STEP
//! file put into the open design, and whether it holds work that is not saved.
use std::sync::mpsc::{self, Receiver, TryRecvError};

use craft_addin_host::Reply;
use craft_addin_host::craft_channel::Remedy;
use craft_addin_host::craft_channel::files as wire;
use craft_addin_host::craft_channel::message::{Code, Failure, core};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::SolveApp;
use crate::file_load::{Kind, Request};

/// A STEP file on its way into the design for an add-in, which waits for the answer.
pub(super) struct Inserting {
    reply: Reply,
    done: Receiver<Value>,
}

fn no(code: &str, message: &str) -> Failure {
    let code = Code::new(code).unwrap_or_else(Code::refused);
    Failure::Refusal { code, message: message.to_owned(), remedy: Remedy::Retry, detail: None }
}

fn read<T: DeserializeOwned>(params: Value, check: impl Fn(&T) -> Result<(), String>) -> Result<T, Failure> {
    let bad = |e: String| core::Code::BadParams.failure(e);
    let read: T = serde_json::from_value(params).map_err(|e| bad(e.to_string()))?;
    check(&read).map_err(bad)?;
    Ok(read)
}

fn is_step(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
}

/// Answers a request of add-in `id`, now or when the user has answered the dialog.
pub(super) fn asked(app: &mut SolveApp, id: &str, method: &str, params: Value, reply: Reply) {
    // A dialog of a program whose workspace is not open would come from nowhere.
    if app.addins.active.as_ref().is_none_or(|a| a.addin != id) {
        return reply.send(Err(no(wire::NOT_SHOWN, tr!("addins.files_not_shown"))));
    }
    if app.file_picker_busy() {
        return reply.send(Err(no(wire::BUSY, tr!("addins.files_busy"))));
    }
    let picked = |reply: Reply| {
        move |_: &mut SolveApp, path: Option<String>| reply.send(Ok(serde_json::to_value(wire::Picked { path }).unwrap_or_else(|_| json!({}))))
    };
    match method {
        wire::OPEN => match read(params, wire::Open::check) {
            Ok(open) => {
                let extensions: Vec<&str> = open.extensions.iter().map(String::as_str).collect();
                app.pick_file(&open.label, &extensions, picked(reply));
            }
            Err(f) => reply.send(Err(f)),
        },
        wire::SAVE => match read(params, wire::Save::check) {
            Ok(save) => {
                let extensions: Vec<&str> = save.extensions.iter().map(String::as_str).collect();
                app.pick_save(&save.name, &extensions, picked(reply));
            }
            Err(f) => reply.send(Err(f)),
        },
        wire::INSERT => match read(params, wire::Insert::check) {
            Ok(insert) if is_step(&insert.path) => {
                let (tx, done) = mpsc::channel();
                let mut request = Request::new(&insert.path, Kind::Insert);
                request.reply = Some(tx);
                // One that is refused at once answers through the channel too, or closes it.
                let _ = crate::file_load::begin_request(app, request);
                app.addins.inserting.push(Inserting { reply, done });
            }
            Ok(_) => reply.send(Err(core::Code::BadParams.failure(tr!("addins.files_step_only")))),
            Err(f) => reply.send(Err(f)),
        },
        _ => reply.send(Err(core::Code::UnknownMethod.failure(method))),
    }
}

/// Answers the add-ins whose STEP file is in the design, or was refused.
pub(super) fn poll(app: &mut SolveApp) {
    let mut waiting = Vec::new();
    for Inserting { reply, done } in std::mem::take(&mut app.addins.inserting) {
        let answer = match done.try_recv() {
            Err(TryRecvError::Empty) => {
                waiting.push(Inserting { reply, done });
                continue;
            }
            Ok(answer) => answer,
            Err(TryRecvError::Disconnected) => Value::Null,
        };
        reply.send(match answer.get("ok").and_then(Value::as_bool) {
            Some(true) => Ok(json!({})),
            _ => Err(no(wire::NOT_INSERTED, answer.get("error").and_then(Value::as_str).unwrap_or(tr!("addins.files_not_inserted")))),
        });
    }
    app.addins.inserting = waiting;
}

/// What the add-in says is not saved. Words that cannot be read are still words about something, so
/// they count as unsaved.
pub(super) fn unsaved(id: &str, params: Value) -> Option<String> {
    read(params, wire::Unsaved::check).map_or_else(
        |f| {
            log::warn!("add-in {id}: {} was not read: {}", wire::UNSAVED, f.message());
            Some(tr!("addins.unsaved_unnamed").to_owned())
        },
        |u| u.what,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsaved_work_with_an_unreadable_name_is_still_unsaved() {
        crate::i18n::install();
        assert_eq!(unsaved("echo", json!({"what": "Part.nc"})).as_deref(), Some("Part.nc"));
        assert_eq!(unsaved("echo", json!({})), None);
        for unreadable in [json!({"what": "x".repeat(5000)}), json!({"what": ""}), json!({"what": 7}), json!([1])] {
            assert_eq!(unsaved("echo", unreadable).as_deref(), Some("Something it did not name"));
        }
    }
}
