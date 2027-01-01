//! PCBCraft in SolidCraft's bar: its views, the File menu, and Save, Undo and Redo.
//!
//! A design's board is a part of the design: Save, Save As, New and Open are the design's while it is in
//! front, and its views stand in the design's own tab. Undo and Redo are the board's. What only the model has,
//! such as an export, waits for the model.
//!
//! A project file in a tab of its own is a document beside the designs: while it is in front, no row or
//! button reaches the design behind it. PCBCraft's bar decides what a row does
//! ([`pcbcraft_app::host::Bar`]), so in a library item's editor Undo is that item's.
use pcbcraft_app::host::{MenuIcon, Row, View, WorkspaceIcon};

use super::{After, ID, TOOL, front, front_mut, in_front, on_design, part, show_alone, shown};
use crate::SolveApp;
use crate::app_bar::TabAction;
use crate::documents::ExtraTab;
use crate::toolbar::FileAction;
use crate::ui_kit::Item;

/// Before the id of a row that is PCBCraft's.
const OURS: &str = "pcbcraft:";
const CLOSE_VIEW: &str = "pcbcraft:close_view";
/// Rows of SolidCraft's about a design's boards.
const UPDATE_MODEL: &str = "pcbcraft:host:update_model";
const OWN_TAB: &str = "pcbcraft:host:own_tab";
const BOARD: &str = "pcbcraft:host:board:";

#[derive(Clone, Copy)]
enum Action {
    Save,
    Undo,
    Redo,
}

/// A button of the bar as PCBCraft offers it now.
pub(crate) struct BarButton {
    pub tip: String,
    pub enabled: bool,
}

fn action(app: &SolveApp, action: Action) -> Option<Row> {
    let of = |row: &&Row| {
        matches!(
            (action, row.icon),
            (Action::Save, Some(MenuIcon::Save)) | (Action::Undo, Some(MenuIcon::Undo)) | (Action::Redo, Some(MenuIcon::Redo))
        )
    };
    front(app)?.bar().actions.iter().find(of).cloned()
}

/// Save, Undo and Redo while the board is in front.
pub(crate) fn buttons(app: &SolveApp) -> Option<[BarButton; 3]> {
    shown(app).then(|| {
        [(Action::Save, "ui.save"), (Action::Undo, "ui.undo"), (Action::Redo, "ui.redo")].map(|(which, name)| match action(app, which) {
            // The design's.
            _ if matches!(which, Action::Save) && !app.pcbcraft.alone => {
                BarButton { tip: format!("{} ({})", app.tr_by_id(name), crate::ui_kit::chord_label("Ctrl+S")), enabled: true }
            }
            Some(row) if row.shortcut.is_empty() => BarButton { tip: row.label, enabled: row.enabled },
            Some(row) => BarButton { tip: format!("{} ({})", row.label, row.shortcut), enabled: row.enabled },
            None => BarButton { tip: app.tr_by_id(name).to_owned(), enabled: false },
        })
    })
}

fn find(rows: &[Row], of: &impl Fn(&Row) -> bool) -> Option<Row> {
    rows.iter().find_map(|row| if of(row) { Some(row.clone()) } else { find(&row.rows, of) })
}

