//! PCBCraft's own interface as a workspace (feature `pcbcraft`, desktop only).
//!
//! PCBCraft is a library here: its whole interface runs in an egui context of its own and is drawn in
//! the window below the app bar ([`Hosted`]), so its dialogs, shortcuts and undo are its own. Its title
//! bar is not drawn: SolidCraft's shows what it offers ([`bar`]), for the tab in front. No
//! PCBCraft app is needed. A project stays open while another tab or workspace is shown.
use pcbcraft_app::host::{HostLook, Hosted, Shared, Storage, Tile};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::SolveApp;
use crate::built_in_tools::{Place, Tool};
use crate::ui_kit::{Container, LayoutMode, Surface, app_bar};

mod agent;
mod bar;
pub(crate) use bar::{Wanted, ask, buttons, file_action, file_rows, run_file_row, saves, say_why_not, start, tab, take_tab_actions, takes};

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
    enter: |app| {
        app.pcbcraft.start();
        app.pcbcraft.design = app.session.uid;
        Ok(())
    },
    leave: |app| app.pcbcraft.save(),
};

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
    hosted: Option<Box<Hosted>>,
    settings: Settings,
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
}

impl State {
    fn start(&mut self) {
        if self.hosted.is_none() {
            self.settings = Settings::read();
            pcbcraft_app::host::keep_files_in(own_folder());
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
#[derive(Default)]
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
    app.pcbcraft.hosted.as_deref_mut()
}

/// Once a frame, after the window is drawn: files and timers of a board that is not in front, and the
/// closing of its tab.
pub(crate) fn tick(app: &mut SolveApp, ctx: &egui::Context) {
    // Another design came to the front (an agent opened one, a tab closed), or a question about one
    // waits for an answer: it is drawn with the design.
    if in_front(app) && (app.session.uid != app.pcbcraft.design || design_asks(app)) {
        step_back(app);
    }
    let front = shown(app);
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
        match crate::built_in_tools::show_to_ask(app, &TOOL) {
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
            step_back(app);
            app.pcbcraft.hosted = None;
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
    if let Err(why) = crate::built_in_tools::show_to_ask(app, &TOOL) {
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

/// Shows the design again if the board is over it. The board stays open in its tab.
pub(crate) fn step_back(app: &mut SolveApp) {
    if crate::built_in_tools::open(app).is_some_and(|tool| tool.id == ID) {
        if let Some(hosted) = &mut app.pcbcraft.hosted {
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
    let Some(hosted) = &mut app.pcbcraft.hosted else { return };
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
    if let Some(hosted) = &mut app.pcbcraft.hosted {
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
    app.pcbcraft.hosted.as_ref().filter(|hosted| hosted.has_work()).map(|_| tr!("pcbcraft.not_saved").to_owned())
}
