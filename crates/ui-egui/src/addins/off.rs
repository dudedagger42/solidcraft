//! Add-ins in a build without them (feature `addins` off, or a browser): there never are any.
use crate::SolveApp;

#[derive(Default)]
pub(crate) struct State;

pub(crate) fn show(_app: &mut SolveApp, _ctx: &egui::Context) {}
