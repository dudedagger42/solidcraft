//! PCBCraft in a build without it (feature `pcbcraft` off, or a browser): it is never there.
use crate::SolveApp;

#[derive(Default)]
pub(crate) struct State;

pub(crate) fn shown(_app: &SolveApp) -> bool {
    false
}

pub(crate) fn tick(_app: &mut SolveApp) {}

pub(crate) fn show(_app: &mut SolveApp, _ui: &mut egui::Ui) {}

pub(crate) fn may_quit(_app: &mut SolveApp) -> bool {
    true
}

pub(crate) fn unsaved(_app: &SolveApp) -> Option<String> {
    None
}
