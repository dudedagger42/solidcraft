//! Tools that ship in SolidCraft but can be turned off: a workspace of their own in the workspace
//! menu, and a switch on Preferences > Add-ins beside the add-ins.
//!
//! A tool is one entry in [`TOOLS`]. [`Settings::built_in`] keeps what the user chose; code of a tool
//! that shows anything outside its workspace asks [`is_on`] first. The section and the menu rows are
//! not there while the list is empty.
use serde_json::json;

use super::settings::Settings;
use crate::SolveApp;
use crate::ui_kit::{self, BackingTooltipExt as _};

/// One tool. `name`, `about`, `tabs` and `when_off` are ids of catalog sentences.
#[allow(dead_code, reason = "nothing makes one while the list is empty")]
pub(super) struct Tool {
    /// `builtin:<name>`: the workspace as [`crate::workspace::enter`] takes it, and the key of its
    /// saved switch.
    pub id: &'static str,
    pub name: &'static str,
    /// The two lines of its row in the workspace menu: what it is for, and its ribbon tabs.
    pub about: &'static str,
    pub tabs: &'static str,
    /// The kit's name of its picture.
    pub icon: &'static str,
    pub on_by_default: bool,
    /// What turning it off leaves behind, shown while it is off: what a design holds of it stays.
    pub when_off: &'static str,
    /// Shows its workspace. The one that was open has been left already. The ribbon goes back to
    /// Design's first tab from a tab SolidCraft does not have.
    pub enter: fn(&mut SolveApp) -> Result<(), String>,
    /// Puts back what `enter` changed; also called when it is turned off while it is open.
    pub leave: fn(&mut SolveApp),
}

const TOOLS: &[Tool] = &[];

/// The list, and the tool whose workspace the window shows.
pub(super) struct BuiltIn {
    pub tools: &'static [Tool],
    open: Option<&'static Tool>,
}

impl Default for BuiltIn {
    fn default() -> Self {
        Self { tools: TOOLS, open: None }
    }
}

/// Whether the user has the tool on.
pub(super) fn is_on(settings: &Settings, tool: &Tool) -> bool {
    settings.built_in.get(tool.id).copied().unwrap_or(tool.on_by_default)
}

/// The tool whose workspace is open.
pub(super) fn open(app: &SolveApp) -> Option<&'static Tool> {
    app.addins.built_in.open
}

pub(super) fn enter(app: &mut SolveApp, id: &str) -> Result<(), String> {
    if open(app).is_some_and(|tool| tool.id == id) {
        return Ok(());
    }
    if !crate::plugin_workspaces::switchable(app) {
        return Err(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
    }
    let tool = app.addins.built_in.tools.iter().find(|tool| tool.id == id).ok_or_else(|| tr!("addins.unknown_workspace", id = id))?;
    if !is_on(&app.addins.settings, tool) {
        return Err(tr!("addins.built_in_is_off", name = solidcraft_ui_text::tr_by_id(tool.name)));
    }
    if let Some(reason) = crate::plugin_workspaces::leave_best_effort(app) {
        app.messages.push(&reason, true, crate::now_ms());
    }
    super::leave(app);
    (tool.enter)(app)?;
    app.addins.built_in.open = Some(tool);
    Ok(())
}

pub(super) fn leave(app: &mut SolveApp) {
    if let Some(tool) = app.addins.built_in.open.take() {
        (tool.leave)(app);
    }
}

/// Leaves a tool that was turned off while its workspace is open.
pub(super) fn leave_if_off(app: &mut SolveApp) {
    if open(app).is_some_and(|tool| !is_on(&app.addins.settings, tool)) {
        leave(app);
    }
}

/// The rows of the tools that are on, as large as Design's.
pub(super) fn menu_items(app: &SolveApp) -> Vec<ui_kit::Item> {
    let enabled = crate::plugin_workspaces::switchable(app);
    let on = app.addins.built_in.tools.iter().filter(|tool| is_on(&app.addins.settings, tool));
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

/// A switch for each tool, with its picture and name.
pub(super) fn section(tools: &[Tool], settings: &mut Settings, ui: &mut egui::Ui) {
    if tools.is_empty() {
        return;
    }
    ui_kit::settings_list_section(ui, "addins_built_in", tr!("addins.built_in"), None, |ui| {
        for tool in tools {
            let mut on = is_on(settings, tool);
            let switch = ui_kit::checkbox_icon(ui, solidcraft_ui_text::tr_by_id(tool.name), tool.icon, &mut on);
            crate::scenario::publish_target(&format!("prefs:built_in:{}", tool.id), switch.rect);
            if switch.backing_on_hover_text(solidcraft_ui_text::tr_by_id(tool.about)).changed() {
                settings.built_in.insert(tool.id.to_owned(), on);
            }
            if !on {
                ui_kit::text(ui, solidcraft_ui_text::tr_by_id(tool.when_off), ui_kit::Text::Hint(tool.id));
            }
        }
    });
}
