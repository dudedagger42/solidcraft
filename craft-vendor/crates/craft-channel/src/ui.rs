//! `ui@0` (draft): add-in panels drawn by the host.
//!
//! A module's tree is a `solidcraft-ui-intent` `Node` in its JSON form, limited to the kinds in
//! [`WIRE_KINDS`]; the host validates it before drawing. Every node id starts with the module id,
//! and the root's id is the module id, so the host can route intents by their first segment.
//!
//! | method | kind | direction |
//! |---|---|---|
//! | `ui.modules` | request | host -> add-in: the modules it shows |
//! | `ui.describe` | request | host -> add-in: a module's current snapshot |
//! | `ui.intent` | request | host -> add-in: one user input, answered with `Applied` |
//! | `ui.snapshot` | notify | add-in -> host: a module changed on its own (progress, a result) |
//!
//! Intents carry a per-module sequence number; `Applied.through_seq` acknowledges it. The host
//! drops a snapshot whose `seq` is older than the one it holds, and an intent whose `instance`
//! is not the module's current one.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const NAME: &str = "ui";
pub const MAJOR: u32 = 0;
/// 2 added `collection`: read-only lists, trees and tables.
pub const MINOR: u32 = 2;

pub const MODULES: &str = "ui.modules";
pub const DESCRIBE: &str = "ui.describe";
pub const INTENT: &str = "ui.intent";
pub const SNAPSHOT: &str = "ui.snapshot";

/// The node kinds of the pinned wire profile (ui-intent at SolidCraft v0.58.0; `collection` since
/// `ui@0.2`, see [`check_tree`]).
pub const WIRE_KINDS: &[&str] = &["group", "text", "readout", "action", "action_set", "separator", "value", "collection", "notice", "progress"];

/// The most columns a table has.
pub const MAX_COLUMNS: usize = 32;
/// The deepest a tree's row is indented.
pub const MAX_ROW_DEPTH: u64 = 32;

