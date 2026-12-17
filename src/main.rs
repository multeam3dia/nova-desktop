//! Nova für den Desktop: schlanke Oberfläche für Filme, Serien und Anime.
//! Die Wiedergabe läuft im externen Player (mpv oder VLC).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

use nova_desktop::app::App;

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([900.0, 600.0])
        .with_title("Nova")
        .with_app_id("de.nova.desktop");
    if let Some(icon) = nova_desktop::icon::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Nova",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
