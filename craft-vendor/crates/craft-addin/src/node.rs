//! Builders for the ui@0 wire profile: ui-intent `Node` JSON (SolidCraft v0.58.0) for the kinds
//! add-in panels use. Ids are `<module>/<path>`; the root's id is the module id.

use serde_json::{Value, json};

fn user(s: &str) -> Value {
    json!({ "user": s })
}

fn node(id: &str, kind: Value) -> Value {
    json!({ "id": id, "kind": kind })
}

pub fn section(id: &str, label: Option<&str>, children: Vec<Value>) -> Value {
    node(id, json!({ "group": { "purpose": "section", "label": label.map(user), "children": children } }))
}

pub fn heading(id: &str, text: &str) -> Value {
    node(id, json!({ "text": { "role": "heading", "text": user(text) } }))
}

pub fn body(id: &str, text: &str) -> Value {
    node(id, json!({ "text": { "role": "body", "text": user(text) } }))
}

pub fn readout(id: &str, label: &str, value: &str) -> Value {
    node(id, json!({ "readout": { "label": user(label), "value": user(value) } }))
}

pub fn separator(id: &str) -> Value {
    node(id, json!("separator"))
}

/// A button. `disabled` is the reason it cannot be used now, shown to the user.
pub fn action(id: &str, label: &str, command: &str, disabled: Option<&str>) -> Value {
    let availability = match disabled {
        Some(reason) => json!({ "disabled": user(reason) }),
        None => json!("enabled"),
    };
    node(
        id,
        json!({ "action": {
            "label": user(label), "icon": null, "action": { "command": { "id": command, "params": null } },
            "availability": availability, "checked": null, "pressed": false, "busy": false, "help": null, "shortcut": null
        } }),
    )
}

/// Keeps an [`action`] to the person at the computer: the host does not send it on for a click or
/// key that a script or an agent made. For what must not happen without the user. A host that cannot
/// tell the two apart gets it disabled; [`crate::person_only`] says so in time to explain it.
pub fn person_only(mut action: Value) -> Value {
    if let Some(fields) = action.pointer_mut("/kind/action").and_then(Value::as_object_mut) {
        fields.insert("person_only".into(), json!(true));
    }
    action
}

fn value(id: &str, label: &str, ty: Value, data: Value, revision: u64) -> Value {
    node(
        id,
        json!({ "value": {
            "label": user(label), "ty": ty, "value": data, "revision": revision,
            "availability": "enabled", "commit": "on_submit", "help": null
        } }),
    )
}

/// Value fields carry a `revision`: raise it only when the add-in changes the value itself.
/// The host keeps the user's edit buffer while the revision is the one it last saw, so raising
/// it for the user's own `Set` would throw their typing away.
pub fn text_field(id: &str, label: &str, text: &str, revision: u64) -> Value {
    value(id, label, json!("text"), json!({ "text": text }), revision)
}

pub fn number_field(id: &str, label: &str, number: f64, unit: Option<&str>, min: Option<f64>, max: Option<f64>, revision: u64) -> Value {
    value(id, label, json!({ "number": { "unit": unit, "min": min, "max": max, "step": null } }), json!({ "number": number }), revision)
}

/// One-of choice; `options` are `(id, label)`.
pub fn choice(id: &str, label: &str, options: &[(&str, &str)], selected: &str, revision: u64) -> Value {
    let options: Vec<Value> = options.iter().map(|(o, l)| json!({ "id": o, "label": user(l), "icon": null, "availability": "enabled" })).collect();
    value(id, label, json!({ "choice": { "options": options, "cardinality": "one" } }), json!({ "choice": [selected] }), revision)
}

/// One row of [`list`], [`tree`] or [`table`]. Its id is a node id like any other: it is what a
/// `select` or `expand` intent names, so keep it for the same thing from one tree to the next.
#[derive(Debug, Clone)]
pub struct Row(Value);

impl Row {
    pub fn new(id: &str, label: &str) -> Self {
        Self(json!({
            "id": id, "depth": 0, "label": user(label), "icon": null, "expanded": null, "selected": false,
            "cells": [], "badges": [], "actions": [], "availability": "enabled"
        }))
    }

    /// How far a tree's row is indented: 0 for the outermost.
    pub fn depth(self, depth: u16) -> Self {
        self.with("depth", json!(depth))
    }

    /// A tree's row that has rows under it: open or folded. Leave the rows under a folded one out.
    pub fn expanded(self, open: bool) -> Self {
        self.with("expanded", json!(open))
    }

    pub fn selected(self, selected: bool) -> Self {
        self.with("selected", json!(selected))
    }

    /// A table's row: its text in each column.
    pub fn cells(self, cells: &[&str]) -> Self {
        self.with("cells", cells.iter().map(|cell| user(cell)).collect())
    }

    /// A short text at the row's right end.
    pub fn badge(mut self, text: &str) -> Self {
        let id = self.0.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
        if let Some(badges) = self.0.get_mut("badges").and_then(Value::as_array_mut) {
            badges.push(node(&format!("{id}/badge{}", badges.len()), json!({ "text": { "role": "note", "text": user(text) } })));
        }
        self
    }

    /// The row cannot be picked now, for the reason shown to the user.
    pub fn disabled(self, reason: &str) -> Self {
        self.with("availability", json!({ "disabled": user(reason) }))
    }

