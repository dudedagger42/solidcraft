//! What a tool's workspace shows in place of SolidCraft's own: its ribbon and the panel at the
//! browser's place. SolidCraft's modelling tabs and history are away while it is open.
use crate::ui_kit::BackingTooltipExt as _;
use crate::{SolveApp, ribbon, ui_kit};

/// A tool's own ribbon and panel.
#[cfg_attr(not(feature = "fieldcraft"), allow(dead_code, reason = "for the tools, which a build may have none of"))]
pub(crate) struct Window {
    /// The ribbon as it is now.
    pub tabs: fn(&SolveApp) -> Vec<Tab>,
    /// The button with this id was pressed.
    pub press: fn(&mut SolveApp, &str, &egui::Context),
    /// Draws the panel. It scrolls on its own.
    pub panel: fn(&mut SolveApp, &mut egui::Ui),
}

#[cfg_attr(not(feature = "fieldcraft"), allow(dead_code, reason = "for the tools, which a build may have none of"))]
pub(crate) struct Tab {
    pub name: String,
    pub groups: Vec<Group>,
}

#[cfg_attr(not(feature = "fieldcraft"), allow(dead_code, reason = "for the tools, which a build may have none of"))]
pub(crate) struct Group {
    pub name: String,
    pub buttons: Vec<Button>,
}

#[cfg_attr(not(feature = "fieldcraft"), allow(dead_code, reason = "for the tools, which a build may have none of"))]
pub(crate) struct Button {
    /// Also its handle for scripts and tests: starts with the tool's name.
    pub id: String,
    pub label: String,
    /// The kit's name of its picture.
    pub icon: &'static str,
    pub tip: String,
    pub pressed: bool,
    /// Why it cannot be pressed now.
    pub off: Option<String>,
}

/// The tab shown and the group whose buttons are open as a menu, when the ribbon is too narrow.
#[derive(Default)]
pub(super) struct Shown {
    tab: usize,
    menu: Option<usize>,
}

/// The open tool's own window, if it has one.
pub(crate) fn window(app: &SolveApp) -> Option<&'static Window> {
    super::open(app)?.window
}

pub(crate) fn show_tab(app: &mut SolveApp, tab: usize) {
    app.built_in_tools.shown = Shown { tab, menu: None };
}

/// The panel at the browser's place.
pub(crate) fn panel(app: &mut SolveApp, ui: &mut egui::Ui, window: &Window) {
    let top = ui.cursor().top();
    let out = egui::ScrollArea::vertical()
        .id_salt("built-in-tool-panel")
        .min_scrolled_height(0.0)
        .max_height(ui.available_height())
        .show(ui, |ui| (window.panel)(app, ui));
    crate::panel_runtime::report_content_extent(ui, top, out.content_size.y, false);
}

const TAB_HANDLES: ribbon::TabHandles<'static> =
    ribbon::TabHandles { tab: "tool:tab:", tab_rect: "tool:tab_rect:", add: "tool:add_tab", action: "tool:tab_action:" };
/// The design's first tab: a tool's tabs have its colours.
const ACCENT: &str = "MODEL";

/// The tool's ribbon: its tabs in Design's tab row, then the selected tab's groups. Returns
/// `Some(already shown)` when a tab was clicked, like the design's.
pub(crate) fn ribbon(app: &mut SolveApp, ui: &mut egui::Ui, rect: egui::Rect, folded: bool, window: &Window) -> Option<bool> {
    let tabs = (window.tabs)(app);
    let t = solidcraft_theme::Tokens::get();
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("built-in-tool-ribbon").max_rect(rect));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child.visuals_mut().selection.stroke.color = t.accent;
    let in_ribbon = !crate::toolbar::search_in_header(app);
    let search_width =
        if in_ribbon { ui_kit::CommandSearch::closed_width(ui.ctx(), crate::keymap::display_for(app, "ui.palette").as_deref()) } else { 0.0 };
    let shown = app.built_in_tools.shown.tab.min(tabs.len().saturating_sub(1));
    let row = ribbon::Tabs {
        tabs: tabs
            .iter()
            .map(|tab| ribbon::Tab {
                id: &tab.name,
                label: &tab.name,
                accent: crate::workspace::tab_accent(&t, ACCENT),
                contextual: false,
                aliases: &[],
            })
            .collect(),
        active: tabs.get(shown).map_or("", |tab| tab.name.as_str()),
        add: None,
        menu_open_from: &|_| false,
        search_width,
        fold_search: ui.ctx().content_rect().width() < crate::small_window::FULL_LAYOUT.x,
        buttons: Vec::new(),
        floating: ui_kit::Container::for_layout(app.ui.layout, ui_kit::Surface::Panel).floating(),
        underline: None,
        handles: TAB_HANDLES,
    };
    let at = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + ribbon::TAB_ROW_HEIGHT));
    let out = ribbon::tabs(&mut child, &row, at);
    if in_ribbon {
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("sc_ribbon_search"), out.search));
    }
    let mut clicked = None;
    for action in out.actions {
        if let ribbon::TabAction::Select { index, already } = action {
            clicked = Some(already);
            if !already {
                show_tab(app, index);
            }
            ui.ctx().request_repaint();
        }
    }
    if !folded && let Some(tab) = tabs.get(app.built_in_tools.shown.tab.min(tabs.len().saturating_sub(1))) {
        groups(app, &mut child, rect, tab, window);
    }
    clicked
}

