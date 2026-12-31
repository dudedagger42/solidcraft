//! Contract and result types for `workspace.list`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// List the workspaces and what each is for. Reads only, and shows none of them.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceListParams {
    /// Also list the commands of the add-ins' workspaces, each with the schema of its parameters.
    #[serde(default)]
    pub commands: Option<bool>,
}

/// What `workspace.list` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkspaceListResult {
    pub workspaces: Vec<ListedWorkspace>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// One workspace of `workspace.list`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ListedWorkspace {
    pub id: String,
    pub name: String,
    /// What it is for.
    pub about: String,
    /// Whether the window shows it now. Its commands run whichever is shown.
    pub active: bool,
    /// The first part of its commands' ids: `sketch` of `sketch.line`.
    pub families: Vec<String>,
    /// With `commands`: the add-in's commands. SolidCraft's own are in `engine.commands`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<WorkspaceCommand>,
}

/// A command of an add-in.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkspaceCommand {
    pub id: String,
    pub label: String,
    pub description: String,
    /// The JSON Schema of its parameters, or `null` until the add-in has run once and told it.
    pub input: Option<Value>,
    /// Why it cannot run now; `null` when it can.
    pub disabled_reason: Option<String>,
}
