//! Which commands only compute the design, so a front end can evaluate them ahead on a copy
//! ([`crate::Session::ahead`]) and drop the copy when it is cancelled.

use serde_json::Value;

use crate::find_command;

/// Areas whose commands only compute the design (no files written, nothing started outside the
/// app), so evaluating them ahead on a copy has no effect but a warm cache.
const AHEAD_AREAS: &[&str] = &[
    "appearance",
    "assembly",
    "body",
    "component",
    "config",
    "construct",
    "contact",
    "explode",
    "expr",
    "face",
    "frame",
    "joint",
    "material",
    "mesh",
    "model",
    "occurrence",
    "parameters",
    "parts",
    "plastic",
    "sheet",
    "sketch",
    "solid",
    "surface",
    "timeline",
];

/// Parameters that name a file or folder: a command given one runs here, as before.
const NAMES_A_FILE: &[&str] = &["path", "paths", "file", "files", "dir", "folder", "url", "out"];

/// Whether the command `id` (as registered) only reads the file its `params` name: a saved design
/// Insert Design or Relink Source links, which saves no file and runs no importer plugin. Its
/// `path` does not keep it here: an agent's batch that inserted a part and checked its clearances
/// ran whole on the window thread, which measured every pair there and froze for up to a minute
/// and a half. A file an importer plugin reads (another extension, or a `format`) still runs
/// here. The copy has no file of its own (`Session::scratch`): a design linked into itself is
/// refused by the window's run, as before, not by the copy.
fn only_reads_a_design(id: &str, params: &Value) -> bool {
    let Some(given) = params.as_object() else { return false };
    let path = given.get("path").and_then(Value::as_str).unwrap_or_default();
    // The extensions Insert Design reads itself, without an importer.
    let design = std::path::Path::new(path)
        .extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| ["sc", "solidcraft", "json"].iter().any(|d| x.eq_ignore_ascii_case(d)));
    let reads = match id {
        "component.insert_design" => design && given.get("format").is_none_or(Value::is_null),
        "component.relink" => crate::io::is_design_path(path),
        _ => false,
    };
    reads && given.keys().all(|k| k == "path" || !NAMES_A_FILE.contains(&k.as_str()))
}

/// Whether `params` name a file or folder.
pub fn names_a_file(params: &Value) -> bool {
    params.as_object().is_some_and(|o| o.keys().any(|k| NAMES_A_FILE.contains(&k.as_str())))
}

/// Can `command` be evaluated ahead on a copy of the session with no effect outside it?
pub fn computes_ahead(command: &str, params: &Value) -> bool {
    let Some(id) = find_command(command).map(|c| c.id) else { return false };
    // A checkpoint restored is evaluated ahead too (the copy takes it, `Session::ahead_for`); one
    // only forgotten evaluates nothing.
    if matches!(id, "edit.undo" | "edit.redo") || (id == "edit.restore_checkpoint" && params.get("forget").and_then(Value::as_bool) != Some(true)) {
        return true;
    }
    let area = id.split('.').next().unwrap_or_default();
    AHEAD_AREAS.contains(&area)
        && !["export", "import", "save", "library"].iter().any(|w| id.contains(w))
        && (!names_a_file(params) || only_reads_a_design(id, params))
}
