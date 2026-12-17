//! Hauptfenster-Aufbau: Seitenleiste und aktive Seite.

pub mod detail;
pub mod home;
pub mod images;
pub mod library;
pub mod player;
pub mod settings;
pub mod widgets;

use eframe::egui::{self, Align, Color32, Layout, RichText, Rounding, Stroke, vec2};

use crate::app::{App, Route};
use crate::theme::*;

pub fn render(app: &mut App, ctx: &egui::Context) {
    egui::SidePanel::left("nav")
        .exact_width(196.0)
        .resizable(false)
        .frame(
            egui::Frame::none()
                .fill(SURFACE)
                .inner_margin(egui::Margin::symmetric(14.0, 16.0)),
        )
        .show(ctx, |ui| {
            sidebar(app, ui);
        });

    egui::CentralPanel::default()
        .frame(
            egui::Frame::none()
                .fill(BG)
                .inner_margin(egui::Margin::symmetric(22.0, 16.0)),
        )
        .show(ctx, |ui| {
            update_banner(app, ui);
            match app.route.clone() {
                Route::Home => app.ui_home(ui),
                Route::Library => app.ui_library(ui),
                Route::Settings => app.ui_settings(ui),
                Route::Detail { .. } => app.ui_detail(ui),
                Route::Player(_) => app.ui_player(ui),
            }
        });
}

/// Hinweis auf eine neuere Version mit Link zum Download.
fn update_banner(app: &mut App, ui: &mut egui::Ui) {
    if app.update_dismissed {
        return;
    }
    let Some(info) = app.update.clone() else {
        return;
    };
    egui::Frame::none()
        .fill(SURFACE_VARIANT)
        .stroke(Stroke::new(1.0_f32, OUTLINE))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Neue Version {} verfügbar", info.version))
                        .size(14.5)
                        .strong()
                        .color(TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(crate::theme::tonal_button("Ausblenden")).clicked() {
                        app.update_dismissed = true;
                    }
                    if ui
                        .add(crate::theme::primary_button("Zum Download"))
                        .clicked()
                    {
                        crate::player::open_url(&info.url);
                    }
                });
            });
        });
    ui.add_space(10.0);
}

fn sidebar(app: &mut App, ui: &mut egui::Ui) {
    ui.label(RichText::new("Nova").size(30.0).strong().color(ACCENT));
    ui.label(RichText::new("Filme · Serien · Anime").size(12.0).color(MUTED));
    ui.add_space(22.0);

    let new_count = app.new_count();
    let library_label = if new_count > 0 {
        format!("Meine Liste  ({new_count})")
    } else {
        "Meine Liste".to_string()
    };
    let items: Vec<(String, Route, bool)> = vec![
        (
            "Start".to_string(),
            Route::Home,
            matches!(app.route, Route::Home),
        ),
        (
            library_label,
            Route::Library,
            matches!(app.route, Route::Library),
        ),
        (
            "Einstellungen".to_string(),
            Route::Settings,
            matches!(app.route, Route::Settings),
        ),
    ];
    let width = ui.available_width();
    let mut go: Option<Route> = None;
    for (label, route, selected) in items {
        let fill = if selected {
            ACCENT
        } else {
            Color32::TRANSPARENT
        };
        let color = if selected { ON_ACCENT } else { TEXT };
        let mut rich = RichText::new(label).size(15.5).color(color);
        if selected {
            rich = rich.strong();
        }
        let button = egui::Button::new(rich)
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(10.0))
        .min_size(vec2(width, 40.0));
        if ui.add(button).clicked() && !selected {
            go = Some(route);
        }
        ui.add_space(6.0);
    }
    if let Some(route) = go {
        app.go_main(route);
    }

    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
        ui.label(
            RichText::new(format!(
                "Version {} · Desktop",
                crate::update::CURRENT_VERSION
            ))
            .size(11.0)
            .color(MUTED),
        );
        ui.add_space(4.0);
        ui.label(RichText::new("Schlank, schnell, ohne Konto").size(11.0).color(MUTED));
    });
}