/// What `wanted` is while the board is in front: `None` when it is not about a document,
/// `Some(None)` when it cannot be done there, else PCBCraft's row.
pub(crate) fn file_action(app: &SolveApp, wanted: &FileAction) -> Option<Option<String>> {
    if !in_front(app) {
        return None;
    }
    // The design's own, which keeps the board.
    if !app.pcbcraft.alone {
        match wanted {
            FileAction::Undo | FileAction::Redo if !app.home.open => {}
            FileAction::Save | FileAction::SaveAs | FileAction::SaveAll => return None,
            FileAction::New | FileAction::NewPart | FileAction::NewAssembly | FileAction::NewDrawingFile | FileAction::Open => return None,
            FileAction::OpenRecent(_) | FileAction::ClearRecent => return None,
            FileAction::Settings | FileAction::Shortcuts | FileAction::AgentChat | FileAction::Quit => return None,
            _ => return Some(None),
        }
    }
    // The start page covers the board: what makes or opens a design is that page's.
    if app.home.open {
        match wanted {
            FileAction::Save | FileAction::SaveAs => {}
            FileAction::New | FileAction::NewPart | FileAction::NewAssembly | FileAction::NewDrawingFile | FileAction::Open => return None,
            FileAction::OpenRecent(_) | FileAction::ClearRecent => return None,
            FileAction::Settings | FileAction::Shortcuts | FileAction::AgentChat | FileAction::Quit => return None,
            _ => return Some(None),
        }
    }
    let menus = || front(app).map(|hosted| hosted.bar().menus).unwrap_or_default();
    let row = match wanted {
        FileAction::Save => action(app, Action::Save),
        FileAction::Undo => action(app, Action::Undo),
        FileAction::Redo => action(app, Action::Redo),
        FileAction::SaveAs => save_as_row(app),
        FileAction::New => find(&menus(), &|row: &Row| matches!(row.icon, Some(MenuIcon::New))),
        FileAction::Open => find(&menus(), &|row: &Row| matches!(row.icon, Some(MenuIcon::Open))),
        FileAction::OpenRecent(_)
        | FileAction::ClearRecent
        | FileAction::SaveAll
        | FileAction::Settings
        | FileAction::Shortcuts
        | FileAction::AgentChat
        | FileAction::Quit => return None,
        _ => None,
    };
    Some(row.filter(|row| row.enabled).map(|row| row.id))
}

/// Says why `wanted`, which only a design has, was not done: the board is in front. Menus grey it out, but it can
/// be started without one. What a board has too stays silent, as for a design: nothing to undo or to save.
pub(crate) fn say_why_not(app: &mut SolveApp, wanted: &FileAction) {
    let boards_too =
        matches!(wanted, FileAction::Save | FileAction::SaveAs | FileAction::Undo | FileAction::Redo | FileAction::New | FileAction::Open);
    let waits = app.issue_report.draft.is_some() || app.file_picker_busy() || app.file_load_holds();
    if !boards_too && !waits && file_action(app, wanted) == Some(None) {
        takes(app, Wanted::Design);
    }
}

/// Presses PCBCraft's row `id`, if the board is still in front. The start page over it goes, or nothing would press it.
pub(crate) fn ask(app: &mut SolveApp, id: &str) {
    if in_front(app) {
        app.home.open = false;
        if let Some(hosted) = front_mut(app) {
            hosted.ask(id);
        }
    }
}

/// What [`takes`] is asked about.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    Save,
    SaveAs,
    Close,
    /// What only a design has: an export, Revert.
    Design,
}

/// The gate every save, export and close of the document in front goes through, in the functions that do it, so
/// no way in can miss it. True when a project file is in front, also under the start page: it is done
/// to that then, or refused, and the design behind it is left alone.
///
/// A design's board is saved and closed with the design. Only its part of the model goes first: then the save
/// starts again when that is done. What only the model has is refused.
///
/// What is about a design that is not in front brings it there first ([`super::step_back`]).
pub(crate) fn takes(app: &mut SolveApp, wanted: Wanted) -> bool {
    if app.pcbcraft.resuming {
        return false;
    }
    if part::save_waits(app, wanted) {
        return true;
    }
    if !in_front(app) || (!app.pcbcraft.alone && wanted != Wanted::Design) {
        return false;
    }
    let row = match wanted {
        Wanted::Save => action(app, Action::Save),
        Wanted::SaveAs => save_as_row(app),
        Wanted::Close => {
            begin_close(app);
            return true;
        }
        Wanted::Design => None,
    };
    match row {
        // PCBCraft decides in its next frame whether it can be done: this row may be older than the board.
        Some(row) => ask(app, &row.id),
        None => {
            app.home.open = false;
            let why = match wanted {
                Wanted::Design if app.pcbcraft.alone => tr!("pcbcraft.design_behind"),
                Wanted::Design => tr!("pcbcraft.model_behind"),
                _ => tr!("pcbcraft.nothing_to_save"),
            };
            app.set_status(why.to_owned(), true);
        }
    }
    true
}

