//! PCBCraft's own interface as a workspace (feature `pcbcraft`, desktop only).
//!
//! PCBCraft is a library here: its whole interface runs in an egui context of its own and is drawn in
//! the window below the app bar ([`Hosted`]), so its dialogs, shortcuts and undo are its own. No
//! PCBCraft app is needed. A project stays open while another workspace is shown.
use pcbcraft_app::host::{Hosted, Storage};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::SolveApp;
use crate::built_in_tools::Tool;
use crate::ui_kit::app_bar;

pub(crate) const ID: &str = "builtin:pcbcraft";

pub(crate) const TOOL: Tool = Tool {
    id: ID,
    name: "pcbcraft.name",
    about: "pcbcraft.about",
    tabs: "pcbcraft.tabs",
    icon: "compute",
    families: &[],
    on_by_default: true,
    when_off: "pcbcraft.when_off",
    enter: |app| {
        app.pcbcraft.start();
        Ok(())
    },
    leave: |app| app.pcbcraft.save(),
};

/// The height of the row with the workspace switcher above PCBCraft's interface.
const ROW: f32 = 30.0;
const SWITCHER: f32 = 150.0;

#[derive(Default)]
pub(crate) struct State {
    hosted: Option<Box<Hosted>>,
    settings: Settings,
}

impl State {
    fn start(&mut self) {
        if self.hosted.is_none() {
            self.settings = Settings::read();
            self.hosted = Some(Box::new(Hosted::new(Some(&self.settings), None)));
        }
    }

    fn save(&mut self) {
        if let Some(hosted) = &mut self.hosted {
            hosted.save(&mut self.settings);
            self.settings.write();
        }
    }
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
        let values = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        };
        Self(values.unwrap_or_else(|e| {
            log::warn!("PCBCraft starts with its default settings: {} was not read: {e}", path.display());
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

/// Whether the main window shows PCBCraft. Its keys and dropped files are PCBCraft's then.
pub(crate) fn shown(app: &SolveApp) -> bool {
    !app.home.open && !app.view_windows.is_child() && crate::built_in_tools::open(app).is_some_and(|tool| tool.id == ID)
}

/// The hosted interface, for tests.
pub fn hosted(app: &mut SolveApp) -> Option<&mut Hosted> {
    app.pcbcraft.hosted.as_deref_mut()
}

/// Serves PCBCraft's files and timers while it is open but not shown.
pub(crate) fn tick(app: &mut SolveApp) {
    if !shown(app)
        && let Some(hosted) = &mut app.pcbcraft.hosted
    {
        hosted.idle();
    }
}

/// The workspace: the switcher, then PCBCraft's interface in the rest of the window.
pub(crate) fn show(app: &mut SolveApp, ui: &mut egui::Ui) {
    let space = ui.available_rect_before_wrap();
    let row = egui::Rect::from_min_size(space.min, egui::vec2(space.width(), ROW.min(space.height())));
    let t = solidcraft_theme::Tokens::get();
    ui.painter().rect_filled(row, 0, t.toolbar);
    let switcher = app_bar::Switcher {
        name: solidcraft_ui_text::tr_by_id(TOOL.name),
        caption: "",
        icon: TOOL.icon,
        picture: None,
        tip: tr!(app, "ui.change_workspace"),
        open: app.viewport.context_menu.is_some() && matches!(app.menu.target, crate::context_menu::Target::Workspace),
        floating: false,
        labels: false,
        folded: true,
        stage: false,
        accent: t.accent,
        handle_rect: "workspace_switcher",
        handle_target: "ribbon:workspace",
    };
    let place = egui::Rect::from_min_size(row.min, egui::vec2(SWITCHER.min(row.width()), row.height()));
    if app_bar::switcher(ui, &switcher, place).picked {
        crate::context_menu::toggle_for(app, place, place.left_bottom(), crate::context_menu::Target::Workspace);
    }
    let below = egui::Rect::from_min_max(egui::pos2(space.left(), row.bottom()), space.max);
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("pcbcraft").max_rect(below));
    if let Some(hosted) = &mut app.pcbcraft.hosted {
        // Its window commands (title, size, close) are about a window it does not have here.
        let _ = hosted.show(&mut child);
        crate::scenario::publish_rect("pcbcraft", hosted.area());
    }
}

/// Whether SolidCraft may close as far as PCBCraft goes. PCBCraft asks in its own dialog when it has
/// unsaved changes, so it is shown; the answer comes in a later frame.
pub(crate) fn may_quit(app: &mut SolveApp) -> bool {
    let Some(hosted) = &mut app.pcbcraft.hosted else { return true };
    match hosted.may_close() {
        Some(true) => {
            app.pcbcraft.save();
            if let Some(hosted) = &mut app.pcbcraft.hosted {
                hosted.end();
            }
            true
        }
        Some(false) => {
            crate::documents::quit_cancelled(app);
            false
        }
        None => {
            app.home.open = false;
            if !shown(app)
                && let Err(e) = crate::built_in_tools::enter(app, ID)
            {
                log::warn!("PCBCraft could not be shown to ask about its changes: {e}");
            }
            false
        }
    }
}

/// What PCBCraft would lose, for a quit that may not ask.
pub(crate) fn unsaved(app: &SolveApp) -> Option<String> {
    app.pcbcraft.hosted.as_ref().filter(|hosted| hosted.has_work()).map(|_| tr!("pcbcraft.not_saved").to_owned())
}
