//! The logo of an app that is a workspace here, an add-in's or a built-in tool's: a square PNG, shown in
//! its own colours in the workspace menu, on the workspace button and in Preferences.

/// The side a logo is scaled to: sharp in the workspace menu's tile and on the workspace button
/// at 2x.
const SIDE: u32 = 128;

/// The PNG as an image [`SIDE`] square, or why not. The caller bounds the size of `bytes`.
pub(crate) fn decode(bytes: &[u8]) -> Result<egui::ColorImage, String> {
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

pub(crate) fn upload(ctx: &egui::Context, name: String, image: egui::ColorImage) -> egui::TextureHandle {
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}
