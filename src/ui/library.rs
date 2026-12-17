//! Meine Liste: Weiterschauen, Favoritenliste und neue Folgen.

use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Rounding, Sense, Ui, pos2, vec2};

use crate::app::App;
use crate::catalog::sources::Letters;
use crate::core::models::{Kind, ProgressEntry, WatchEntry};
use crate::data::{library_logic, new_episodes};
use crate::theme::{ACCENT, MUTED, SURFACE_VARIANT, TEXT};
use crate::ui::images::Posters;
use crate::ui::widgets::{self, letter_from_index, letter_index};

pub struct LibraryState {
    pub tab: usize,
    pub continue_filter: usize,
    pub continue_letter: Option<String>,
    pub continue_by_title: bool,
    pub filter: usize,
    pub letter: Option<String>,
    pub by_title: bool,
}

impl LibraryState {
    pub fn new() -> LibraryState {
        LibraryState {
            tab: 0,
            continue_filter: 0,
            continue_letter: None,
            continue_by_title: false,
            filter: 0,
            letter: None,
            by_title: false,
        }
    }
}

struct RowInfo<'a> {
    id: &'a str,
    poster: Option<&'a str>,
    title: &'a str,
    sub: &'a str,
    sub_color: Color32,
    progress: Option<f32>,
    reserve_right: f32,
}

/// Eine Listenzeile mit Poster, Titel, Untertitel und Balken. Gibt
/// (Klick auf die Zeile, volle Zeilenfläche) zurück.
fn row(ui: &mut Ui, posters: &mut Posters, info: RowInfo) -> (bool, Rect) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 90.0), Sense::hover());
    let left = Rect::from_min_max(
        rect.min,
        pos2((rect.max.x - info.reserve_right).max(rect.min.x + 80.0), rect.max.y),
    );
    let resp = ui.interact(left, ui.id().with(("row", info.id)), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(8.0), SURFACE_VARIANT);
    }
    let poster_rect = Rect::from_min_size(rect.min + vec2(6.0, 4.0), vec2(52.0, 78.0));
    posters.paint(ui, info.poster, poster_rect, 6.0);
    let tx = poster_rect.right() + 12.0;
    let clip = Rect::from_min_max(
        pos2(tx, rect.top()),
        pos2((left.right() - 6.0).max(tx + 20.0), rect.bottom()),
    );
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(
        pos2(tx, rect.top() + 10.0),
        Align2::LEFT_TOP,
        info.title,
        FontId::proportional(15.0),
        if resp.hovered() { ACCENT } else { TEXT },
    );
    painter.text(
        pos2(tx, rect.top() + 34.0),
        Align2::LEFT_TOP,
        info.sub,
        FontId::proportional(12.5),
        info.sub_color,
    );
    if let Some(pct) = info.progress {
        let bar = Rect::from_min_size(
            pos2(tx, rect.top() + 62.0),
            vec2((clip.width() - 12.0).max(60.0), 3.0),
        );
        painter.rect_filled(bar, Rounding::same(2.0), SURFACE_VARIANT);
        painter.rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * pct.clamp(0.0, 1.0), bar.height())),
            Rounding::same(2.0),
            ACCENT,
        );
    }
    (resp.clicked(), rect)
}

fn remove_button(ui: &mut Ui, rect: Rect) -> bool {
    let btn_rect = Rect::from_min_size(
        pos2(rect.max.x - 104.0, rect.center().y - 15.0),
        vec2(96.0, 30.0),
    );
    let btn = egui::Button::new(RichText::new("Entfernen").size(12.5).color(TEXT))
        .fill(SURFACE_VARIANT)
        .stroke(egui::Stroke::NONE)
        .rounding(Rounding::same(15.0));
    ui.put(btn_rect, btn).clicked()
}

fn letter_row(ui: &mut Ui, selected: Option<&str>) -> Option<Option<String>> {
    let labels = widgets::letter_labels();
    let index = letter_index(selected);
    let clicked = widgets::chip_flow(ui, &labels, Some(index), true)?;
    Some(letter_from_index(clicked))
}