    fn with(mut self, key: &str, value: Value) -> Self {
        if let Some(row) = self.0.as_object_mut() {
            row.insert(key.to_owned(), value);
        }
        self
    }
}

fn collection(id: &str, shape: &str, columns: &[(&str, &str)], rows: Vec<Row>) -> Value {
    let columns: Vec<Value> = columns.iter().map(|(id, label)| json!({ "id": id, "label": user(label) })).collect();
    let rows: Vec<Value> = rows.into_iter().map(|row| row.0).collect();
    node(
        id,
        json!({ "collection": {
            "shape": shape, "columns": columns, "total_rows": rows.len(), "window": { "start": 0, "rows": rows },
            "selection_actions": [], "reorder": null, "drag": null
        } }),
    )
}

/// Rows under each other. The user picks them: see [`selection`].
pub fn list(id: &str, rows: Vec<Row>) -> Value {
    collection(id, "list", &[], rows)
}

/// Rows indented by their [`Row::depth`], with those under a folded one left out. See [`selection`]
/// and [`expansion`].
pub fn tree(id: &str, rows: Vec<Row>) -> Value {
    collection(id, "tree", &[], rows)
}

/// Rows of [`Row::cells`] under `columns`, which are `(id, label)`: at most 32.
pub fn table(id: &str, columns: &[(&str, &str)], rows: Vec<Row>) -> Value {
    collection(id, "table", columns, rows)
}

/// How a `select` intent changes the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectMode {
    /// Only the rows named are selected now.
    Replace,
    /// The rows named change between selected and not.
    Toggle,
    /// From the row last picked to the one named.
    Range,
}

/// The rows the user picked, by id, when the intent is a selection.
pub fn selection(act: &Value) -> Option<(Vec<&str>, SelectMode)> {
    let select = act.get("select")?;
    let mode = match select.get("mode")?.as_str()? {
        "replace" => SelectMode::Replace,
        "toggle" => SelectMode::Toggle,
        "range" => SelectMode::Range,
        _ => return None,
    };
    Some((select.get("ids")?.as_array()?.iter().filter_map(Value::as_str).collect(), mode))
}

/// Whether the row the intent names is to be open, when the intent folds or unfolds it.
pub fn expansion(act: &Value) -> Option<bool> {
    act.get("expand")?.as_bool()
}

/// `severity`: `info`, `warning` or `error`.
pub fn notice(id: &str, severity: &str, text: &str) -> Value {
    node(id, json!({ "notice": { "severity": severity, "text": user(text), "actions": [], "lifetime": "persistent" } }))
}

pub fn progress(id: &str, label: &str, fraction: Option<f64>) -> Value {
    node(id, json!({ "progress": { "label": user(label), "fraction": fraction } }))
}

/// The value an intent sets, for the common kinds: `{"set": {"text": "x"}}` -> `"x"`.
pub fn set_value(act: &Value) -> Option<&Value> {
    act.get("set")?.as_object()?.values().next()
}

pub fn is_activate(act: &Value) -> bool {
    act.as_str() == Some("activate")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builders_stay_inside_the_wire_profile() {
        let tree = section(
            "m",
            Some("Panel"),
            vec![
                heading("m/h", "Title"),
                body("m/b", "Text"),
                readout("m/r", "Peak", "213 MPa"),
                separator("m/s"),
                action("m/a", "Run", "demo.run", None),
                person_only(action("m/x", "Post now", "demo.post", None)),
                action("m/d", "Stop", "demo.stop", Some("Nothing is running.")),
                text_field("m/t", "Name", "x", 1),
                number_field("m/n", "Force", 10.0, Some("N"), Some(0.0), None, 1),
                choice("m/c", "Material", &[("steel", "Steel"), ("al", "Aluminium")], "steel", 1),
                list("m/l", vec![Row::new("m/l/a", "A").selected(true).badge("new").badge("2"), Row::new("m/l/b", "B").disabled("Not yet.")]),
                tree("m/o", vec![Row::new("m/o/s", "Setup").expanded(true), Row::new("m/o/s/p", "Pocket").depth(1)]),
                table("m/e", &[("tool", "Tool"), ("d", "Diameter")], vec![Row::new("m/e/1", "T1").cells(&["T1", "6 mm"])]),
                notice("m/w", "warning", "Coarse mesh"),
                progress("m/p", "Solving", Some(0.5)),
            ],
        );
        assert_eq!(craft_channel::ui::check_tree("m", &tree), Ok(()));
    }

    #[test]
    fn reads_intents() {
        assert_eq!(set_value(&json!({"set": {"text": "hi"}})), Some(&json!("hi")));
        assert_eq!(set_value(&json!("activate")), None);
        assert!(is_activate(&json!("activate")));
        assert!(!is_activate(&json!({"set": {"bool": true}})));
        let picked = json!({"select": {"ids": ["m/l/a"], "mode": "toggle"}});
        assert_eq!(selection(&picked), Some((vec!["m/l/a"], SelectMode::Toggle)));
        assert_eq!((selection(&json!("activate")), selection(&json!({"select": {"ids": [], "mode": "all"}}))), (None, None));
        assert_eq!((expansion(&json!({"expand": false})), expansion(&picked)), (Some(false), None));
    }
}
