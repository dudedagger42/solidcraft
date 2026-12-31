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

/// The side an icon is scaled to: sharp in the workspace menu's tile and on the workspace button
/// at 2x.
const SIDE: u32 = 128;

/// The icon file as an image `SIDE` square, or why not. The host already bounds the file's size.
fn read(path: &Path) -> Result<egui::ColorImage, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut decoder = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(64 << 20);
    decoder.limits(limits);
    let picture = decoder.decode().map_err(|e| e.to_string())?;
    if picture.width() < 32 || picture.width() != picture.height() {
        return Err(format!("{} x {}: not a square of at least 32 px", picture.width(), picture.height()));
    }
    let rgba = picture.resize_exact(SIDE, SIDE, image::imageops::FilterType::Lanczos3).to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([SIDE as usize; 2], rgba.as_raw()))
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
            logo.texture = Some(ctx.load_texture(format!("addin-icon-{id}"), image, egui::TextureOptions::LINEAR));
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