impl App {
    pub fn ui_library(&mut self, ui: &mut Ui) {
        let snapshot = self.snapshot();
        let progress = snapshot.progress;
        let watchlist = snapshot.watchlist;
        let new_entries = self
            .new_entries
            .get(&self.settings.profile)
            .cloned()
            .unwrap_or_default();

        let all_continue = library_logic::started(&progress);
        let continue_counts = library_logic::continue_counts(&progress);
        let watch_counts = library_logic::watch_counts(&watchlist);
        let mut new_rows: Vec<WatchEntry> = watchlist
            .values()
            .filter(|it| new_entries.contains_key(&it.url))
            .cloned()
            .collect();
        new_rows.sort_by_key(|e| {
            std::cmp::Reverse(
                new_entries
                    .get(&e.url)
                    .map(|i| i.updated_at)
                    .unwrap_or(0),
            )
        });

        let tab_labels = vec![
            if all_continue.is_empty() {
                "Weiterschauen".to_string()
            } else {
                format!("Weiterschauen ({})", all_continue.len())
            },
            "Favoritenliste".to_string(),
            if new_rows.is_empty() {
                "Neue Folgen".to_string()
            } else {
                format!("Neue Folgen ({})", new_rows.len())
            },
        ];
        if let Some(i) = widgets::chip_flow(ui, &tab_labels, Some(self.lib_ui.tab), true) {
            self.lib_ui.tab = i;
        }
        ui.add_space(6.0);

        let mut open_title: Option<(String, Kind, Option<String>)> = None;
        let mut play_entry: Option<ProgressEntry> = None;
        let mut remove_progress: Option<String> = None;
        let mut remove_watch: Option<String> = None;

        let lib_ui = &mut self.lib_ui;
        let posters = &mut self.posters;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match lib_ui.tab {
                2 => {
                    if new_rows.is_empty() {
                        widgets::empty_box(ui, "Keine neuen Folgen.");
                    } else {
                        for entry in &new_rows {
                            let info = new_entries.get(&entry.url);
                            let label = match info {
                                Some(i) => new_episodes::label(i.count, i.season),
                                None => "Neue Folgen".to_string(),
                            };
                            let (clicked, _) = row(
                                ui,
                                posters,
                                RowInfo {
                                    id: &entry.url,
                                    poster: entry.poster.as_deref(),
                                    title: &entry.title,
                                    sub: &label,
                                    sub_color: ACCENT,
                                    progress: None,
                                    reserve_right: 12.0,
                                },
                            );
                            if clicked {
                                open_title = Some((
                                    entry.url.clone(),
                                    library_logic::kind_of(&entry.kind),
                                    entry.poster.clone(),
                                ));
                            }
                        }
                    }
                }
                1 => {
                    let mut labels = vec!["Alle".to_string()];
                    for kind in Kind::ALL {
                        labels.push(format!(
                            "{} ({})",
                            kind.label(),
                            watch_counts.get(&kind).copied().unwrap_or(0)
                        ));
                    }
                    if let Some(i) = widgets::chip_flow(ui, &labels, Some(lib_ui.filter), false) {
                        lib_ui.filter = i;
                    }
                    ui.add_space(4.0);
                    if let Some(pick) = letter_row(ui, lib_ui.letter.as_deref()) {
                        lib_ui.letter = pick;
                    }
                    if !watchlist.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Sortierung").size(13.5).strong().color(MUTED));
                        let sort_labels = vec![
                            "Zuletzt hinzugefügt".to_string(),
                            "Titel A–Z".to_string(),
                        ];
                        let selected = if lib_ui.by_title { 1 } else { 0 };
                        if let Some(i) = widgets::chip_flow(ui, &sort_labels, Some(selected), true) {
                            lib_ui.by_title = i == 1;
                        }
                    }
                    ui.add_space(6.0);

                    let picked_kind = if lib_ui.filter == 0 {
                        None
                    } else {
                        Kind::ALL.get(lib_ui.filter - 1).copied()
                    };
                    let list = library_logic::watchlist(
                        &watchlist,
                        picked_kind,
                        lib_ui.by_title,
                        lib_ui.letter.as_deref(),
                    );
                    if list.is_empty() {
                        let msg = if watchlist.is_empty() {
                            "Noch nichts in der Favoritenliste. Nutze den Favoriten-Knopf auf einer Detailseite."
                                .to_string()
                        } else if let Some(letter) = &lib_ui.letter {
                            format!(
                                "Unter „{}“ ist nichts in der Favoritenliste.",
                                Letters::label(letter)
                            )
                        } else {
                            "In dieser Kategorie ist nichts in der Favoritenliste.".to_string()
                        };
                        widgets::hint(ui, &msg);
                    } else {
                        for entry in &list {
                            let kind_label = library_logic::kind_of(&entry.kind).label();
                            let (clicked, rect) = row(
                                ui,
                                posters,
                                RowInfo {
                                    id: &entry.url,
                                    poster: entry.poster.as_deref(),
                                    title: &entry.title,
                                    sub: kind_label,
                                    sub_color: ACCENT,
                                    progress: None,
                                    reserve_right: 116.0,
                                },
                            );
                            if clicked {
                                open_title = Some((
                                    entry.url.clone(),
                                    library_logic::kind_of(&entry.kind),
                                    entry.poster.clone(),
                                ));
                            }
                            if remove_button(ui, rect) {
                                remove_watch = Some(entry.url.clone());
                            }
                        }
                    }
                }
                _ => {
                    let mut labels = vec!["Alle".to_string()];
                    for kind in Kind::ALL {
                        labels.push(format!(
                            "{} ({})",
                            kind.label(),
                            continue_counts.get(&kind).copied().unwrap_or(0)
                        ));
                    }
                    if let Some(i) =
                        widgets::chip_flow(ui, &labels, Some(lib_ui.continue_filter), false)
                    {
                        lib_ui.continue_filter = i;
                    }
                    ui.add_space(4.0);
                    if let Some(pick) = letter_row(ui, lib_ui.continue_letter.as_deref()) {
                        lib_ui.continue_letter = pick;
                    }
                    if !all_continue.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Sortierung").size(13.5).strong().color(MUTED));
                        let sort_labels = vec![
                            "Zuletzt gesehen".to_string(),
                            "Titel A–Z".to_string(),
                        ];
                        let selected = if lib_ui.continue_by_title { 1 } else { 0 };
                        if let Some(i) = widgets::chip_flow(ui, &sort_labels, Some(selected), true) {
                            lib_ui.continue_by_title = i == 1;
                        }
                    }
                    ui.add_space(6.0);

                    let picked_kind = if lib_ui.continue_filter == 0 {
                        None
                    } else {
                        Kind::ALL.get(lib_ui.continue_filter - 1).copied()
                    };
                    let list = library_logic::visible(
                        &progress,
                        picked_kind,
                        lib_ui.continue_letter.as_deref(),
                        lib_ui.continue_by_title,
                    );
                    if list.is_empty() {
                        let msg = if all_continue.is_empty() {
                            "Noch nichts angefangen.".to_string()
                        } else if let Some(letter) = &lib_ui.continue_letter {
                            format!(
                                "Unter „{}“ ist nichts in Weiterschauen.",
                                Letters::label(letter)
                            )
                        } else if let Some(kind) = picked_kind {
                            format!("In {} ist nichts in Weiterschauen.", kind.label())
                        } else {
                            "Kein Treffer in Weiterschauen.".to_string()
                        };
                        widgets::hint(ui, &msg);
                    } else {
                        for entry in &list {
                            let sub = if entry.number > 0 {
                                format!("S{} · E{} · {}", entry.season, entry.number, entry.title)
                            } else {
                                entry.title.clone()
                            };
                            let title = entry.display_title();
                            let (clicked, rect) = row(
                                ui,
                                posters,
                                RowInfo {
                                    id: &entry.key,
                                    poster: entry.poster.as_deref(),
                                    title,
                                    sub: &sub,
                                    sub_color: MUTED,
                                    progress: Some(entry.percent()),
                                    reserve_right: 116.0,
                                },
                            );
                            if clicked {
                                play_entry = Some(entry.clone());
                            }
                            if remove_button(ui, rect) {
                                remove_progress = Some(entry.key.clone());
                            }
                        }
                    }
                }
            });

        if let Some(key) = remove_progress {
            self.snapshot_mut().progress.remove(&key);
            self.commit_library();
        }
        if let Some(url) = remove_watch {
            self.snapshot_mut().watchlist.remove(&url);
            self.commit_library();
            let profile = self.settings.profile.clone();
            self.new_episodes.remove(&profile, &url);
            self.new_entries = self.new_episodes.entries();
        }
        if let Some((url, kind, poster)) = open_title {
            self.navigate_detail_raw(&url, kind, poster);
        } else if let Some(entry) = play_entry {
            self.play_progress(&entry);
        }
    }
}

