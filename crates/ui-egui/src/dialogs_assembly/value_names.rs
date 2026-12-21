//! Parameter names for a joint's values, typed in Edit Joint and Drive Joints. A name makes the
//! value a read-only parameter that features and expressions read (`parameters.name_joint_value`);
//! an emptied field clears it. The dialogs keep what was typed; OK sends one command per value
//! whose text differs from the name it has.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use solidcraft_engine::doc::Document;
use solidcraft_engine::doc::joints::{Joint, JointKind};

use crate::dialogs::tool_body::ToolBody;
use crate::tool_form::Field;

/// What was typed in the Parameter name fields, by (joint id, value index). A value nothing was
/// typed for is absent: it shows the name it has.
pub(crate) type ValueNames = BTreeMap<(u64, usize), String>;

/// The command that names or clears a joint value.
const NAME: &str = "parameters.name_joint_value";
/// The command that renames a name a joint value already has.
const RENAME: &str = "parameters.rename";

/// Whether `command` is one of the commands these fields send (a preview leaves them out).
pub(crate) fn is_command(command: &str) -> bool {
    command == NAME || command == RENAME
}

/// The name offered while a field is empty: the joint's name without spaces and the value's own
/// name, such as `SliderJoint1_distance`.
pub(crate) fn suggested(joint: &Joint, index: usize) -> String {
    let dof = joint.kind.dofs().get(index).copied().unwrap_or("value");
    format!("{}_{dof}", joint.name.split_whitespace().collect::<String>())
}

/// One value whose name the dialog changes: the name it has, and the one typed.
struct Change {
    joint: u64,
    index: usize,
    from: Option<String>,
    to: Option<String>,
}

fn changes(doc: &Document, names: &ValueNames, only: Option<u64>) -> Vec<Change> {
    names
        .iter()
        .filter(|((joint, _), _)| only.is_none_or(|id| id == *joint))
        .filter_map(|(&(joint, index), typed)| {
            let j = doc.assembly.joints.iter().find(|j| j.id == joint)?;
            j.kind.dofs().get(index)?;
            let from = j.value_param(index).map(str::to_string);
            let to = Some(typed.trim().to_string()).filter(|t| !t.is_empty());
            (from != to).then_some(Change { joint, index, from, to })
        })
        .collect()
}

/// The commands that give the typed names, in the order of the joints' values: name a value
/// that has none, clear one (typed empty), or rename one that has a name.
pub(crate) fn commands(doc: &Document, names: &ValueNames) -> Vec<(String, Value)> {
    changes(doc, names, None)
        .into_iter()
        .map(|c| match (c.from, c.to) {
            (Some(old), Some(new)) => (RENAME.to_string(), json!({"name": old, "new_name": new})),
            (_, to) => (NAME.to_string(), json!({"joint": c.joint, "value": c.index, "name": to})),
        })
        .collect()
}

/// Why the names typed for `joint` would be refused, in the engine's own words: the same
/// document rules the commands run, tried on a copy.
pub(crate) fn problem(doc: &Document, names: &ValueNames, joint: u64) -> Option<String> {
    let pending = changes(doc, names, Some(joint));
    if pending.is_empty() {
        return None;
    }
    let mut next = doc.clone();
    for c in pending {
        let done = match (&c.from, &c.to) {
            (Some(old), Some(new)) => next.rename_param(old, new).map(|_| ()),
            (_, to) => next.set_joint_value_param(c.joint, c.index, to.as_deref()),
        };
        if let Err(e) = done {
            return Some(e.to_string());
        }
    }
    None
}

/// The Parameter name fields for the values of `joint` (as `kind`, which an open Edit Joint may
/// have changed), then why a typed name is refused. In a section when `section` says whether to
/// open it now (Edit Joint), else loose (Drive Joints). Reports Enter in a field.
pub(crate) fn show(host: &mut impl ToolBody, doc: &Document, joint: &Joint, kind: JointKind, names: &mut ValueNames, section: Option<bool>) -> bool {
    let dofs = kind.dofs();
    let many = dofs.len() > 1;
    let mut rows: Vec<Row> = dofs
        .iter()
        .enumerate()
        .map(|(index, dof)| Row {
            index,
            shown: names.get(&(joint.id, index)).cloned().unwrap_or_else(|| joint.value_param(index).unwrap_or_default().to_string()),
            label: if many { tr!("joint.value_name_of", value = super::capital(dof)) } else { tr!("joint.value_name").to_string() },
            id: format!("value_name_{}_{dof}", joint.id),
            placeholder: suggested(joint, index),
            changed: false,
        })
        .collect();
    let mut fields = Vec::new();
    for row in &mut rows {
        fields.push(Field::tracked_text(&row.id, &row.label, &mut row.shown, &row.placeholder, &mut row.changed));
    }
    let hint = tr!("joint.value_name_hint");
    fields.push(Field::hint("value_name_hint", hint));
    let message = problem(doc, names, joint.id);
    if let Some(why) = &message {
        fields.push(Field::error_status("value_name_error", why));
    }
    let enter = match section {
        Some(open) => host.show([Field::section("joint_value_names", tr!("joint.value_names"), false, fields).reveal(open)]),
        None => host.show(fields),
    };
    for row in rows.into_iter().filter(|row| row.changed) {
        names.insert((joint.id, row.index), row.shown);
    }
    enter
}

/// One Parameter name field as it is drawn.
struct Row {
    index: usize,
    shown: String,
    label: String,
    id: String,
    placeholder: String,
    changed: bool,
}