/// Whether Save has something to save while a project file is in front; `None`: Save is the design's.
pub(crate) fn saves(app: &SolveApp) -> Option<bool> {
    (in_front(app) && app.pcbcraft.alone).then(|| action(app, Action::Save).is_some())
}

fn save_as_row(app: &SolveApp) -> Option<Row> {
    let menus = front(app)?.bar().menus;
    find(&menus, &|row: &Row| row.id == "file:save_as")
}

/// A command started while the board is in front: its Undo, Redo and Save are the board's, and the
/// design behind it takes none. False for those that are about the window.
pub(crate) fn start(app: &mut SolveApp, id: &str) -> bool {
    if !in_front(app) {
        return false;
    }
    let wanted = match id {
        "file.save" => return takes(app, Wanted::Save),
        "file.save_as" => return takes(app, Wanted::SaveAs),
        // Every design with its board, and the project file.
        "file.save_all" => return false,
        // The start page's own.
        "file.new" if app.home.open => return false,
        "edit.undo" => FileAction::Undo,
        "edit.redo" => FileAction::Redo,
        // About the window, not about a document.
        "ui.palette" | "ui.assistant" | "ui.appBarCustomize" | "ui.appBarReset" => return false,
        id if id.starts_with("ui.workspace.") => return false,
        // The start page shows no message, so it closes here as for its own tiles.
        _ => return takes(app, Wanted::Design),
    };
    wanted.run(app);
    true
}

fn icon(icon: Option<MenuIcon>) -> &'static str {
    match icon {
        Some(MenuIcon::New | MenuIcon::NewBoard) => "new",
        Some(MenuIcon::Open) => "open",
        Some(MenuIcon::Save) => "save",
        Some(MenuIcon::Download) => "export",
        Some(MenuIcon::Close) => "close",
        Some(MenuIcon::Settings) => "settings",
        Some(MenuIcon::Keyboard) => "list",
        Some(MenuIcon::Search) => "zoom",
        _ => "",
    }
}

/// PCBCraft's rows for a board a design keeps: the design saves and closes it.
fn of_a_kept_board(rows: &[Row]) -> Vec<Row> {
    let gone = ["file:save", "file:versions", "file:archive_folder", "file:close_project"];
    let mut rows: Vec<Row> = rows.iter().filter(|row| !gone.contains(&row.id.as_str())).cloned().collect();
    for row in &mut rows {
        match row.id.as_str() {
            "file:project.new" => row.label = tr!("pcbcraft.new_board").to_owned(),
            "file:open" => row.label = tr!("pcbcraft.add_board").to_owned(),
            "file:save_as" => row.label = tr!("pcbcraft.copy_board").to_owned(),
            _ => continue,
        }
        // These keys are the design's.
        row.shortcut.clear();
    }
    rows
}

fn items(rows: &[Row]) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    // SolidCraft's own Quit is under these rows: it asks for every open document.
    for row in rows.iter().filter(|row| !row.id.ends_with(":quit")) {
        if row.is_separator() {
            if out.last().is_some_and(|last| !last.is_sep()) {
                out.push(Item::sep());
            }
            continue;
        }
        let id = format!("{OURS}{}", row.id);
        // These two are also SolidCraft's names for its own.
        let label = match row.id.as_str() {
            "file:preferences" => format!("{}…", tr!("pcbcraft.preferences")),
            "file:keyboard_shortcuts" => format!("{}…", tr!("pcbcraft.shortcuts")),
            _ => row.label.clone(),
        };
        let item = if row.rows.is_empty() {
            Item::action(&id, &label, icon(row.icon)).key(&row.shortcut)
        } else {
            Item::submenu(&id, &label, icon(row.icon), items(&row.rows))
        };
        let item = item.on_if(row.enabled);
        out.push(if row.checked.is_some() { item.checked(row.checked == Some(true)) } else { item });
    }
    while out.last().is_some_and(Item::is_sep) {
        out.pop();
    }
    out
}

