//! PCBCraft's own interface as a workspace (feature `pcbcraft`, desktop only).
//!
//! PCBCraft is a library here: its whole interface runs in an egui context of its own and is drawn in
//! the window below the app bar ([`Hosted`]), so its dialogs, shortcuts and undo are its own. Its title
//! bar is not drawn: SolidCraft's shows what it offers ([`bar`]), for the tab in front. No
//! PCBCraft app is needed.
//!
//! PCB Workspace shows the board of the shown design: it is kept in the design ([`board`]), saved and closed
//! with it, and its finished form is a component of the model ([`part`]). A PCBCraft project file can be
//! opened as well, by choice, in a tab of its own.
use pcbcraft_app::host::{HostHelp, HostLook, Hosted, Shared, Storage, Tile, kept::HostAsk};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::SolveApp;
use crate::built_in_tools::{Place, Tool};
use crate::toolbar::FileAction;
use crate::ui_kit::{Container, LayoutMode, Surface, app_bar};

mod agent;
mod bar;
mod board;
mod part;
pub(crate) use bar::{Wanted, ask, buttons, file_action, file_rows, over, run_file_row, saves, say_why_not, start, tab, take_tab_actions, takes};
use board::Board;

pub(crate) const ID: &str = "builtin:pcbcraft";

pub(crate) const TOOL: Tool = Tool {
    id: ID,
    name: "pcbcraft.name",
    about: "pcbcraft.about",
    tabs: "pcbcraft.tabs",
    icon: "compute",
    logo: Some(include_bytes!("pcbcraft/logo.png")),
    place: Place::AddIn,
    families: &["pcbcraft"],
    commands: agent::COMMANDS,
    on_by_default: true,
    when_off: "pcbcraft.when_off",
    window: None,
    enter,
    leave: left,
};

/// Shows the board of the shown design, or, for [`show_alone`], the project file in its own tab.
fn enter(app: &mut SolveApp) -> Result<(), String> {
    let alone = std::mem::take(&mut app.pcbcraft.enter_alone);
    if alone {
        app.pcbcraft.start();
    } else {
        open_board(app)?;
    }
    app.pcbcraft.alone = alone;
    app.pcbcraft.design = app.session.uid;
    Ok(())
}

/// PCB Workspace was left: the board is written into its design, and its part of the model follows it.
fn left(app: &mut SolveApp) {
    if app.pcbcraft.alone {
        app.pcbcraft.save();
        return;
    }
    let State { boards, settings, design, .. } = &mut app.pcbcraft;
    if let Some(board) = boards.get_mut(design) {
        board.save_settings(settings);
        settings.write();
    }
    if flush(app) && app.session.uid == app.pcbcraft.design {
        part::follow(app, None);
    }
}

/// The editor on the shown design's board, started when it is needed first.
fn open_board(app: &mut SolveApp) -> Result<&mut Board, String> {
    // The rebuilt design takes this one's place: what is drawn until then would go with it.
    if app.session.provisional {
        return Err(tr!("pcbcraft.rebuilding").to_owned());
    }
    app.pcbcraft.ready();
    let State { boards, settings, .. } = &mut app.pcbcraft;
    match boards.entry(app.session.uid) {
        std::collections::btree_map::Entry::Occupied(board) => Ok(board.into_mut()),
        std::collections::btree_map::Entry::Vacant(place) => Ok(place.insert(Board::open(&app.session, settings)?)),
    }
}

/// The open design `uid`.
fn design(app: &mut SolveApp, uid: u64) -> Option<&mut solidcraft_engine::Session> {
    if app.session.uid == uid {
        return Some(&mut app.session);
    }
    app.docs.background_mut().map(|slot| &mut slot.session).find(|session| session.uid == uid)
}

/// Writes every board into its design, now: before a save, a copy or an agent's command reads the design.
/// False when one could not be written; the status line says why.
pub(crate) fn flush(app: &mut SolveApp) -> bool {
    flush_those(app, |_| true)
}

/// [`flush`] for the shown design alone: a board of another one does not keep it from being saved.
pub(crate) fn flush_shown(app: &mut SolveApp) -> bool {
    let shown = app.session.uid;
    flush_those(app, |uid| uid == shown)
}

