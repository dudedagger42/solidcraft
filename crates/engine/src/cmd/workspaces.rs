//! `workspace.list`: Design, Drawing and Render, and what the window told this session of its
//! add-ins and built-in tools ([`crate::addins`]).
use serde_json::Value;

use super::CommandSpec;
use crate::params::bad;
use crate::schema::workspaces::{ListedWorkspace, WorkspaceCommand, WorkspaceListParams, WorkspaceListResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Session};

const LIST_CONTRACT: TypedContract<WorkspaceListParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("workspace.list", "List Workspaces", crate::checked!("workspace.list", list))
    .any_part()
    .icon("list")
    .noundo()
    .doc_only()
    .read_only()
    .contract(&LIST_CONTRACT)
    .output(output_schema_for::<WorkspaceListResult>)
    .params(
        "commands?: bool (default false; true adds the commands of the add-ins' workspaces with their parameters) → workspaces: \
         [{id, name, about, active, families, commands?}]: Design, Drawing, Render and those of the add-ins and built-in tools that are on. \
         families is the first part of the workspace's command ids. A command runs whichever workspace is shown. The command line and headless \
         servers have the first three; read-only",
    )];

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "workspace.list";
    let p: WorkspaceListParams =
        if p.is_null() { WorkspaceListParams::default() } else { serde_json::from_value(p.clone()).map_err(|e| bad(cmd, e.to_string()))? };
    let catalog = &s.addins;
    let shown = catalog.active.as_deref();
    let own = crate::addins::OWN.iter().map(|(id, name, about, families)| ListedWorkspace {
        id: (*id).into(),
        name: (*name).into(),
        about: (*about).into(),
        active: shown == Some(*id),
        families: families.iter().map(|f| (*f).to_owned()).collect(),
        commands: Vec::new(),
    });
    let more = catalog.workspaces.iter().map(|w| ListedWorkspace {
        id: w.id.clone(),
        name: w.name.clone(),
        about: w.about.clone(),
        active: shown == Some(w.id.as_str()),
        families: w.families.clone(),
        commands: catalog
            .commands
            .iter()
            .filter(|c| p.commands == Some(true) && c.id.split('.').next().is_some_and(|family| w.families.iter().any(|f| f == family)))
            .map(|c| WorkspaceCommand {
                id: c.id.clone(),
                label: c.label.clone(),
                description: c.description.clone(),
                input: c.input.clone(),
                disabled_reason: c.disabled.clone(),
            })
            .collect(),
    });
    let reply = WorkspaceListResult { workspaces: own.chain(more).collect(), param_warnings: Vec::new() };
    serde_json::to_value(reply).map_err(|e| bad(cmd, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addins::{AddinCommand, Catalog, Workspace, may_add};
    use serde_json::json;

    fn with_mill() -> Session {
        let cut = AddinCommand {
            id: "mill.cut".into(),
            addin: "Mill".into(),
            label: "Cut".into(),
            description: "Cuts the part.".into(),
            input: Some(json!({"type": "object", "properties": {"depth": {"type": "number"}}})),
            disabled: None,
            read_only: false,
            own_files: true,
        };
        let workspace = Workspace { id: "addin:mill/main".into(), name: "Mill".into(), about: "Cuts.".into(), families: vec!["mill".into()] };
        let addins = Catalog { commands: vec![cut], workspaces: vec![workspace], active: Some("addin:mill/main".into()) };
        Session { addins: addins.into(), ..Session::default() }
    }

    /// Without a window there are Design, Drawing and Render, and every family they name exists.
    #[test]
    fn the_own_workspaces_name_real_command_families() {
        let reply = Session::default().execute("workspace.list", &json!({})).unwrap();
        let list = reply["workspaces"].as_array().unwrap();
        assert_eq!(list.iter().map(|w| w["id"].as_str().unwrap()).collect::<Vec<_>>(), ["design", "drawing", "render"]);
        for family in list.iter().flat_map(|w| w["families"].as_array().unwrap()).map(|f| f.as_str().unwrap()) {
            assert!(crate::command_specs().iter().any(|c| c.id.split('.').next() == Some(family)), "no command begins with {family}");
        }
    }

    /// A new family of commands is either in one of the workspaces or named here as one that works
    /// everywhere: otherwise a search in its workspace would not find it.
    #[test]
    fn every_command_family_has_its_place() {
        const EVERYWHERE: &[&str] = &[
            "browser",
            "design_notes",
            "diagnostics",
            "doc",
            "document",
            "edit",
            "engine",
            "expr",
            "file",
            "generator",
            "layout",
            "library",
            "markup",
            "measurement",
            "named_selection",
            "note",
            "panel",
            "parts",
            "plugin",
            "select",
            "selection",
            "settings",
            "storage",
            "tab",
            "ui",
            "view",
            "window",
            "workspace",
        ];
        let placed = |family: &str| EVERYWHERE.contains(&family) || crate::addins::OWN.iter().any(|(.., own)| own.contains(&family));
        let lost: std::collections::BTreeSet<&str> =
            crate::command_specs().iter().filter_map(|c| c.id.split('.').next()).filter(|family| !placed(family)).collect();
        assert!(lost.is_empty(), "in no workspace: {lost:?}");
    }

    /// An add-in's command is listed and described like SolidCraft's own, also after another
    /// design took the session's place, and is refused as a step of a script.
    #[test]
    fn an_addins_command_is_in_the_registry() {
        let mut s = with_mill();
        s.execute("file.new", &json!({})).unwrap();
        let all = s.execute("engine.commands", &json!({})).unwrap();
        assert!(all.as_array().unwrap().iter().any(|c| c["id"] == "mill.cut" && c["enabled"] == true));
        assert_eq!(s.execute("engine.describe", &json!({"command": "MILL.cut"})).unwrap()["input"]["properties"]["depth"]["type"], "number");
        let listed = s.execute("workspace.list", &json!({"commands": true})).unwrap();
        assert_eq!(listed["workspaces"][3]["active"], true);
        assert_eq!(listed["workspaces"][3]["commands"][0]["id"], "mill.cut");
        assert!(s.execute("workspace.list", &json!({})).unwrap()["workspaces"][3].get("commands").is_none());
        let refused = s.run_script(&json!([{"command": "mill.cut", "params": {}}])).map(Value::from);
        let said = refused.map_or_else(|e| e.to_string(), |v| v.to_string());
        assert!(said.contains("request of its own"), "{said}");
    }

    #[test]
    fn an_addin_cannot_take_the_name_of_a_family() {
        let s = Session::default();
        assert!(!may_add(&s, "solid") && !may_add(&s, "Sketch") && may_add(&s, "mill"));
    }
}
