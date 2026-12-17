//! App-Icon aus dem Android-Logo: dunkler Hintergrund, oranger Play-Pfeil.

use std::sync::Arc;

/// Icon als PNG (256x256), aus dem Android-Vektor `ic_launcher.xml` erzeugt.
pub const ICON_PNG: &[u8] = include_bytes!("../assets/nova.png");

/// Icon für Fenster und Taskleiste.
pub fn window_icon() -> Option<Arc<eframe::egui::IconData>> {
    let image = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    Some(Arc::new(eframe::egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_logo_colors() {
        let icon = window_icon().expect("Icon geladen");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        // Ecke ist dunkel, Mitte des Dreiecks orange.
        let px = |x: u32, y: u32| {
            let i = ((y * icon.width + x) * 4) as usize;
            [icon.rgba[i], icon.rgba[i + 1], icon.rgba[i + 2]]
        };
        assert_eq!(px(4, 4), [0x0B, 0x0B, 0x0F]);
        assert_eq!(px(128, 128), [0xFF, 0x6B, 0x3D]);
    }
}