fn flush_those(app: &mut SolveApp, which: impl Fn(u64) -> bool) -> bool {
    let mut boards = std::mem::take(&mut app.pcbcraft.boards);
    let mut failed = None;
    for (uid, board) in boards.iter_mut().filter(|(uid, _)| which(**uid)) {
        if let Some(Err(why)) = design(app, *uid).map(|session| board.flush(session)) {
            failed = Some(why);
        }
    }
    app.pcbcraft.boards = boards;
    if let Some(why) = &failed {
        app.set_status(tr!("pcbcraft.not_kept", error = why), true);
    }
    failed.is_none()
}

/// Whether PCBCraft keeps design `uid` from closing: a library item open beside its board is not in the
/// design, and its changes are not saved. The status line says so.
pub(crate) fn keeps_open(app: &mut SolveApp, uid: u64) -> bool {
    let keeps = app.pcbcraft.boards.get(&uid).is_some_and(Board::has_work);
    if keeps {
        app.home.open = false;
        app.set_status(tr!("pcbcraft.library_open"), true);
    }
    keeps
}

/// Both workspace buttons while PCBCraft is shown: SolidCraft's and, beside it, PCBCraft's.
const BUTTON: f32 = 104.0;

/// The designs whose tabs close before the board's.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    /// All but one, which keeps its changes.
    Others,
    All,
}

#[derive(Default)]
pub(crate) struct State {
    /// The boards of open designs, each by its design. One is here once its editor was needed.
    boards: BTreeMap<u64, Board>,
    /// A project file in a tab of its own.
    hosted: Option<Box<Hosted>>,
    /// PCBCraft shows that one, and not the design's board; while it is not shown, which it showed last.
    alone: bool,
    /// [`enter`] is to show that one.
    enter_alone: bool,
    /// Read from its file, once.
    settings: Settings,
    read: bool,
    /// PCBCraft can ask this window for a frame.
    woken: bool,
    /// Its tab is being closed: PCBCraft may still ask about its changes.
    closing: bool,
    /// It closes after the designs that close with it, if nobody cancels that.
    closing_after: Option<After>,
    /// Its question about changes has been brought to the front.
    asked: bool,
    /// Where SolidCraft's status message lies over the board.
    notice: Option<egui::Rect>,
    /// The design shown when the board came to the front.
    design: u64,
    /// The views in its tab are folded.
    collapsed: bool,
    /// Looks once for work an earlier run left unsaved in a project file.
    left_over: Option<std::sync::mpsc::Receiver<bool>>,
    /// A save that waited for the part of a board starts now: it is the design's, whatever is in front.
    resuming: bool,
    looked: bool,
}

impl State {
    fn ready(&mut self) {
        if !std::mem::replace(&mut self.read, true) {
            self.settings = Settings::read();
            pcbcraft_app::host::keep_files_in(own_folder());
        }
    }

    fn start(&mut self) {
        self.ready();
        if self.hosted.is_none() {
            self.hosted = Some(Box::new(Hosted::new(Some(&self.settings), None)));
            self.woken = false;
            self.closing = false;
            self.closing_after = None;
        }
    }

    fn save(&mut self) {
        if let Some(hosted) = &mut self.hosted {
            hosted.save(&mut self.settings);
            self.settings.write();
        }
    }
}

/// Where the board keeps recovery, history and cache: beside SolidCraft's settings, never with an installed
/// PCBCraft. Tests, and a SolidCraft without a settings folder, use a temporary one.
fn own_folder() -> PathBuf {
    let settings = if cfg!(test) { None } else { solidcraft_engine::plugin::user_storage::settings_dir() };
    settings.map_or_else(|| std::env::temp_dir().join("solidcraft-pcbcraft"), |dir| dir.join("pcbcraft"))
}

/// PCBCraft's own settings: `pcbcraft.json` beside SolidCraft's, never the PCBCraft app's file.
#[derive(Clone, Default)]
struct Settings(BTreeMap<String, String>);

