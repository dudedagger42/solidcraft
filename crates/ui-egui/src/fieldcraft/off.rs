//! FieldCraft in a build without it (feature `fieldcraft` off, or a browser): there never is a result.
use std::sync::Arc;

use solidcraft_engine::doc::ModelBody;
use solidcraft_engine::geom::Mesh;

use crate::SolveApp;

#[derive(Default)]
pub(crate) struct State;

pub(crate) fn show(_app: &mut SolveApp, _ctx: &egui::Context) {}

pub(crate) fn lit(_app: &SolveApp) -> &[solidcraft_engine::Sel] {
    &[]
}

pub(crate) fn on(_app: &SolveApp, _body: &ModelBody) -> Option<(Arc<Mesh>, Arc<Vec<f32>>)> {
    None
}

pub(crate) fn key(_app: &SolveApp) -> usize {
    0
}

pub(crate) fn mode(_app: &SolveApp) -> Option<solidcraft_viewport::AnalysisMode> {
    None
}

pub(crate) fn legend(_app: &SolveApp) -> Option<crate::ui_kit::Details> {
    None
}

pub(crate) fn before_rebuild(_app: &SolveApp, _of: u64) -> Option<()> {
    None
}

pub(crate) fn rebuilt(_app: &mut SolveApp, _from: u64, _to: u64, _before: Option<()>) {}
