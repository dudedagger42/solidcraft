//! Tools that ship in SolidCraft but can be turned off: a workspace of their own in the workspace
//! menu, and a switch in Preferences: on the Add-ins page, or on Plugins in a build without add-ins.
//!
//! A tool is one entry in [`TOOLS`]. [`Prefs::built_in_tools`] keeps what the user chose; code of a
//! tool that shows anything outside its workspace asks [`is_on`] first. The section and the menu rows
//! are not there while the list is empty.
use serde_json::json;

use crate::SolveApp;
use crate::prefs::Prefs;
use crate::ui_kit::{self, BackingTooltipExt as _};

/// One tool. `name`, `about`, `tabs` and `when_off` are ids of catalog sentences.
#[cfg_attr(not(feature = "fieldcraft"), allow(dead_code, reason = "nothing makes one while the list is empty"))]
pub(crate) struct Tool {
    /// `builtin:<name>`: the workspace as [`crate::workspace::enter`] takes it, and the key of its
    /// saved switch.
    pub id: &'static str,
    pub name: &'static str,
    /// The two lines of its row in the workspace menu: what it is for, and its ribbon tabs.
    pub about: &'static str,
    pub tabs: &'static str,
    /// The kit's name of its picture.
    pub icon: &'static str,
    /// The first part of its commands' ids (`gear` of `gear.create`), for `workspace.list`.
    pub families: &'static [&'static str],
    pub on_by_default: bool,
    /// What turning it off leaves behind, shown while it is off: what a design holds of it stays.
    pub when_off: &'static str,
    /// Shows its workspace. The one that was open has been left already. The ribbon goes back to
    /// Design's first tab from a tab SolidCraft does not have.
    pub enter: fn(&mut SolveApp) -> Result<(), String>,
    /// Puts back what `enter` changed; also called when it is turned off while it is open.
    pub leave: fn(&mut SolveApp),
}

const TOOLS: &[Tool] = &[
    #[cfg(all(feature = "fieldcraft", not(target_arch = "wasm32")))]
    crate::fieldcraft::TOOL,
];

/// The list, and the tool whose workspace the window shows.
pub(crate) struct State {
    pub tools: &'static [Tool],
    open: Option<&'static Tool>,
}

impl Default for State {
    fn default() -> Self {
        Self { tools: TOOLS, open: None }
    }
}

/// Whether the user has the tool on.
pub(crate) fn is_on(prefs: &Prefs, tool: &Tool) -> bool {
    prefs.built_in_tools.get(tool.id).copied().unwrap_or(tool.on_by_default)
}

/// The tool whose workspace is open.
pub(crate) fn open(app: &SolveApp) -> Option<&'static Tool> {
    app.built_in_tools.open
}

