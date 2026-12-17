//! Kleine Bausteine für alle Screens: Ladezustände, Chips, Poster-Raster.

use std::collections::HashSet;

use eframe::egui::{self, Align2, FontId, Rect, Response, RichText, Rounding, Sense, Stroke, Ui, vec2};

use crate::catalog::sources::Letters;
use crate::core::models::Card;
use crate::theme::{ACCENT, MUTED, ON_ACCENT, SURFACE_VARIANT, TEXT};
use crate::ui::images::Posters;

/// Holt ein fertiges Ergebnis aus einem Kanal. Gibt None zurück, solange
/// noch nichts da ist.
pub fn poll_task<T>(rx: &mut Option<std::sync::mpsc::Receiver<T>>) -> Option<T> {
    let state = match rx.as_ref() {
        None => return None,
        Some(r) => r.try_recv(),
    };
    match state {
        Ok(value) => {
            *rx = None;
            Some(value)
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            *rx = None;
            None
        }
    }
}

/// Ergebnis eines Ladevorgangs.
pub enum Load<T> {
    Idle,
    Loading,
    Ok(T),
    Fail(String),
}

impl<T> Load<T> {
    pub fn is_ok(&self) -> bool {
        matches!(self, Load::Ok(_))
    }
    pub fn value(&self) -> Option<&T> {
        match self {
            Load::Ok(v) => Some(v),
            _ => None,
        }
    }
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).size(17.0).strong().color(TEXT));
    ui.add_space(2.0);
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(MUTED));
}

pub fn loading_box(ui: &mut Ui, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(60.0);
        ui.add(egui::Spinner::new().size(28.0));
        ui.add_space(8.0);
        ui.label(RichText::new(text).size(14.0).color(MUTED));
    });
}

pub fn error_box(ui: &mut Ui, message: &str, retry_label: Option<&str>) -> bool {
    let mut retry = false;
    ui.vertical_centered(|ui| {
        ui.add_space(60.0);
        ui.label(RichText::new("Das hat nicht geklappt.").size(18.0).strong().color(TEXT));
        ui.add_space(6.0);
        ui.label(RichText::new(message).size(13.5).color(MUTED));
        if let Some(label) = retry_label {
            ui.add_space(10.0);
            if ui.add(crate::theme::tonal_button(label)).clicked() {
                retry = true;
            }
        }
    });
    retry
}

pub fn empty_box(ui: &mut Ui, message: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(60.0);
        ui.label(RichText::new(message).size(14.5).color(MUTED));
    });
}

/// Ein Auswahl-Chip. Gibt true zurück, wenn er in diesem Frame geklickt wurde.
pub fn chip(ui: &mut Ui, text: &str, selected: bool, _mark: bool) -> bool {
    let (fill, color) = if selected {
        (ACCENT, ON_ACCENT)
    } else {
        (SURFACE_VARIANT, TEXT)
    };
    let mut rich = RichText::new(text).size(14.0).color(color);
    if selected {
        rich = rich.strong();
    }
    let button = egui::Button::new(rich)
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(18.0))
        .min_size(vec2(38.0, 32.0));
    ui.add(button).clicked()
}

/// Chips, die auf die Breite umbrechen. Gibt den angeklickten Index zurück.
pub fn chip_flow(ui: &mut Ui, labels: &[String], selected: Option<usize>, mark: bool) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (i, label) in labels.iter().enumerate() {
            if chip(ui, label, selected == Some(i), mark) {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// Beschriftungen der Buchstabenleiste inklusive "Alle" am Anfang.
pub fn letter_labels() -> Vec<String> {
    let mut labels = vec!["Alle".to_string()];
    labels.extend(Letters::all().iter().map(|l| Letters::label(l)));
    labels
}

/// Wandelt den Index der Leiste in einen Buchstaben-Schlüssel um (None = alle).
pub fn letter_from_index(index: usize) -> Option<String> {
    if index == 0 {
        None
    } else {
        Letters::all().get(index - 1).cloned()
    }
}

pub fn letter_index(letter: Option<&str>) -> usize {
    match letter {
        None => 0,
        Some(l) => Letters::all()
            .iter()
            .position(|x| x == l)
            .map(|i| i + 1)
            .unwrap_or(0),
    }
}

/// Ein Poster-Raster. Gibt die angeklickte Karte zurück.
pub fn poster_grid(
    ui: &mut Ui,
    posters: &mut Posters,
    cards: &[Card],
    show_kind: bool,
) -> Option<Card> {
    // Ein Titel doppelt in einer Liste würde die IDs stören.
    let mut seen = HashSet::new();
    let unique: Vec<&Card> = cards
        .iter()
        .filter(|c| seen.insert(c.url.clone()))
        .collect();

    let avail = ui.available_width().max(160.0);
    let target = 132.0;
    let gap = 10.0;
    let cols = (((avail + gap) / (target + gap)).floor() as usize).clamp(2, 10);
    let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(80.0);

    let mut clicked: Option<Card> = None;
    for row in unique.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for card in row {
                if poster_card(ui, posters, card, card_w, show_kind) {
                    clicked = Some((*card).clone());
                }
            }
        });
        ui.add_space(6.0);
    }
    clicked
}

