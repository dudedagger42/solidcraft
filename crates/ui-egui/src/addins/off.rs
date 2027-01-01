//! Add-ins in a build without them (feature `addins` off, or a browser): there never are any.
use solidcraft_engine::panels::WorkspaceId;

use crate::SolveApp;

#[derive(Default)]
pub(crate) struct State;

impl State {
    fn active(&self) -> bool {
        false
    }
}

pub(crate) fn show(_app: &mut SolveApp, _ctx: &egui::Context) {}

pub(crate) fn active(app: &SolveApp) -> bool {
    app.addins.active()
}

pub(crate) fn active_id(_app: &SolveApp) -> Option<&str> {
    None
}

pub(crate) fn active_addin(_app: &SolveApp) -> Option<&str> {
    None
}

pub(crate) fn version_and_switch(_app: &SolveApp, _id: &str) -> Option<(String, bool)> {
    None
}

pub(crate) fn active_label(_app: &SolveApp) -> Option<(String, String)> {
    None
}

pub(crate) fn active_logo(_app: &SolveApp) -> Option<egui::TextureId> {
    None
}

pub(crate) fn ribbon_tab(_app: &SolveApp) -> Option<&str> {
    None
}

pub(crate) fn previous_layout_id(_app: &SolveApp) -> Option<&WorkspaceId> {
    None
}

pub(crate) fn switcher_items(_app: &SolveApp) -> Vec<crate::ui_kit::Item> {
    Vec::new()
}

pub(crate) fn run_menu_item(_app: &mut SolveApp, _id: &str) {}

pub(crate) fn enter(app: &mut SolveApp, _id: &str) -> Result<(), String> {
    Err(tr!(app, "ui.plugin_workspace.unknown").to_owned())
}

pub(crate) fn leave(_app: &mut SolveApp) {}

pub(crate) fn ribbon(_app: &mut SolveApp, _ui: &mut egui::Ui, _rect: egui::Rect, _folded: bool) -> Option<bool> {
    None
}

/// The lines add-ins draw over the design: none.
pub(crate) struct Overlays;

impl Overlays {
    pub(crate) fn lines(&self, _half_height: f64) -> Vec<solidcraft_viewport::SceneLine> {
        Vec::new()
    }
}

pub(crate) fn overlays(_app: &SolveApp) -> Overlays {
    Overlays
}

pub(crate) fn overlay_key(_app: &SolveApp) -> u64 {
    0
}

pub(crate) fn overlay_legend(_app: &SolveApp) -> Option<crate::ui_kit::Details> {
    None
}

pub(crate) fn work(_app: &SolveApp) -> Vec<crate::operations::AddinWork> {
    Vec::new()
}

pub(crate) fn cancel_work(_app: &mut SolveApp, _key: &str) {}

/// No command is an add-in's.
pub(crate) fn intercept(
    _app: &mut SolveApp,
    _ctx: &egui::Context,
    request: solidcraft_control::ControlRequest,
    _shown: bool,
) -> Option<solidcraft_control::ControlRequest> {
    Some(request)
}

pub(crate) fn listed_commands(_app: &SolveApp) -> Vec<solidcraft_engine::addins::AddinCommand> {
    Vec::new()
}

pub(crate) fn listed_workspaces(_app: &SolveApp) -> Vec<solidcraft_engine::addins::Workspace> {
    Vec::new()
}

pub(crate) fn may_quit(_app: &mut SolveApp) -> bool {
    true
}

pub(crate) fn forget_quit(_app: &mut SolveApp) {}

pub(crate) fn unsaved(_app: &mut SolveApp) -> Vec<String> {
    Vec::new()
}

/// The choices of the Add-ins page, for the Cancel of Preferences: there is no such page.
pub(crate) mod settings {
    use crate::SolveApp;

    #[derive(Debug, Clone, PartialEq)]
    pub(crate) struct Chosen;

    pub(crate) fn chosen(_app: &SolveApp) -> Chosen {
        Chosen
    }

    pub(crate) fn choose_again(_app: &mut SolveApp, _before: Chosen) {}
}

/// Nothing is kept from scripts: that is for add-ins' buttons.
pub(crate) fn refuse_script(_app: &SolveApp, _ctx: &egui::Context, _at: Option<egui::Pos2>) -> Option<String> {
    None
}

pub(crate) fn refuse_intents(_app: &SolveApp, _request: &serde_json::Value, _limited: bool) -> Option<String> {
    None
}