/// The File menu while the board is in front; `None` for the design's.
pub(crate) fn file_rows(app: &SolveApp) -> Option<Vec<Item>> {
    if !shown(app) {
        return None;
    }
    if !app.pcbcraft.alone {
        return Some(rows_over_a_design(app));
    }
    let menus = front(app).map(|hosted| hosted.bar().menus).unwrap_or_default();
    let (mut rows, mut others) = (Vec::new(), Vec::new());
    for (at, menu) in menus.iter().enumerate() {
        if at == 0 {
            rows = items(&menu.rows);
        } else {
            others.push(Item::submenu(&format!("{OURS}{}", menu.id), &menu.label, "", items(&menu.rows)));
        }
    }
    for part in [others, vec![save_all_row(app)], vec![Item::action("settings", &format!("{}…", tr!("pcbcraft.host_preferences")), "settings")]] {
        if !rows.is_empty() && !part.is_empty() {
            rows.push(Item::sep());
        }
        rows.extend(part);
    }
    rows.push(Item::sep());
    rows.push(Item::action("quit", tr!(app, "ui.quit"), "close"));
    Some(rows)
}

fn save_all_row(app: &SolveApp) -> Item {
    let key = crate::keymap::effective(app, "file.save_all").unwrap_or_default();
    Item::action("save_all", tr!(app, "cmd.file.save_all"), "save").key(&crate::ui_kit::chord_label(&key))
}

/// The File menu over a design's board: the design's file first, then the board.
fn rows_over_a_design(app: &SolveApp) -> Vec<Item> {
    let row = |id: &str, label: &str, key: &str, icon: &str| Item::action(id, label, icon).key(&crate::ui_kit::chord_label(key));
    let save_as = crate::keymap::effective(app, "file.save_as").unwrap_or_default();
    let mut rows = vec![
        row("new", tr!(app, "ui.new_design"), "Ctrl+N", "new"),
        row("open", &format!("{}…", tr!(app, "ui.open")), "Ctrl+O", "open"),
        Item::sep(),
        row("save", tr!(app, "ui.save"), "Ctrl+S", "save"),
        row("save_as", &format!("{}…", tr!(app, "ui.save_as")), &save_as, "save"),
        save_all_row(app),
        Item::sep(),
    ];
    let menus = front(app).map(|hosted| hosted.bar().menus).unwrap_or_default();
    for (at, menu) in menus.iter().enumerate() {
        if at > 0 {
            rows.push(Item::submenu(&format!("{OURS}{}", menu.id), &menu.label, "", items(&menu.rows)));
            continue;
        }
        let mut board = Vec::new();
        if let Some(kept) = app.pcbcraft.boards.get(&app.session.uid).filter(|kept| kept.entries().len() > 1) {
            let now = kept.slot();
            let row = |entry: &super::board::Entry| Item::action(&format!("{BOARD}{}", entry.slot), &entry.name, "").checked(now == Some(entry.slot));
            board.push(Item::submenu("pcbcraft:host:boards", tr!("pcbcraft.boards"), "", kept.entries().iter().map(row).collect()));
        }
        board.push(Item::action(UPDATE_MODEL, tr!("pcbcraft.update_model"), ""));
        board.push(Item::sep());
        board.extend(items(&of_a_kept_board(&menu.rows)));
        board.push(Item::sep());
        board.push(Item::action(OWN_TAB, tr!("pcbcraft.own_tab"), ""));
        rows.push(Item::submenu("pcbcraft:host:menu", tr!("pcbcraft.board"), "", board));
    }
    rows.push(Item::sep());
    rows.push(Item::action("settings", &format!("{}…", tr!("pcbcraft.host_preferences")), "settings"));
    rows.push(Item::sep());
    rows.push(Item::action("quit", tr!(app, "ui.quit"), "close"));
    rows
}

/// Opens PCBCraft in a tab of its own, for a project file that is no part of a design.
pub(super) fn open_own_tab(app: &mut SolveApp) -> Result<(), String> {
    app.home.open = false;
    show_alone(app, false)
}

/// Shows another board of the shown design.
pub(super) fn show_board(app: &mut SolveApp, slot: u32) -> Result<(), String> {
    let board = app.pcbcraft.boards.get_mut(&app.session.uid).ok_or("no board is open")?;
    if board.has_work() {
        return Err(tr!("pcbcraft.library_open").to_owned());
    }
    board.switch(&mut app.session, slot)
}

