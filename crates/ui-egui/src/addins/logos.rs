//! Each add-in's own icon (`icon` in its manifest): read when the folders are scanned, uploaded on
//! the next frame. SolidCraft's generic plug stands for an add-in without one.
use std::collections::BTreeMap;
use std::path::Path;

use craft_addin_host::Discovered;

use crate::SolveApp;

pub(crate) struct Logo {
    image: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
}

/// The icon file as an image, or why not. The host already bounds the file's size.
fn read(path: &Path) -> Result<egui::ColorImage, String> {
    crate::app_logo::decode(&std::fs::read(path).map_err(|e| e.to_string())?)
}

pub(super) fn read_all<'a>(installed: impl IntoIterator<Item = &'a Discovered>) -> BTreeMap<String, Logo> {
    let mut logos = BTreeMap::new();
    for d in installed {
        let (Some(id), Some(path)) = (super::id_of(d), d.icon()) else { continue };
        match read(&path) {
            Ok(image) => {
                logos.insert(id.to_owned(), Logo { image: Some(image), texture: None });
            }
            Err(e) => log::warn!("add-in {id}: icon {}: {e}", path.display()),
        }
    }
    logos
}

pub(super) fn upload(app: &mut SolveApp, ctx: &egui::Context) {
    for (id, logo) in &mut app.addins.logos {
        if let Some(image) = logo.image.take() {
            logo.texture = Some(crate::app_logo::upload(ctx, format!("addin-icon-{id}"), image));
        }
    }
}

/// The add-in's own icon once uploaded.
pub(super) fn logo(app: &SolveApp, id: &str) -> Option<egui::TextureId> {
    app.addins.logos.get(id).and_then(|l| l.texture.as_ref()).map(egui::TextureHandle::id)
}

/// The picture an add-in is shown with: its own icon, else the generic plug.
pub(super) fn icon_of(app: &SolveApp, id: &str) -> crate::ui_kit::ItemIcon {
    logo(app, id).map_or_else(|| crate::plugin_images::GENERIC.into(), crate::ui_kit::ItemIcon::texture)
}
