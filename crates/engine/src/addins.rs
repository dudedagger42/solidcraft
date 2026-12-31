//! What add-ins and built-in tools add to the command registry while the window runs: the window
//! hands every session a [`Catalog`], so that `engine.commands`, `engine.describe` and
//! `workspace.list` name an add-in's commands like SolidCraft's own.
//!
//! The engine never runs one: an add-in is a program of its own that the window talks to. A command
//! line or headless server has none, and an id here that reaches [`Session::execute`] is refused.
use crate::{EngineError, Result, Session};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub commands: Vec<AddinCommand>,
    /// The workspaces besides Design, Drawing and Render.
    pub workspaces: Vec<Workspace>,
    /// The id of the workspace the window shows; `None` without a window.
    pub active: Option<String>,
}

/// A command an add-in or a built-in tool offers, called as `<add-in>.<command>`.
#[derive(Clone, Debug, PartialEq)]
pub struct AddinCommand {
    pub id: String,
    /// The add-in's name.
    pub addin: String,
    pub label: String,
    pub description: String,
    /// The JSON Schema of its parameters; `None` until the add-in has run once and told it.
    pub input: Option<Value>,
    /// Why it cannot run now.
    pub disabled: Option<String>,
    /// It changes nothing. An add-in's never says so of itself: SolidCraft cannot check it.
    pub read_only: bool,
    /// It may use files that a caller's allowed folders do not hold it to. An add-in's always may.
    pub own_files: bool,
}

/// A workspace of an add-in or a built-in tool.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    /// As the window's workspace switch takes it.
    pub id: String,
    pub name: String,
    pub about: String,
    /// The first part of its commands' ids (`camcraft` of `camcraft.generate`).
    pub families: Vec<String>,
}

/// Design, Drawing and Render: id, name, what each is for, and its own command families. What
/// works everywhere (`file`, `view`, `edit`, `select`, …) is in none.
pub(crate) const OWN: &[(&str, &str, &str, &[&str])] = &[
    (
        "design",
        "Design",
        "Parts and assemblies: sketches, solids, surfaces, sheet metal, frames, joints and their checks.",
        &[
            "sketch",
            "solid",
            "surface",
            "form",
            "sheet",
            "frame",
            "weld",
            "plastic",
            "construct",
            "component",
            "occurrence",
            "assembly",
            "joint",
            "motion",
            "contact",
            "explode",
            "body",
            "parameters",
            "config",
            "timeline",
            "inspect",
            "model",
            "mesh",
            "bend_note",
            "canvas",
            "face",
            "gear",
            "pointcloud",
            "pulley",
            "route",
            "scan",
            "shaft_spline",
            "tolerance",
            "annotation",
            "assemble",
        ],
    ),
    ("drawing", "Drawing", "Drawing sheets of the design: views, dimensions, notes, tables and their export.", &["drawing"]),
    ("render", "Render", "Pictures of the design: looks, materials, lights, cameras and render jobs.", &["render", "appearance", "material"]),
];

/// Whether an add-in with this id may add commands: its ids would otherwise be read as commands of
/// SolidCraft's own family or of an installed plugin.
pub fn may_add(s: &Session, addin: &str) -> bool {
    let own = crate::command_specs().iter().any(|c| c.id.split('.').next().is_some_and(|family| family.eq_ignore_ascii_case(addin)));
    !own && !s.plugin_state.packages.contains_key(addin)
}

/// The add-in command `id` names, by the rules of [`crate::find_command`].
pub fn find<'a>(s: &'a Session, id: &str) -> Option<&'a AddinCommand> {
    let id = crate::normalize_command_id(id)?;
    s.addins.commands.iter().find(|c| c.id.eq_ignore_ascii_case(id))
}

/// The refusal of a command that runs in an add-in, reached inside a script, a batch or a plugin.
pub(crate) fn refuse(s: &Session, id: &str) -> Result<()> {
    match find(s, id) {
        Some(c) => Err(EngineError::Refused {
            cmd: c.id.clone(),
            reason: format!("it runs in the add-in {}, so it cannot be a step of a script or batch: send it as a request of its own", c.addin),
        }),
        None => Ok(()),
    }
}
