//! An add-in's workspace in the window, entered from the workspace menu like Design, Drawing or
//! Render. It is drawn at once from the manifest's declaration; the program starts behind it and
//! its commands turn on when it is ready.
use craft_addin_host::craft_channel::workspace::{Workspace, Zone as WireZone};
use serde_json::json;
use solidcraft_engine::panels::{WorkspaceId, Zone};

use crate::SolveApp;

/// The ribbon tab of the window while an add-in's workspace is open: no built-in tab has it.
const TAB: &str = "ADDIN";

pub(crate) struct Active {
    pub addin: String,
    /// `addin:<add-in>/<workspace>`, as [`crate::workspace::enter`] takes it.
    pub id: String,
    pub decl: Workspace,
    /// The window's tab and layout to go back to.
    pub previous: (String, WorkspaceId),
    pub tab: usize,
    /// The group whose buttons are open as a menu, when the ribbon is too narrow to show them.
    pub menu: Option<usize>,
}

pub(crate) fn host_id(addin: &str, ws: &str) -> String {
    format!("addin:{addin}/{ws}")
}

/// The panel layout's id for the workspace: layout ids are flat, bounded and lowercase, so not
/// the host id. Neither part holds a dot.
fn layout_id(addin: &str, ws: &str) -> Result<WorkspaceId, String> {
    WorkspaceId::new(format!("addin.{addin}.{ws}"))
        .or_else(|_| WorkspaceId::new(crate::plugin_workspaces::identity(addin, ws).replacen("plugin.", "addin.", 1)))
        .map_err(|e| e.to_string())
}

pub(crate) fn active(app: &SolveApp) -> bool {
    app.addins.active.is_some()
}

pub(crate) fn active_id(app: &SolveApp) -> Option<&str> {
    app.addins.active.as_ref().map(|a| a.id.as_str()).or_else(|| super::built_in::open(app).map(|tool| tool.id))
}

pub(crate) fn active_addin(app: &SolveApp) -> Option<&str> {
    app.addins.active.as_ref().map(|a| a.addin.as_str())
}

/// The open workspace's name, and the kit icon drawn when the add-in has none of its own.
pub(crate) fn active_label(app: &SolveApp) -> Option<(String, String)> {
    if let Some(tool) = super::built_in::open(app) {
        return Some((solidcraft_ui_text::tr_by_id(tool.name).to_owned(), tool.icon.to_owned()));
    }
    app.addins.active.as_ref().map(|a| (a.decl.name.clone(), crate::plugin_images::GENERIC.to_owned()))
}

pub(crate) fn active_logo(app: &SolveApp) -> Option<egui::TextureId> {
    active_addin(app).and_then(|id| super::logos::logo(app, id))
}

/// The tab its own ribbon shows, by its name.
pub(crate) fn ribbon_tab(app: &SolveApp) -> Option<&str> {
    let active = app.addins.active.as_ref()?;
    active.decl.ribbon.get(active.tab).map(|tab| tab.name.as_str())
}

/// The layout the user came from: the one saved as selected, so SolidCraft never starts in the
/// workspace of an add-in that is not there yet.
pub(crate) fn previous_layout_id(app: &SolveApp) -> Option<&WorkspaceId> {
    app.addins.active.as_ref().map(|a| &a.previous.1).or(app.addins.restore.as_ref())
}

/// The declarations to draw: the running add-in's own answer, else its manifest's.
fn declarations<'a>(app: &'a SolveApp, addin: &str) -> &'a [Workspace] {
    let live = app.addins.running.get(addin).map(|r| r.workspaces.as_slice()).filter(|w| !w.is_empty());
    live.or_else(|| super::usable(&app.addins, addin).and_then(|(d, _)| d.manifest.as_ref()).map(|m| m.workspaces.as_slice())).unwrap_or_default()
}