fn run_host_row(app: &mut SolveApp, id: &str) {
    let done = match id {
        UPDATE_MODEL => {
            part::ask(app, None, None);
            Ok(())
        }
        OWN_TAB => open_own_tab(app),
        id => id.strip_prefix(BOARD).and_then(|slot| slot.parse().ok()).map_or(Ok(()), |slot| show_board(app, slot)),
    };
    if let Err(why) = done {
        app.set_status(why, true);
    }
}

/// Runs a File row while the board is in front, or one of PCBCraft's. False: it is the window's own.
pub(crate) fn run_file_row(app: &mut SolveApp, id: &str) -> bool {
    if id.starts_with("pcbcraft:host:") {
        if on_design(app) {
            run_host_row(app, id);
        }
        return true;
    }
    if let Some(id) = id.strip_prefix(OURS) {
        if shown(app) {
            ask(app, id);
        }
        return true;
    }
    let windows_own = matches!(id, "settings" | "shortcuts" | "quit" | "clear_recent" | "plugins.preferences" | "ui.appBarCustomize" | "install");
    // Those that map to a row of the board go through `FileAction`.
    let mapped = matches!(id, "new" | "open" | "save" | "save_as" | "save_all");
    shown(app) && !windows_own && !mapped && !id.starts_with("recent:")
}

/// The tab of a project file, last in the strip; `None` while none was opened.
pub(crate) fn tab(app: &SolveApp) -> Option<ExtraTab> {
    let hosted = app.pcbcraft.hosted.as_ref().filter(|_| !app.view_windows.is_child())?;
    Some(tab_of(app, hosted, shown(app) && app.pcbcraft.alone))
}

/// The board over the shown design: its views are the ones in the design's own tab.
pub(crate) fn over(app: &SolveApp) -> Option<ExtraTab> {
    on_design(app).then(|| front(app).map(|hosted| tab_of(app, hosted, true))).flatten()
}

fn tab_of(app: &SolveApp, hosted: &pcbcraft_app::host::Hosted, in_front: bool) -> ExtraTab {
    let bar = hosted.bar();
    let glyph = |icon| match icon {
        WorkspaceIcon::Schematic | WorkspaceIcon::Library => "sheet",
        WorkspaceIcon::Render => "render",
        WorkspaceIcon::Simulate => "animation",
        WorkspaceIcon::Layout | WorkspaceIcon::Factory => "tiles",
    };
    let mut plus = items(&bar.add);
    if !bar.layout.is_empty() {
        plus.push(Item::sep());
        plus.push(Item::submenu("pcbcraft:layout", tr!("pcbcraft.view_layout"), "", items(&bar.layout)));
    }
    let name = bar.title.as_ref().map_or_else(|| solidcraft_ui_text::tr_by_id(TOOL.name).to_owned(), |(name, _)| name.clone());
    ExtraTab {
        place: format!("{} · {name}", solidcraft_ui_text::tr_by_id(TOOL.name)),
        name,
        dirty: hosted.unsaved(),
        front: in_front,
        collapsed: app.pcbcraft.collapsed,
        logo: crate::built_in_tools::tool_logo(app, ID),
        views: bar.views.iter().map(|view| (view.title.clone(), glyph(view.icon), view.active)).collect(),
        plus,
        view_menu: vec![Item::action(CLOSE_VIEW, solidcraft_ui_text::tr_label("Close view"), "close")],
    }
}

/// Shows the project file in its tab, over the start page too.
fn bring_to_front(app: &mut SolveApp) -> bool {
    app.home.open = false;
    if let Err(why) = show_alone(app, false) {
        app.set_status(why, true);
    }
    shown(app) && app.pcbcraft.alone
}