impl Settings {
    /// Tests never read the settings of who runs them.
    fn path() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        solidcraft_engine::plugin::user_storage::settings_dir().map(|dir| dir.join("pcbcraft.json"))
    }

    fn read() -> Self {
        let Some(path) = Self::path() else { return Self::default() };
        let values: Result<_, String> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        };
        Self(values.unwrap_or_else(|e| {
            // Kept under another name: the next save would write over it.
            let kept = path.with_extension("json.unreadable");
            let moved =
                std::fs::rename(&path, &kept).map_or_else(|e| format!("it could not be kept: {e}"), |()| format!("kept as {}", kept.display()));
            log::warn!("PCBCraft starts with its default settings: {} was not read: {e}; {moved}", path.display());
            BTreeMap::new()
        }))
    }

    fn write(&self) {
        let Some(path) = Self::path() else { return };
        let written = serde_json::to_vec_pretty(&self.0).map_err(std::io::Error::other).and_then(|bytes| {
            path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            // Beside it first, so a crash never leaves half a file.
            let part = path.with_extension("json.part");
            std::fs::write(&part, bytes)?;
            std::fs::rename(part, &path)
        });
        if let Err(e) = written {
            log::warn!("PCBCraft's settings were not saved to {}: {e}", path.display());
        }
    }
}

impl Storage for Settings {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {
        self.write();
    }
}

/// Whether the board is the document in front, also while the start page covers it.
pub(crate) fn in_front(app: &SolveApp) -> bool {
    !app.view_windows.is_child() && crate::built_in_tools::open(app).is_some_and(|tool| tool.id == ID)
}

/// Whether the main window shows PCBCraft. Its keys and dropped files are PCBCraft's then.
pub(crate) fn shown(app: &SolveApp) -> bool {
    !app.home.open && in_front(app)
}

/// Whether the window shows the board of the shown design.
pub(crate) fn on_design(app: &SolveApp) -> bool {
    shown(app) && !app.pcbcraft.alone
}

/// The interface in front, or the one that was last.
fn front(app: &SolveApp) -> Option<&Hosted> {
    if app.pcbcraft.alone { app.pcbcraft.hosted.as_deref() } else { Some(&*app.pcbcraft.boards.get(&app.session.uid)?.hosted) }
}

fn front_mut(app: &mut SolveApp) -> Option<&mut Hosted> {
    let State { boards, hosted, alone, .. } = &mut app.pcbcraft;
    if *alone { hosted.as_deref_mut() } else { Some(&mut *boards.get_mut(&app.session.uid)?.hosted) }
}

/// Whether PCBCraft has to stay on screen, though it is turned off: it asks about its changes.
pub(crate) fn asking(app: &SolveApp) -> bool {
    app.pcbcraft.hosted.is_some() && (app.pcbcraft.closing || app.docs.save_prompt_busy())
}

/// Whether a question about the design waits, which is drawn with the design.
fn design_asks(app: &SolveApp) -> bool {
    app.docs.asks_about_design() || app.disk_prompt || app.tree.capture_prompt.is_some()
}

/// The hosted interface, for tests.
pub fn hosted(app: &mut SolveApp) -> Option<&mut Hosted> {
    front_mut(app)
}

/// Once a frame, after the window is drawn: files and timers of a board that is not in front, and the
/// closing of its tab.
pub(crate) fn tick(app: &mut SolveApp, ctx: &egui::Context) {
    // Another design came to the front (an agent opened one, a tab closed), or a question about one
    // waits for an answer: it is drawn with the design.
    if in_front(app) && (app.session.uid != app.pcbcraft.design || design_asks(app)) {
        step_back(app);
    }
    tick_boards(app, ctx);
    look_for_left_over(app);
    let front = shown(app) && app.pcbcraft.alone;
    let State { hosted: Some(hosted), woken, .. } = &mut app.pcbcraft else { return };
    if !std::mem::replace(woken, true) {
        hosted.wake(ctx);
    }
    if !front {
        // What was asked of the board and not done yet is not done later, behind a design.
        hosted.forget();
        hosted.idle();
    }
    // A question PCBCraft asks by itself, as when an agent closes its project, is not left behind a design.
    let asks = hosted.asks();
    if asks && !front && !app.pcbcraft.asked && !design_asks(app) {
        app.pcbcraft.asked = true;
        match show_alone(app, true) {
            Ok(()) => app.home.open = false,
            Err(why) => app.set_status(why, true),
        }
    } else if !asks || front {
        app.pcbcraft.asked = asks;
    }
    if app.docs.save_prompt_busy() {
        return;
    }
    // Turned off with a board open: its tab closes, which asks about its changes.
    if !crate::built_in_tools::is_on(&app.preferences, &TOOL) && !app.prefs_window.shell.open {
        app.pcbcraft.closing = true;
    }
    if let Some(after) = app.pcbcraft.closing_after.take() {
        // Cancelled, or not saved: a design that was to close is still there, and so the board stays.
        app.pcbcraft.closing = app.docs.count() == 1 && (after == After::Others || !app.session.is_dirty());
    }
    if app.pcbcraft.closing {
        close(app);
    }
}