pub(crate) fn enter(app: &mut SolveApp, id: &str) -> Result<(), String> {
    if open(app).is_some_and(|tool| tool.id == id) {
        return Ok(());
    }
    if !crate::plugin_workspaces::switchable(app) {
        return Err(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
    }
    let tool = app.built_in_tools.tools.iter().find(|tool| tool.id == id).ok_or_else(|| tr!("addins.unknown_workspace", id = id))?;
    if !is_on(&app.preferences, tool) {
        return Err(tr!("addins.built_in_is_off", name = solidcraft_ui_text::tr_by_id(tool.name)));
    }
    if let Some(reason) = crate::plugin_workspaces::leave_best_effort(app) {
        app.messages.push(&reason, true, crate::now_ms());
    }
    leave(app);
    crate::addins::leave(app);
    (tool.enter)(app)?;
    app.built_in_tools.open = Some(tool);
    Ok(())
}

pub(crate) fn leave(app: &mut SolveApp) {
    if let Some(tool) = app.built_in_tools.open.take() {
        (tool.leave)(app);
    }
}

/// Its name and the kit's name of its picture, for the workspace switcher.
pub(crate) fn active_label(app: &SolveApp) -> Option<(String, String)> {
    open(app).map(|tool| (solidcraft_ui_text::tr_by_id(tool.name).to_owned(), tool.icon.to_owned()))
}

/// Leaves a tool that was turned off while its workspace is open.
pub(crate) fn leave_if_off(app: &mut SolveApp) {
    if open(app).is_some_and(|tool| !is_on(&app.preferences, tool)) {
        leave(app);
    }
}

/// The rows of the tools that are on, as large as Design's.
pub(crate) fn menu_items(app: &SolveApp) -> Vec<ui_kit::Item> {
    let enabled = crate::plugin_workspaces::switchable(app);
    let on = app.built_in_tools.tools.iter().filter(|tool| is_on(&app.preferences, tool));
    on.map(|tool| {
        let current = open(app).is_some_and(|open| open.id == tool.id);
        let mut item = crate::context_menu::act(&format!("ui.workspace.{}", tool.id), solidcraft_ui_text::tr_by_id(tool.name), tool.icon)
            .with(json!({ "workspace": tool.id }))
            .key(if current { "current" } else { "" })
            .on(enabled);
        if !enabled {
            item.tip = Some(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
        }
        item.aliases.push(format!("workspace:menu:{}", tool.id));
        item.detail(ui_kit::ItemDetail {
            lines: vec![solidcraft_ui_text::tr_by_id(tool.about).to_owned(), solidcraft_ui_text::tr_by_id(tool.tabs).to_owned()],
            badge: current.then(|| tr!("ui.workspace_current").to_string()),
            ramp: None,
        })
    })
    .collect()
}

/// The tools that are on, for `workspace.list`.
pub(crate) fn listed(app: &SolveApp) -> Vec<solidcraft_engine::addins::Workspace> {
    let on = app.built_in_tools.tools.iter().filter(|tool| is_on(&app.preferences, tool));
    on.map(|tool| solidcraft_engine::addins::Workspace {
        id: tool.id.to_owned(),
        name: solidcraft_ui_text::tr_by_id(tool.name).to_owned(),
        about: solidcraft_ui_text::tr_by_id(tool.about).to_owned(),
        families: tool.families.iter().map(|family| (*family).to_owned()).collect(),
    })
    .collect()
}

/// A switch for each tool, with its picture and name.
pub(crate) fn section(app: &mut SolveApp, ui: &mut egui::Ui) {
    let (tools, prefs) = (app.built_in_tools.tools, &mut app.preferences);
    if tools.is_empty() {
        return;
    }
    ui_kit::settings_list_section(ui, "addins_built_in", tr!("addins.built_in"), None, |ui| {
        for tool in tools {
            let mut on = is_on(prefs, tool);
            let switch = ui_kit::checkbox_icon(ui, solidcraft_ui_text::tr_by_id(tool.name), tool.icon, &mut on);
            crate::scenario::publish_target(&format!("prefs:built_in:{}", tool.id), switch.rect);
            if switch.backing_on_hover_text(solidcraft_ui_text::tr_by_id(tool.about)).changed() {
                prefs.built_in_tools.insert(tool.id.to_owned(), on);
            }
            if !on {
                ui_kit::text(ui, solidcraft_ui_text::tr_by_id(tool.when_off), ui_kit::Text::Hint(tool.id));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::{Harness, rect_of};

    fn listed(h: &Harness) -> Vec<String> {
        crate::context_menu::items(&h.app, &crate::context_menu::Target::Workspace).into_iter().map(|i| i.id).collect()
    }

    /// A built-in tool has a row in the workspace menu and a switch in Preferences; turned off it is
    /// left, its row goes, and the choice is one of the preferences.
    #[test]
    fn a_built_in_tool_is_a_workspace_that_can_be_turned_off() {
        const ID: &str = "builtin:sums";
        static SUMS: &[Tool] = &[Tool {
            id: ID,
            name: "addins.built_in",
            about: "addins.page_intro",
            tabs: "addins.runs",
            icon: "compute",
            families: &["gear"],
            on_by_default: true,
            when_off: "addins.none_match",
            enter: |app| {
                app.ui.tab = "SURFACE".to_owned();
                Ok(())
            },
            leave: |app| app.ui.tab = "MODEL".to_owned(),
        }];
        crate::i18n::install();
        let mut h = Harness::new();
        h.app.home.open = false;
        h.call("ui.resize", json!({"width": 1600, "height": 1400}));
        crate::prefs::open_at(&mut h.app, crate::prefs::PAGE_BUILT_IN);
        h.frames(3);
        let row = format!("ui.workspace.{ID}");
        assert!(!listed(&h).contains(&row) && rect_of("prefs:built_in:builtin:sums").is_none());
        h.app.built_in_tools.tools = SUMS;
        h.frames(2);
        assert!(listed(&h).contains(&row));
        crate::workspace::enter(&mut h.app, ID).unwrap();
        assert_eq!((crate::workspace::current_workspace(&h.app), h.app.ui.tab.as_str()), (ID, "SURFACE"));
        crate::prefs::reveal_preference(&mut h, "prefs:built_in:builtin:sums");
        h.step(&json!({"click": {"handle": "prefs:built_in:builtin:sums"}})).unwrap();
        h.frames(1);
        assert_eq!((crate::workspace::current_workspace(&h.app), h.app.ui.tab.as_str()), ("design", "MODEL"));
        assert!(!listed(&h).contains(&row));
        assert_eq!(h.app.preferences.built_in_tools.get(ID), Some(&false));
        assert!(crate::workspace::enter(&mut h.app, ID).unwrap_err().ends_with("is turned off. Its switch is in Preferences."));
    }
}