/// The built-in tools' and the add-ins' workspaces for the workspace menu. Only add-ins that can open are listed. Every
/// row is a large row like Design's: the add-in's icon, the workspace's name, a line saying what
/// it is and its ribbon tabs, so all rows are one height.
pub(crate) fn switcher_items(app: &SolveApp) -> Vec<crate::ui_kit::Item> {
    let mut items = super::built_in::menu_items(app);
    let enabled = crate::plugin_workspaces::switchable(app);
    for d in super::installed(&app.addins) {
        let Some(manifest) = d.manifest.as_ref() else { continue };
        if !app.addins.settings.of(&manifest.id).in_dropdown || super::usable(&app.addins, &manifest.id).is_none() {
            continue;
        }
        for ws in declarations(app, &manifest.id) {
            let id = host_id(&manifest.id, &ws.id);
            let current = active_id(app) == Some(id.as_str());
            let mut item = crate::context_menu::act(&format!("ui.workspace.{id}"), &ws.name, "")
                .with(json!({ "workspace": id }))
                .key(if current { "current" } else { "" })
                .on(enabled);
            item.icon = super::logos::icon_of(app, &manifest.id);
            if !enabled {
                item.tip = Some(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
            }
            item.aliases.push(format!("workspace:menu:{id}"));
            let about = first_sentence(&manifest.description);
            let tabs = ws.ribbon.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(" · ");
            items.push(item.detail(crate::ui_kit::ItemDetail {
                lines: vec![
                    if about.is_empty() { tr!("addins.menu_about", name = &manifest.name) } else { about },
                    if tabs.is_empty() { tr!("addins.menu_version", version = &manifest.version) } else { tabs },
                ],
                badge: current.then(|| tr!("ui.workspace_current").to_string()),
                ramp: None,
            }));
        }
    }
    if app.addins.settings.show_add_more {
        let mut hide = crate::context_menu::act(HIDE_ADD_MORE, tr!("addins.hide_add_more"), "close");
        hide.tip = Some(tr!("addins.hide_add_more_tip").to_owned());
        hide.aliases.push("workspace:menu:hide_add_more".to_owned());
        let mut more = crate::context_menu::act(ADD_MORE, tr!("addins.add_more"), "plus").secondary(hide);
        more.tip = Some(tr!("addins.add_more_tip").to_owned());
        more.aliases.push("workspace:menu:add_more".to_owned());
        items.push(more);
    }
    items
}

const ADD_MORE: &str = "ui.addins.add_more";
const HIDE_ADD_MORE: &str = "ui.addins.hide_add_more";

/// Runs the workspace menu's last entry, or the X on it.
pub(crate) fn run_menu_item(app: &mut SolveApp, id: &str) {
    match id {
        ADD_MORE => crate::prefs::open_at(app, crate::prefs::PAGE_ADDINS),
        HIDE_ADD_MORE => super::settings::hide_add_more(app),
        _ => {}
    }
}

/// A manifest description's first sentence, for a one-line menu row.
fn first_sentence(text: &str) -> String {
    let text = text.trim();
    text.split_once(". ").map_or(text, |(first, _)| first).trim_end_matches('.').to_owned()
}

fn switch_layout(app: &mut SolveApp, workspace: &WorkspaceId) -> Result<(), String> {
    crate::panel_runtime::refresh_production(app).map_err(|e| e.to_string())?;
    app.panel_runtime
        .as_mut()
        .ok_or_else(|| tr!("addins.no_layout").to_owned())?
        .command_batch(&app.session, &[json!({"command":"layout.workspace.select","params":{"workspace":workspace}})])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(crate) fn enter(app: &mut SolveApp, id: &str) -> Result<(), String> {
    if active_id(app) == Some(id) {
        return Ok(());
    }
    if id.starts_with("builtin:") {
        return super::built_in::enter(app, id);
    }
    let (addin, ws) = id.strip_prefix("addin:").and_then(|r| r.split_once('/')).ok_or_else(|| tr!("addins.unknown_workspace", id = id))?;
    if !crate::plugin_workspaces::switchable(app) {
        return Err(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
    }
    if super::usable(&app.addins, addin).is_none() {
        return Err(tr!("addins.unavailable", addin = addin));
    }
    let decl = declarations(app, addin)
        .iter()
        .find(|w| w.id == ws)
        .cloned()
        .ok_or_else(|| tr!("addins.no_such_workspace", addin = addin, workspace = ws))?;
    let target = layout_id(addin, ws)?;
    if let Some(reason) = crate::plugin_workspaces::leave_best_effort(app) {
        app.messages.push(&reason, true, crate::now_ms());
    }
    // From one add-in to another: back to where the first was opened from, then into the second.
    leave(app);
    if app.panel_runtime.is_none() {
        crate::panel_runtime::ensure_production(app).map_err(|e| e.to_string())?;
    }
    let current = app.panel_runtime.as_ref().map(|i| i.runtime().layout().layout().workspace.clone());
    // A layout still waiting to come back is the one to go back to, not the add-in's.
    let layout = app.addins.restore.clone().or(current).ok_or_else(|| tr!("addins.no_layout").to_owned())?;
    let previous = (std::mem::replace(&mut app.ui.tab, TAB.into()), layout);
    app.addins.active = Some(Active { addin: addin.to_owned(), id: id.to_owned(), decl, previous, tab: 0, menu: None });
    if let Err(e) = open_layout(app, &target) {
        if let Some(active) = app.addins.active.take() {
            app.ui.tab = active.previous.0;
        }
        return Err(e);
    }
    app.addins.restore = None;
    app.ui.ribbon_context = None;
    super::entered(app, addin, ws);
    Ok(())
}

/// Shows the open workspace's own panels, where the user left them or else where it docks them.
fn open_layout(app: &mut SolveApp, target: &WorkspaceId) -> Result<(), String> {
    // The panels have their titles and what they say before the layout asks for them.
    super::panels::prepare(app);
    let docked: Vec<(String, Zone)> =
        app.addins.active.iter().flat_map(|a| &a.decl.panels).map(|panel| (panel.module.clone(), zone(panel.zone))).collect();
    let integration = app.panel_runtime.as_mut().ok_or_else(|| tr!("addins.no_layout").to_owned())?;
    integration.register_addin_workspace(target, &docked, &app.addins.bridge).map_err(|e| e.to_string())?;
    switch_layout(app, target)
}

fn zone(zone: WireZone) -> Zone {
    match zone {
        WireZone::Left => Zone::Left,
        WireZone::Right => Zone::Right,
        WireZone::Bottom => Zone::Bottom,
    }
}

/// Leaves the add-in's or built-in tool's workspace whatever happens, so the user can always reach a built-in one.
/// A layout that cannot be switched yet comes back in [`retry_restore`].
pub(crate) fn leave(app: &mut SolveApp) {
    super::built_in::leave(app);
    let Some(active) = app.addins.active.take() else { return };
    let (tab, layout) = active.previous;
    app.ui.tab = tab;
    if let Err(e) = switch_layout(app, &layout) {
        log::warn!("add-in workspace: layout not restored yet: {e}");
        app.addins.restore = Some(layout);
    }
    super::left(app, &active.addin, &active.decl.id);
}

/// Finishes a leave whose layout switch had to wait.
pub(crate) fn retry_restore(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(layout) = app.addins.restore.clone() else { return };
    if switch_layout(app, &layout).is_ok() {
        app.addins.restore = None;
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

/// Where an add-in workspace's tab row publishes its parts (`addin:tab:<name>` for scripts).
const TAB_HANDLES: crate::ribbon::TabHandles<'static> =
    crate::ribbon::TabHandles { tab: "addin:tab:", tab_rect: "addin:tab_rect:", add: "addin:add_tab", action: "addin:tab_action:" };

/// The workspace's ribbon: its tabs in Design's tab row, then the selected tab's groups. A command
/// whose add-in is not ready is shown but off, with the reason on hover. Returns `Some(already
/// shown)` when a tab was clicked, like the built-in ribbon.
pub(crate) fn ribbon(app: &mut SolveApp, ui: &mut egui::Ui, rect: egui::Rect, folded: bool) -> Option<bool> {
    let (decl, mut tab) = app.addins.active.as_ref().map(|a| (a.decl.clone(), a.tab))?;
    let t = solidcraft_theme::Tokens::get();
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("addin-workspace-ribbon").max_rect(rect));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child.visuals_mut().selection.stroke.color = t.accent;
    let mut clicked = None;
    let in_ribbon = !crate::toolbar::search_in_header(app);
    let search_width =
        if in_ribbon { crate::ui_kit::CommandSearch::closed_width(ui.ctx(), crate::keymap::display_for(app, "ui.palette").as_deref()) } else { 0.0 };
    let tabs = crate::ribbon::Tabs {
        tabs: decl
            .ribbon
            .iter()
            .map(|r| crate::ribbon::Tab {
                id: &r.name,
                label: &r.name,
                accent: crate::workspace::tab_accent(&t, TAB),
                contextual: false,
                aliases: &[],
            })
            .collect(),
        active: decl.ribbon.get(tab).map_or("", |r| r.name.as_str()),
        add: None,
        menu_open_from: &|_| false,
        search_width,
        fold_search: ui.ctx().content_rect().width() < crate::small_window::FULL_LAYOUT.x,
        buttons: Vec::new(),
        floating: crate::ui_kit::Container::for_layout(app.ui.layout, crate::ui_kit::Surface::Panel).floating(),
        underline: None,
        handles: TAB_HANDLES,
    };
    let row = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + crate::ribbon::TAB_ROW_HEIGHT));
    let out = crate::ribbon::tabs(&mut child, &tabs, row);
    if in_ribbon {
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("sc_ribbon_search"), out.search));
    }
    for action in out.actions {
        if let crate::ribbon::TabAction::Select { index, already } = action {
            clicked = Some(already);
            tab = index;
            ui.ctx().request_repaint();
        }
    }
    if let Some(a) = app.addins.active.as_mut()
        && a.tab != tab
    {
        (a.tab, a.menu) = (tab, None);
    }
    if !folded && let Some(selected) = decl.ribbon.get(tab) {
        groups(app, &mut child, rect, selected);
    }
    clicked
}