fn poster_card(ui: &mut Ui, posters: &mut Posters, card: &Card, w: f32, show_kind: bool) -> bool {
    let poster_h = w * 10.0 / 7.0;
    let title_h = 22.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, poster_h + title_h), Sense::click());
    let poster_rect = Rect::from_min_size(rect.min, vec2(w, poster_h));
    posters.paint(ui, card.poster.as_deref(), poster_rect, 10.0);

    if show_kind {
        let badge_text = card.kind.single();
        let badge_rect = Rect::from_min_size(poster_rect.min + vec2(6.0, 6.0), vec2(52.0, 20.0));
        let painter = ui.painter().with_clip_rect(poster_rect);
        painter.rect_filled(badge_rect, Rounding::same(4.0), egui::Color32::from_black_alpha(190));
        painter.text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            badge_text,
            FontId::proportional(11.5),
            egui::Color32::WHITE,
        );
    }

    if resp.hovered() {
        ui.painter()
            .rect_stroke(poster_rect, Rounding::same(10.0), Stroke::new(2.0_f32, ACCENT));
    }
    let clip = rect;
    let painter = ui.painter().with_clip_rect(clip);
    let title_color = if resp.hovered() { ACCENT } else { TEXT };
    painter.text(
        egui::pos2(rect.left() + 3.0, poster_rect.bottom() + 4.0),
        Align2::LEFT_TOP,
        &card.title,
        FontId::proportional(13.0),
        title_color,
    );
    resp.clicked()
}

/// Ein klickbarer Zeilen-Text (ohne Knopf-Rahmen), für Listen.
pub fn link_label(ui: &mut Ui, text: &str, strong: bool, size: f32) -> Response {
    let mut rich = RichText::new(text).size(size).color(TEXT);
    if strong {
        rich = rich.strong();
    }
    ui.add(egui::Label::new(rich).sense(Sense::click()))
}

/// Ein klickbarer Kartenstreifen für "Weiterschauen".
pub fn continue_card(
    ui: &mut Ui,
    posters: &mut Posters,
    entry: &crate::core::models::ProgressEntry,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(224.0, 74.0), Sense::click());
    let bg = if resp.hovered() {
        crate::theme::SURFACE_VARIANT
    } else {
        crate::theme::SURFACE
    };
    ui.painter().rect_filled(rect, Rounding::same(8.0), bg);
    let poster_rect = Rect::from_min_size(rect.min + vec2(6.0, 5.0), vec2(42.0, 64.0));
    posters.paint(ui, entry.poster.as_deref(), poster_rect, 6.0);
    let tx = rect.left() + 56.0;
    let clip = rect.shrink(2.0);
    let painter = ui.painter().with_clip_rect(clip);
    let title = entry.display_title();
    painter.text(
        egui::pos2(tx, rect.top() + 8.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(13.5),
        TEXT,
    );
    let sub = if entry.number > 0 {
        format!("S{} · E{} · {}", entry.season, entry.number, entry.title)
    } else {
        entry.title.clone()
    };
    painter.text(
        egui::pos2(tx, rect.top() + 28.0),
        Align2::LEFT_TOP,
        &sub,
        FontId::proportional(11.5),
        MUTED,
    );
    // Fortschrittsbalken
    let bar = Rect::from_min_size(egui::pos2(tx, rect.bottom() - 16.0), vec2(156.0, 4.0));
    painter.rect_filled(bar, Rounding::same(2.0), SURFACE_VARIANT);
    let filled = Rect::from_min_size(bar.min, vec2(bar.width() * entry.percent(), bar.height()));
    painter.rect_filled(filled, Rounding::same(2.0), ACCENT);
    resp.clicked()
}

/// Der HTML-entsperrte Text eines Titels für die Anzeige.
pub fn title_text(text: &str) -> String {
    text.trim().to_string()
}
