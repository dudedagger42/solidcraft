//! PCBCraft in a build without it (feature `pcbcraft` off, or a browser): it is never there.
use crate::SolveApp;

#[derive(Default)]
pub(crate) struct State;

pub(crate) fn shown(_app: &SolveApp) -> bool {
    false
}

pub(crate) fn tick(_app: &mut SolveApp, _ctx: &egui::Context) {}

pub(crate) fn show(_app: &mut SolveApp, _ui: &mut egui::Ui) {}

pub(crate) fn may_quit(_app: &mut SolveApp) -> bool {
    true
}

pub(crate) fn unsaved(_app: &SolveApp) -> Option<String> {
    None
}

pub(crate) struct BarButton {
    pub tip: String,
    pub enabled: bool,
}

pub(crate) fn buttons(_app: &SolveApp) -> Option<[BarButton; 3]> {
    None
}

pub(crate) fn file_action(_app: &SolveApp, _wanted: &crate::toolbar::FileAction) -> Option<Option<String>> {
    None
}

pub(crate) fn ask(_app: &mut SolveApp, _id: &str) {}

pub(crate) fn start(_app: &mut SolveApp, _id: &str) -> bool {
    false
}

pub(crate) fn file_rows(_app: &SolveApp) -> Option<Vec<crate::ui_kit::Item>> {
    None
}

pub(crate) fn run_file_row(_app: &mut SolveApp, _id: &str) -> bool {
    false
}

pub(crate) fn tab(_app: &SolveApp) -> Option<crate::documents::ExtraTab> {
    None
}

pub(crate) fn take_tab_actions(_app: &mut SolveApp, actions: Vec<crate::app_bar::TabAction>, _n: usize) -> Vec<crate::app_bar::TabAction> {
    actions
}

pub(crate) fn step_back(_app: &mut SolveApp) {}