/// One command of a group as a ribbon button.
struct CommandButton {
    id: String,
    command: String,
    title: String,
    icon: String,
}

/// The tab's groups below the tab row, drawn by the shared ribbon row.
fn groups(app: &mut SolveApp, ui: &mut egui::Ui, rect: egui::Rect, tab: &craft_addin_host::craft_channel::workspace::RibbonTab) {
    use crate::ribbon;
    use crate::ui_kit::BackingTooltipExt as _;
    let Some((addin, host, menu)) = app.addins.active.as_ref().map(|a| (a.addin.clone(), a.id.clone(), a.menu)) else { return };
    let waiting = super::waiting_for(app, &addin);
    let t = solidcraft_theme::Tokens::get();
    let labels = crate::toolbar::labels(app);
    let built: Vec<(&str, Vec<CommandButton>)> = tab
        .groups
        .iter()
        .map(|group| {
            let buttons = group
                .commands
                .iter()
                .map(|c| CommandButton {
                    id: format!("addin:{addin}:{}", c.command),
                    command: c.command.clone(),
                    title: c.title.clone(),
                    icon: if c.icon.is_empty() { crate::plugin_images::GENERIC.to_owned() } else { c.icon.clone() },
                })
                .collect();
            (group.name.as_str(), buttons)
        })
        .collect();
    let keys: Vec<String> = (0..built.len()).map(|index| format!("{host}:{}:{index}", tab.name)).collect();
    let open = menu.filter(|group| *group < built.len());
    let row = ribbon::Row {
        groups: built
            .iter()
            .zip(&keys)
            .enumerate()
            .map(|(index, ((name, buttons), key))| ribbon::Group {
                key,
                name,
                label: name,
                tip: name,
                buttons: buttons
                    .iter()
                    .map(|b| ribbon::Button {
                        id: &b.id,
                        run: &b.id,
                        label: &b.title,
                        name: &b.title,
                        icon: &b.icon,
                        size: if labels {
                            ribbon::ButtonSize { width: ribbon::button_width(ui.painter(), &b.title), min_width: ribbon::BUTTON_MIN_WIDTH }
                        } else {
                            ribbon::ButtonSize { width: 40.0, min_width: 40.0 }
                        },
                        planned: false,
                        enabled: waiting.is_none(),
                        pressed: false,
                        exit: false,
                        split: None,
                        app_paints: false,
                        covers: &[],
                    })
                    .collect(),
                cells: Vec::new(),
                commands: buttons.iter().map(|b| b.id.as_str()).collect(),
                icon: Some(crate::plugin_images::GENERIC),
                enabled: true,
                open: open == Some(index),
                running: None,
                more: menu_items(buttons, waiting.as_ref()),
            })
            .collect(),
        labels,
        small_icons: false,
        accent: crate::workspace::tab_accent(&t, TAB),
        exit: false,
        reveal: None,
        more_tip: solidcraft_ui_text::tr_label("More toolbar panels"),
        handles: crate::toolbar::RIBBON_HANDLES,
    };
    let below = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + ribbon::TAB_ROW_HEIGHT), rect.max);
    let out = ribbon::show(ui, &row, below, &mut |_| None);
    for drawn in &out.buttons {
        if let Some(b) = built.get(drawn.group).and_then(|(_, buttons)| buttons.get(drawn.index)) {
            crate::scenario::publish_target(&b.id, drawn.response.rect);
            let _ = drawn.response.clone().backing_on_hover_text(waiting.as_ref().unwrap_or(&b.title));
        }
    }
    let mut picked: Vec<String> = out.menu_picked.iter().map(|item| item.id.clone()).collect();
    let mut menu = menu;
    for action in &out.actions {
        match action {
            ribbon::Action::Run { id, .. } => picked.push(id.clone()),
            ribbon::Action::Section { group } | ribbon::Action::Open { group } => menu = if menu == Some(*group) { None } else { Some(*group) },
            ribbon::Action::Menu { .. } | ribbon::Action::Drop { .. } => {}
        }
    }
    // A group too narrow to show its buttons opens them as a menu under its label.
    if let Some((index, (name, buttons))) = menu.and_then(|index| Some((index, built.get(index)?)))
        && let Some(drawn) = out.groups.iter().find(|drawn| drawn.group == index)
    {
        let popup = ui.scope_id().with(("addin-workspace-group-menu", index));
        let mut items = vec![crate::ui_kit::Item::heading(name)];
        items.extend(menu_items(buttons, waiting.as_ref()));
        let output = crate::ui_kit::Menu::popup(ui.ctx(), popup, crate::ui_kit::MenuAnchor::Rect(drawn.label), &items, open != Some(index));
        picked.extend(output.picked.map(|item| item.id));
        if output.close {
            menu = None;
        }
    }
    let run: Vec<String> =
        picked.iter().filter_map(|id| built.iter().flat_map(|(_, buttons)| buttons).find(|b| b.id == *id)).map(|b| b.command.clone()).collect();
    if let Some(a) = app.addins.active.as_mut() {
        a.menu = menu;
    }
    for command in run {
        super::run_command(app, &addin, &command);
        ui.ctx().request_repaint();
    }
}

fn menu_items(buttons: &[CommandButton], waiting: Option<&String>) -> Vec<crate::ui_kit::Item> {
    buttons.iter().map(|b| crate::ui_kit::Item::action(&b.id, &b.title, &b.icon).off_because(waiting.cloned())).collect()
}