/// The boards of the open designs: their timers and files while they are not in front, and their way into the
/// designs.
fn tick_boards(app: &mut SolveApp, ctx: &egui::Context) {
    if app.pcbcraft.boards.is_empty() {
        return;
    }
    let (shown, front) = (app.session.uid, on_design(app));
    let busy = part::design_busy(app) || app.dialog.is_some();
    let mut boards = std::mem::take(&mut app.pcbcraft.boards);
    let mut told = None;
    boards.retain(|uid, board| {
        // Closed, reverted or replaced: its board went with it.
        let Some(session) = design(app, *uid) else {
            board.hosted.end();
            return false;
        };
        if !std::mem::replace(&mut board.woken, true) {
            board.hosted.wake(ctx);
        }
        if !(front && *uid == shown) {
            board.hosted.forget();
            board.hosted.idle();
        }
        let why = match board.tick(session, busy && *uid == shown) {
            Ok(next) => {
                if let Some(next) = next {
                    ctx.request_repaint_after(next);
                }
                None
            }
            Err(why) => Some(why),
        };
        // Once, not in every frame.
        if why != board.told {
            board.told.clone_from(&why);
            told = told.take().or(why);
        }
        true
    });
    app.pcbcraft.boards = boards;
    if let Some(why) = told {
        app.set_status(tr!("pcbcraft.not_kept", error = &why), true);
    }
    if part::tick(app) {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
}

/// A project file that was open when an earlier run ended without a word: its tab is there again, where PCBCraft
/// offers the changes, and a message says so. The board of a design comes back with the design.
fn look_for_left_over(app: &mut SolveApp) {
    if !app.pcbcraft.looked {
        app.pcbcraft.looked = true;
        if cfg!(test) || !crate::built_in_tools::is_on(&app.preferences, &TOOL) {
            return;
        }
        app.pcbcraft.ready();
        let (to, from) = std::sync::mpsc::channel();
        let look = move || {
            let _ = to.send(pcbcraft_app::host::recoverable());
        };
        match std::thread::Builder::new().name("board-recovery".to_owned()).spawn(look) {
            Ok(_) => app.pcbcraft.left_over = Some(from),
            Err(why) => log::warn!("PCBCraft's recovery folder was not read: {why}"),
        }
    }
    match app.pcbcraft.left_over.as_ref().map(std::sync::mpsc::Receiver::try_recv) {
        None | Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
        Some(Ok(true)) => {
            app.pcbcraft.start();
            let text = tr!("pcbcraft.left_over");
            app.messages.push(text, false, crate::now_ms());
            app.set_status(text.to_owned(), false);
        }
        Some(Ok(false) | Err(_)) => {}
    }
    app.pcbcraft.left_over = None;
}

/// Whether `path` is a PCBCraft project file.
pub(crate) fn is_project_file(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pc"))
}

/// Opens a PCBCraft project file, as File > Open and a dropped file do: in PCBCraft's own tab.
pub(crate) fn open_project_file(app: &mut SolveApp, path: &str) -> Result<(), String> {
    app.home.open = false;
    bar::open_own_tab(app)?;
    let hosted = app.pcbcraft.hosted.as_mut().ok_or("PCBCraft did not start")?;
    if hosted.has_work() {
        return Err(tr!("pcbcraft.tab_has_changes").to_owned());
    }
    hosted.open_file(PathBuf::from(path))
}

/// Save All: the project file in its own tab as well. True when it is being saved.
pub(crate) fn save_with_all(app: &mut SolveApp) -> bool {
    match app.pcbcraft.hosted.as_mut().map_or(Ok(false), |hosted| hosted.save_file()) {
        Ok(saving) => saving,
        Err(why) => {
            let text = tr!("pcbcraft.file_not_saved", error = &why);
            app.messages.push(&text, true, crate::now_ms());
            app.set_status(text, true);
            false
        }
    }
}

/// Shows the project file in its own tab; `ask`: also over an open dialog, for a question.
fn show_alone(app: &mut SolveApp, ask: bool) -> Result<(), String> {
    if in_front(app) && app.pcbcraft.alone {
        return Ok(());
    }
    step_back(app);
    app.pcbcraft.enter_alone = true;
    let shown = if ask { crate::built_in_tools::show_to_ask(app, &TOOL) } else { crate::built_in_tools::enter(app, ID) };
    app.pcbcraft.enter_alone = false;
    shown
}

/// Asks PCBCraft whether its tab may close, and closes it when it agrees.
fn close(app: &mut SolveApp) {
    let Some(hosted) = &mut app.pcbcraft.hosted else {
        app.pcbcraft.closing = false;
        return;
    };
    match hosted.may_close() {
        Some(true) => {
            app.pcbcraft.save();
            if let Some(hosted) = &mut app.pcbcraft.hosted {
                hosted.end();
            }
            if app.pcbcraft.alone {
                step_back(app);
            }
            app.pcbcraft.hosted = None;
            app.pcbcraft.alone = false;
            app.pcbcraft.closing = false;
        }
        Some(false) => {
            app.pcbcraft.closing = false;
            stays_on(app);
        }
        None => ask_in_front(app),
    }
}

/// Shows PCBCraft, whose own dialog asks about its changes. If it cannot be shown, nothing closes and the
/// status line says why.
fn ask_in_front(app: &mut SolveApp) {
    app.home.open = false;
    // One question at a time: the design's first, which is drawn with the design.
    if design_asks(app) {
        return;
    }
    if let Err(why) = show_alone(app, true) {
        app.pcbcraft.closing = false;
        if app.docs.quitting.is_some() {
            crate::documents::quit_cancelled(app);
        }
        app.set_status(why, true);
    }
}

/// The person kept the board open, so PCBCraft is not off.
fn stays_on(app: &mut SolveApp) {
    if !crate::built_in_tools::is_on(&app.preferences, &TOOL) {
        app.preferences.built_in_tools.insert(ID.to_owned(), true);
        app.set_status(tr!("pcbcraft.stays_on").to_owned(), false);
    }
}

/// Shows the model again if a board is over it. The board stays open.
pub(crate) fn step_back(app: &mut SolveApp) {
    if crate::built_in_tools::open(app).is_some_and(|tool| tool.id == ID) {
        if let Some(hosted) = front_mut(app) {
            hosted.forget();
        }
        crate::built_in_tools::leave(app);
    }
}

/// Whether keys nobody has the focus for are PCBCraft's: nothing of SolidCraft's lies over it.
fn has_keys(app: &SolveApp, ctx: &egui::Context) -> bool {
    let file_menu = ctx.data(|data| data.get_temp::<bool>(egui::Id::unique("sc_file_menu")).unwrap_or(false));
    let menus = file_menu || app.help.menu || app.plugin_menu.open || app.ui.palette_open || app.viewport.context_menu.is_some();
    let windows = app.prefs_window.shell.open || app.keymap.open || app.issue_report.draft.is_some() || app.file_picker_busy();
    !(menus || windows || app.toolbar_custom.app_bar_customizing || app.menu.rename.is_some())
}

/// SolidCraft's workspace button: PCBCraft's one, moved to the left into the room kept for it.
fn button(hosted: &Hosted, ctx: &egui::Context, gap: f32) -> Option<egui::Rect> {
    let tile = hosted.tile(ctx)?;
    // PCBCraft may be drawn larger or smaller than SolidCraft.
    let scale = tile.width() / BUTTON;
    Some(tile.translate(egui::vec2(-(BUTTON + gap) * scale, 0.0)))
}

/// The workspace: PCBCraft's interface in all of the window below the bar, with SolidCraft's workspace
/// button at the left end of its ribbon.
pub(crate) fn show(app: &mut SolveApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let keys = has_keys(app, &ctx);
    let look = HostLook::current(&ctx);
    let gap = if look.docked { 0.0 } else { solidcraft_theme::Tokens::get().space_8 };
    let notice = app.pcbcraft.notice;
    let graphics = app.plugin_shaders.render_state().cloned();
    let Some(hosted) = front_mut(app) else { return };
    hosted.set_render_state(graphics.as_ref());
    hosted.set_look(Some(look));
    hosted.set_bar(Some(Tile { lead: BUTTON + gap, width: BUTTON, caption: solidcraft_ui_text::tr_by_id("pcbcraft.workspace") }));
    let cover = [button(hosted, &ctx, gap), notice];
    let requests = ui.push_id("pcbcraft", |ui| hosted.show(ui, Shared { cover, keys })).inner;
    let place = button(hosted, &ctx, gap);
    let area = hosted.area();
    crate::scenario::publish_rect("pcbcraft", area);
    if let Some(tile) = hosted.tile(&ctx) {
        crate::scenario::publish_rect("pcbcraft:workspace", tile);
    }
    if let Some(place) = place {
        workspace_button(app, ui, place);
    }
    app.pcbcraft.notice = crate::notice_host::paint_status(app, ui, area);
    if requests.quit {
        crate::documents::request_quit(app);
    }
    // Reports and updates are this build's, not the PCBCraft app's.
    if let Some(help) = requests.help {
        let row = match help {
            HostHelp::ReportIssue => "report",
            HostHelp::CheckForUpdates => "updates",
        };
        crate::help::run(app, &ctx, row);
    }
    // A key that is about the design, which keeps this board.
    if let Some(ask) = requests.ask {
        let wanted = match ask {
            HostAsk::Save => FileAction::Save,
            HostAsk::SaveAs => FileAction::SaveAs,
            HostAsk::New => FileAction::New,
            HostAsk::Open => FileAction::Open,
            HostAsk::Model => {
                part::ask(app, None, None);
                return;
            }
        };
        wanted.run(app);
    }
}

fn workspace_button(app: &mut SolveApp, ui: &mut egui::Ui, place: egui::Rect) {
    let t = solidcraft_theme::Tokens::get();
    let layout = LayoutMode::current(ui.ctx());
    let host = Container::for_layout(layout, Surface::Chrome);
    let frame = host.frame(ui.ctx(), t.toolbar, crate::frame::Side::Left);
    host.paint_background(ui.painter(), frame, place);
    let switcher = app_bar::Switcher {
        name: solidcraft_ui_text::tr_by_id(TOOL.name),
        caption: tr!(app, "ui.ribbon_workspace"),
        icon: TOOL.icon,
        picture: crate::built_in_tools::active_logo(app),
        tip: tr!(app, "ui.change_workspace"),
        open: app.viewport.context_menu.is_some() && matches!(app.menu.target, crate::context_menu::Target::Workspace),
        floating: layout == LayoutMode::Floating,
        // The tall form needs the room of a ribbon with labels.
        labels: place.height() >= 96.0,
        folded: false,
        stage: false,
        accent: t.accent,
        handle_rect: "workspace_switcher",
        handle_target: "ribbon:workspace",
    };
    let click = app_bar::switcher(ui, &switcher, place);
    if click.picked {
        crate::context_menu::toggle_for(app, place, place.left_bottom(), crate::context_menu::Target::Workspace);
    }
}

/// Whether SolidCraft may close as far as PCBCraft goes. PCBCraft asks in its own dialog when it has
/// unsaved changes, so it is shown; the answer comes in a later frame.
pub(crate) fn may_quit(app: &mut SolveApp) -> bool {
    // Quitting asks the same question.
    app.pcbcraft.closing = false;
    app.pcbcraft.closing_after = None;
    let busy: Vec<u64> = app.pcbcraft.boards.iter().filter(|(_, board)| board.has_work()).map(|(uid, _)| *uid).collect();
    if busy.into_iter().any(|uid| keeps_open(app, uid)) {
        crate::documents::quit_cancelled(app);
        return false;
    }
    let Some(hosted) = &mut app.pcbcraft.hosted else { return true };
    match hosted.may_close() {
        Some(true) => {
            app.pcbcraft.save();
            true
        }
        Some(false) => {
            crate::documents::quit_cancelled(app);
            stays_on(app);
            false
        }
        None => {
            ask_in_front(app);
            false
        }
    }
}

/// SolidCraft closes now: recovery copies nobody needs go away.
pub(crate) fn end(app: &mut SolveApp) {
    for hosted in app.pcbcraft.boards.values_mut().map(|board| &mut board.hosted).chain(&mut app.pcbcraft.hosted) {
        hosted.end();
    }
}

/// SolidCraft stays open after PCBCraft agreed to close.
pub(crate) fn stay(app: &mut SolveApp) {
    if let Some(hosted) = &mut app.pcbcraft.hosted {
        hosted.stay();
    }
}

/// What PCBCraft would lose, for a quit that may not ask.
pub(crate) fn unsaved(app: &SolveApp) -> Option<String> {
    let boards = app.pcbcraft.boards.values().map(|board| &board.hosted);
    boards.chain(&app.pcbcraft.hosted).any(|hosted| hosted.has_work()).then(|| tr!("pcbcraft.not_saved").to_owned())
}