const MAX_NODES: usize = 10_000;
const TOO_LARGE: &str = "the tree is larger than 10,000 nodes or deeper than 64";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleDecl {
    pub id: String,
    pub title: String,
    /// A ui-intent role in snake case; add-in panels use `tool_panel`.
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modules {
    pub modules: Vec<ModuleDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Describe {
    pub module: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub module: String,
    pub instance: u64,
    pub seq: u64,
    pub root: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    pub module: String,
    pub instance: u64,
    pub seq: u64,
    pub node: String,
    /// ui-intent `Act` JSON: `"activate"`, `{"set": {"text": "x"}}`, ...
    pub act: Value,
    /// `live`, `commit` or `cancel`.
    pub phase: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    pub through_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
}

/// The node kinds a tree uses that are outside the wire profile, or a reason it is malformed.
///
/// A `collection` is read-only: every row is in the window, no row is moved or dragged, and neither
/// the rows nor the selection carry actions. The user picks rows (`select`, with the row ids and
/// `replace`, `toggle` or `range`) and folds them (`expand`); the add-in answers with the new tree.
/// Rows and their badges count as nodes.
pub fn check_tree(module: &str, root: &Value) -> Result<(), String> {
    if root.get("id").and_then(Value::as_str) != Some(module) {
        return Err(format!("the root's id is not `{module}`"));
    }
    let mut stack = vec![(root, 0usize)];
    let mut count = 0usize;
    while let Some((node, depth)) = stack.pop() {
        count += 1;
        if count > MAX_NODES || depth > 64 {
            return Err(TOO_LARGE.into());
        }
        let id = node.get("id").and_then(Value::as_str).ok_or("a node has no id")?;
        inside(module, id)?;
        let kind = node.get("kind").ok_or_else(|| format!("node `{id}` has no kind"))?;
        let name = match kind {
            Value::String(s) => s.as_str(),
            Value::Object(o) if o.len() == 1 => o.keys().next().map(String::as_str).unwrap_or_default(),
            _ => return Err(format!("node `{id}` has a malformed kind")),
        };
        if !WIRE_KINDS.contains(&name) {
            return Err(format!("node `{id}` uses kind `{name}`, outside the ui@0 wire profile"));
        }
        if name == "collection" {
            count += check_collection(module, id, kind.get(name).unwrap_or(&Value::Null))?;
            if count > MAX_NODES {
                return Err(TOO_LARGE.into());
            }
            continue;
        }
        let children = kind.get(name).and_then(|k| k.get("children")).and_then(Value::as_array);
        stack.extend(children.into_iter().flatten().map(|c| (c, depth + 1)));
    }
    Ok(())
}

fn inside(module: &str, id: &str) -> Result<(), String> {
    if id == module || id.strip_prefix(module).is_some_and(|rest| rest.starts_with('/')) {
        return Ok(());
    }
    Err(format!("node `{id}` is outside module `{module}`"))
}

/// The rows and badges of the collection `id`, or why it is outside the profile.
fn check_collection(module: &str, id: &str, list: &Value) -> Result<usize, String> {
    let items = |of: &'_ Value, key: &str| of.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    if ["reorder", "drag"].iter().any(|key| list.get(key).is_some_and(|v| !v.is_null())) || items(list, "selection_actions") > 0 {
        return Err(format!("collection `{id}` moves rows or acts on them: the ui@0 wire profile only shows and picks them"));
    }
    if items(list, "columns") > MAX_COLUMNS {
        return Err(format!("collection `{id}` has more than {MAX_COLUMNS} columns"));
    }
    let window = list.get("window").unwrap_or(&Value::Null);
    let rows = window.get("rows").and_then(Value::as_array).ok_or_else(|| format!("collection `{id}` has no rows"))?;
    let total = list.get("total_rows").and_then(Value::as_u64);
    if window.get("start").and_then(Value::as_u64) != Some(0) || total != u64::try_from(rows.len()).ok() {
        return Err(format!("collection `{id}` does not hold all of its rows"));
    }
    let mut count = rows.len();
    for row in rows {
        let row_id = row.get("id").and_then(Value::as_str).ok_or_else(|| format!("collection `{id}` has a row without an id"))?;
        inside(module, row_id)?;
        if items(row, "actions") > 0 {
            return Err(format!("row `{row_id}` has actions, outside the ui@0 wire profile"));
        }
        if items(row, "cells") > MAX_COLUMNS {
            return Err(format!("row `{row_id}` has more than {MAX_COLUMNS} cells"));
        }
        if row.get("depth").and_then(Value::as_u64).is_none_or(|depth| depth > MAX_ROW_DEPTH) {
            return Err(format!("row `{row_id}` has no depth of at most {MAX_ROW_DEPTH}"));
        }
        for badge in row.get("badges").and_then(Value::as_array).into_iter().flatten() {
            count += 1;
            inside(module, badge.get("id").and_then(Value::as_str).ok_or_else(|| format!("row `{row_id}` has a badge without an id"))?)?;
            if badge.get("kind").and_then(|kind| kind.get("text")).is_none() {
                return Err(format!("row `{row_id}` has a badge that is not text"));
            }
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(id: &str) -> Value {
        json!({"id": id, "kind": {"text": {"role": "body", "text": {"user": "hi"}}}})
    }

    #[test]
    fn trees_are_checked() {
        let ok = json!({"id": "echo.panel", "kind": {"group": {"purpose": "section", "label": null, "children": [text("echo.panel/a"), {"id": "echo.panel/s", "kind": "separator"}]}}});
        assert_eq!(check_tree("echo.panel", &ok), Ok(()));
        let cases = [
            (text("other"), "root's id"),
            (json!({"id": "echo.panel", "kind": {"group": {"children": [text("other.panel/a")]}}}), "outside module"),
            (json!({"id": "echo.panel", "kind": {"canvas": {}}}), "kind `canvas`"),
            (json!({"id": "echo.panel"}), "no kind"),
            (json!({"id": "echo.panel", "kind": {"group": {"children": [{"kind": "separator"}]}}}), "no id"),
            (json!({"id": "echo.panel", "kind": {"a": 1, "b": 2}}), "malformed"),
        ];
        for (tree, want) in cases {
            let err = check_tree("echo.panel", &tree).unwrap_err();
            assert!(err.contains(want), "{err}");
        }
        let mut deep = text("echo.panel/x");
        for _ in 0..70 {
            deep = json!({"id": "echo.panel", "kind": {"group": {"children": [deep]}}});
        }
        assert!(check_tree("echo.panel", &deep).unwrap_err().contains("deeper"));
    }

    fn list(change: impl FnOnce(&mut Value)) -> Value {
        let row = json!({"id": "echo.panel/l/a", "depth": 0, "label": {"user": "A"}, "icon": null, "expanded": null, "selected": false,
            "cells": [], "badges": [text("echo.panel/l/a/b")], "actions": [], "availability": "enabled"});
        let mut list = json!({"shape": "list", "columns": [], "total_rows": 1, "window": {"start": 0, "rows": [row]},
            "selection_actions": [], "reorder": null, "drag": null});
        change(&mut list);
        json!({"id": "echo.panel", "kind": {"group": {"children": [{"id": "echo.panel/l", "kind": {"collection": list}}]}}})
    }

    #[test]
    fn collections_are_complete_and_read_only() {
        assert_eq!(check_tree("echo.panel", &list(|_| {})), Ok(()));
        type Change = fn(&mut Value);
        let cases: [(Change, &str); 11] = [
            (|l| l["reorder"] = json!({"within": true, "into": false}), "moves rows"),
            (|l| l["drag"] = json!("part"), "moves rows"),
            (|l| l["selection_actions"] = json!([text("echo.panel/l/x")]), "moves rows"),
            (|l| l["total_rows"] = json!(5), "all of its rows"),
            (|l| l["window"]["start"] = json!(1), "all of its rows"),
            (|l| l["window"] = json!({}), "no rows"),
            (|l| l["columns"] = json!(vec![0; MAX_COLUMNS + 1]), "columns"),
            (|l| l["window"]["rows"][0]["id"] = json!("other/a"), "outside module"),
            (|l| l["window"]["rows"][0]["depth"] = json!(MAX_ROW_DEPTH + 1), "depth"),
            (|l| l["window"]["rows"][0]["actions"] = json!([text("echo.panel/l/a/x")]), "has actions"),
            (|l| l["window"]["rows"][0]["badges"] = json!([{"id": "echo.panel/l/a/b", "kind": "separator"}]), "not text"),
        ];
        for (change, want) in cases {
            let err = check_tree("echo.panel", &list(change)).unwrap_err();
            assert!(err.contains(want), "{want}: {err}");
        }
        let many = list(|l| {
            let row = l["window"]["rows"][0].clone();
            l["window"]["rows"] = json!(vec![row; 6_000]);
            l["total_rows"] = json!(6_000);
        });
        assert!(check_tree("echo.panel", &many).unwrap_err().contains("larger"), "rows and badges are nodes");
    }
}