fn groups(app: &mut SolveApp, ui: &mut egui::Ui, rect: egui::Rect, tab: &Tab, window: &Window) {
    let t = solidcraft_theme::Tokens::get();
    let labels = crate::toolbar::labels(app);
    let keys: Vec<String> = (0..tab.groups.len()).map(|index| format!("tool:{}:{index}", tab.name)).collect();
    let mut menu = app.built_in_tools.shown.menu.filter(|group| *group < tab.groups.len());
    let was = menu;
    let row = ribbon::Row {
        groups: tab
            .groups
            .iter()
            .zip(&keys)
            .enumerate()
            .map(|(index, (group, key))| ribbon::Group {
                key,
                name: &group.name,
                label: &group.name,
                tip: &group.name,
                buttons: group.buttons.iter().map(|b| button(ui, b, labels)).collect(),
                cells: Vec::new(),
                commands: group.buttons.iter().map(|b| b.id.as_str()).collect(),
                icon: group.buttons.first().map(|b| b.icon),
                enabled: true,
                open: menu == Some(index),
                running: None,
                more: menu_items(&group.buttons),
            })
            .collect(),
        labels,
        small_icons: false,
        accent: crate::workspace::tab_accent(&t, ACCENT),
        exit: false,
        reveal: None,
        more_tip: solidcraft_ui_text::tr_label("More toolbar panels"),
        handles: crate::toolbar::RIBBON_HANDLES,
    };
    let below = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + ribbon::TAB_ROW_HEIGHT), rect.max);
    let out = ribbon::show(ui, &row, below, &mut |_| None);
    for drawn in &out.buttons {
        if let Some(b) = tab.groups.get(drawn.group).and_then(|group| group.buttons.get(drawn.index)) {
            crate::scenario::publish_target(&b.id, drawn.response.rect);
            let _ = drawn.response.clone().backing_on_hover_text(b.off.as_ref().unwrap_or(&b.tip));
        }
    }
    let mut picked: Vec<String> = out.menu_picked.iter().map(|item| item.id.clone()).collect();
    for action in &out.actions {
        match action {
            ribbon::Action::Run { id, .. } => picked.push(id.clone()),
            ribbon::Action::Section { group } | ribbon::Action::Open { group } => menu = if menu == Some(*group) { None } else { Some(*group) },
            ribbon::Action::Menu { .. } | ribbon::Action::Drop { .. } => {}
        }
    }
    // A group too narrow to show its buttons opens them as a menu under its label.
    if let Some((index, group)) = menu.and_then(|index| Some((index, tab.groups.get(index)?)))
        && let Some(drawn) = out.groups.iter().find(|drawn| drawn.group == index)
    {
        let popup = ui.scope_id().with(("built-in-tool-group-menu", index));
        let mut items = vec![ui_kit::Item::heading(&group.name)];
        items.extend(menu_items(&group.buttons));
        let output = ui_kit::Menu::popup(ui.ctx(), popup, ui_kit::MenuAnchor::Rect(drawn.label), &items, was != Some(index));
        picked.extend(output.picked.map(|item| item.id));
        if output.close {
            menu = None;
        }
    }
    app.built_in_tools.shown.menu = menu;
    let on = |id: &String| tab.groups.iter().flat_map(|group| &group.buttons).any(|b| b.id == *id && b.off.is_none());
    for id in picked.iter().filter(|id| on(id)) {
        (window.press)(app, id, ui.ctx());
        ui.ctx().request_repaint();
    }
}

fn button<'a>(ui: &egui::Ui, b: &'a Button, labels: bool) -> ribbon::Button<'a> {
    ribbon::Button {
        id: &b.id,
        run: &b.id,
        label: &b.label,
        name: &b.label,
        icon: b.icon,
        size: if labels {
            ribbon::ButtonSize { width: ribbon::button_width(ui.painter(), &b.label), min_width: ribbon::BUTTON_MIN_WIDTH }
        } else {
            ribbon::ButtonSize { width: 40.0, min_width: 40.0 }
        },
        planned: false,
        enabled: b.off.is_none(),
        pressed: b.pressed,
        exit: false,
        split: None,
        app_paints: false,
        covers: &[],
    }
}

fn menu_items(buttons: &[Button]) -> Vec<ui_kit::Item> {
    buttons.iter().map(|b| ui_kit::Item::action(&b.id, &b.label, b.icon).off_because(b.off.clone())).collect()
}