/// Takes what was asked of the board's tab, which has place `n`, and, while it is in front, of its views.
/// The rest is about the designs.
pub(crate) fn take_tab_actions(app: &mut SolveApp, actions: Vec<TabAction>, n: usize) -> Vec<TabAction> {
    if app.view_windows.is_child() {
        return actions;
    }
    let over_design = on_design(app).then_some(app.docs.active);
    if app.pcbcraft.hosted.is_none() {
        return views_only(app, actions, over_design);
    }
    let front = shown(app) && app.pcbcraft.alone;
    let idle = !app.file_load_holds();
    let mut rest = Vec::new();
    for action in actions {
        match action {
            TabAction::Select(i) if i == n => {
                if idle {
                    bring_to_front(app);
                }
            }
            TabAction::Close(i) if i == n => begin_close(app),
            TabAction::Menu { tab, id } if tab == n => match id.as_str() {
                "ui.saveTab" | "ui.saveTabAs" => {
                    let wanted = if id == "ui.saveTab" { FileAction::Save } else { FileAction::SaveAs };
                    if idle && bring_to_front(app) {
                        wanted.run(app);
                    }
                }
                "ui.closeTab" => begin_close(app),
                "ui.closeOtherTabs" => rest.push(TabAction::Menu { tab, id }),
                "ui.closeAllTabs" => {
                    app.pcbcraft.closing_after = idle.then_some(After::All);
                    rest.push(TabAction::Menu { tab, id });
                }
                _ => {
                    // The start page shows no message.
                    app.home.open = false;
                    app.set_status(tr!("pcbcraft.not_for_boards").to_owned(), true);
                }
            },
            // The board goes with the others.
            TabAction::Menu { tab, id } if matches!(id.as_str(), "ui.closeOtherTabs" | "ui.closeAllTabs") => {
                let after = if id == "ui.closeAllTabs" { After::All } else { After::Others };
                app.pcbcraft.closing_after = idle.then_some(after);
                rest.push(TabAction::Menu { tab, id });
            }
            TabAction::Reorder { from, to } if from == n || to == n => {}
            TabAction::StartRename { tab, .. } | TabAction::TearOff(tab) if tab == n => {}
            action if front => {
                if let Some(action) = view_action(app, action) {
                    rest.push(action);
                }
            }
            action => rest.push(action),
        }
    }
    views_only(app, rest, over_design)
}

/// While a design's board is in front, the views in the tab of the design at `tab` are the board's.
fn views_only(app: &mut SolveApp, actions: Vec<TabAction>, tab: Option<usize>) -> Vec<TabAction> {
    let Some(tab) = tab.filter(|_| on_design(app)) else { return actions };
    // The design's own tab is the one in front already.
    let others = actions.into_iter().filter(|action| !matches!(action, TabAction::Select(at) if *at == tab));
    others.filter_map(|action| view_action(app, action)).collect()
}

/// One about the views, which are the board's while it is in front.
fn view_action(app: &mut SolveApp, action: TabAction) -> Option<TabAction> {
    let bar = front(app)?.bar();
    let focus = |view: usize| bar.views.get(view).map(|view: &View| view.focus.clone());
    let close = |view: usize| bar.views.get(view).and_then(|view: &View| view.close.clone());
    let id = match action {
        TabAction::SelectView(view) => focus(view),
        TabAction::CloseView(view) => close(view),
        TabAction::ViewMenu { view, id } if id == CLOSE_VIEW => close(view),
        TabAction::PlusMenu { id } | TabAction::SwitcherMenu { id } => id.strip_prefix(OURS).map(str::to_owned),
        TabAction::NewView => bar.add.iter().find(|row| row.enabled && !row.is_separator()).map(|row| row.id.clone()),
        TabAction::CollapseViews(collapsed) => {
            app.pcbcraft.collapsed = collapsed;
            None
        }
        TabAction::ViewMenu { .. }
        | TabAction::LayoutMenu { .. }
        | TabAction::ReturnView(_)
        | TabAction::ReorderView { .. }
        | TabAction::LiftView { .. }
        | TabAction::DockView { .. }
        | TabAction::ViewRenameDone { .. }
        | TabAction::ViewRenameCancelled => None,
        // About the tabs or the window.
        other => return Some(other),
    };
    if let Some(id) = id {
        ask(app, &id);
    }
    None
}

/// Closes the board's tab once PCBCraft agrees ([`super::tick`]).
fn begin_close(app: &mut SolveApp) {
    if !app.file_load_holds() && bring_to_front(app) {
        app.pcbcraft.closing = true;
    }
}
