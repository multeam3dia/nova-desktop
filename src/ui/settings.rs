//! Einstellungen: Wiedergabe, Allgemein, Sicherung und Diagnose.

use std::path::Path;

use eframe::egui::{self, RichText, Ui};

use crate::app::App;
use crate::core::models::{Settings, SubtitleOptions};
use crate::data::new_episodes::{CheckInterval, CheckMode};
use crate::data::{backup, diagnose, profiles};
use crate::store::now_ms;
use crate::theme::MUTED;
use crate::ui::widgets;

pub const CAT_PLAYBACK: usize = 0;
pub const CAT_GENERAL: usize = 1;
pub const CAT_BACKUP: usize = 2;
pub const CAT_INFO: usize = 3;

pub struct SettingsState {
    pub category: usize,
    pub new_profile: String,
    pub profile_note: Option<String>,
    pub backup_note: Option<String>,
    pub import_path: String,
    pub diagnose_note: Option<String>,
    pub diagnose_version: u32,
}

impl SettingsState {
    pub fn new() -> SettingsState {
        SettingsState {
            category: CAT_PLAYBACK,
            new_profile: String::new(),
            profile_note: None,
            backup_note: None,
            import_path: String::new(),
            diagnose_note: None,
            diagnose_version: 0,
        }
    }
}

fn divider(ui: &mut Ui) {
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);
}

fn choice_chips(ui: &mut Ui, labels: &[String], selected: usize) -> Option<usize> {
    widgets::chip_flow(ui, labels, Some(selected), true)
}

impl App {
    pub fn ui_settings(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let categories = vec![
            "Wiedergabe".to_string(),
            "Allgemein".to_string(),
            "Sicherung".to_string(),
            "Diagnose & Info".to_string(),
        ];
        if let Some(i) = widgets::chip_flow(ui, &categories, Some(self.settings_ui.category), true) {
            self.settings_ui.category = i;
        }
        ui.add_space(6.0);

        // Aktionen, die erst nach dem Zeichnen angewendet werden.
        let mut create_backup = false;
        let mut read_backup_path: Option<String> = None;
        let mut copy_log = false;
        let mut clear_log = false;
        let mut add_profile = false;
        let mut pick_profile: Option<String> = None;

        let category = self.settings_ui.category;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match category {
                    CAT_PLAYBACK => self.settings_playback(ui),
                    CAT_GENERAL => {
                        self.settings_general(ui, &mut add_profile, &mut pick_profile);
                    }
                    CAT_BACKUP => {
                        self.settings_backup(ui, &mut create_backup, &mut read_backup_path);
                    }
                    _ => self.settings_info(ui, &mut copy_log, &mut clear_log),
                }
            });

        if let Some(profile) = pick_profile {
            if profile != self.settings.profile {
                self.settings.profile = profile;
                self.library.ensure_profiles(&self.settings.profiles);
                self.commit_settings();
                self.commit_library();
            }
        }
        if add_profile {
            let list = self.settings.profiles.clone();
            if let Some(name) = profiles::new_name(&list, &self.settings_ui.new_profile) {
                self.settings.profiles.push(name.clone());
                self.settings.profile = name;
                self.settings_ui.new_profile.clear();
                self.settings_ui.profile_note = None;
                self.library.ensure_profiles(&self.settings.profiles);
                self.commit_settings();
                self.commit_library();
            } else {
                self.settings_ui.profile_note = Some(
                    "Name fehlt, ist zu lang, schon vergeben oder die Liste ist voll."
                        .to_string(),
                );
            }
        }
        if create_backup {
            let snap = self.snapshot();
            let now = now_ms();
            let text = backup::encode(
                &snap.progress,
                &snap.watchlist,
                now,
                Some(backup::settings_of(&self.settings)),
            );
            let name = backup::file_name(now);
            let dir = self.paths.backups_dir();
            let mut path = dir.join(&name);
            if path.exists() {
                let stem = name.trim_end_matches(".json");
                for n in 2..=99 {
                    let candidate = dir.join(format!("{stem}-{n}.json"));
                    if !candidate.exists() {
                        path = candidate;
                        break;
                    }
                }
            }
            let ok = std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&path, text).is_ok();
            self.settings_ui.backup_note = Some(if ok {
                format!("Sicherung gespeichert: {}", path.display())
            } else {
                "Die Sicherung konnte nicht geschrieben werden.".to_string()
            });
        }
        if let Some(raw) = read_backup_path {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                self.settings_ui.backup_note = Some("Bitte einen Pfad angeben.".to_string());
            } else {
                let note = self.import_backup(Path::new(trimmed));
                self.settings_ui.backup_note = Some(note);
            }
        }
        if copy_log {
            let text = diagnose::dump();
            let text = if text.trim().is_empty() {
                "Kein Protokoll vorhanden.".to_string()
            } else {
                text
            };
            ctx.copy_text(text);
            self.settings_ui.diagnose_note = Some("Protokoll kopiert.".to_string());
        }
        if clear_log {
            diagnose::clear();
            self.settings_ui.diagnose_version += 1;
            self.settings_ui.diagnose_note = Some("Protokoll geleert.".to_string());
        }
    }

    fn settings_playback(&mut self, ui: &mut Ui) {
        let mut changed = false;
        let s = &mut self.settings;

        widgets::section_title(ui, "Tonspur");
        widgets::hint(
            ui,
            "Die App wählt zuerst eine Spur, die diesen Text enthält. Pro Folge wird die erste passende Spur genommen.",
        );
        let tracks: Vec<String> = Settings::TRACKS.iter().map(|s| s.to_string()).collect();
        let index = Settings::TRACKS
            .iter()
            .position(|t| t.eq_ignore_ascii_case(&s.track))
            .unwrap_or(0);
        if let Some(i) = choice_chips(ui, &tracks, index) {
            s.track = tracks[i].clone();
            changed = true;
        }

        divider(ui);
        widgets::section_title(ui, "Untertitel");
        widgets::hint(
            ui,
            "Größe, Kontur, Hintergrund und Position der Untertitel im Player. Welche Untertitel es gibt, hängt vom Video ab.",
        );
        let sizes: Vec<String> = SubtitleOptions::SIZES.iter().map(|s| s.to_string()).collect();
        let index = SubtitleOptions::SIZES
            .iter()
            .position(|t| t.eq_ignore_ascii_case(&s.subtitle_size))
            .unwrap_or(2);
        if let Some(i) = choice_chips(ui, &sizes, index) {
            s.subtitle_size = sizes[i].clone();
            changed = true;
        }
        widgets::hint(
            ui,
            "Hintergrund: Ein dunkler Kasten hinter dem Text macht ihn besser lesbar.",
        );
        let options: Vec<String> = ["An", "Aus"].iter().map(|s| s.to_string()).collect();
        if let Some(i) = choice_chips(ui, &options, if s.subtitle_background { 0 } else { 1 }) {
            s.subtitle_background = i == 0;
            changed = true;
        }
        widgets::hint(
            ui,
            "Kontur: Eine dunkle Linie um die Buchstaben hält sie auf hellen Szenen lesbar.",
        );
        if let Some(i) = choice_chips(ui, &options, if s.subtitle_outline { 0 } else { 1 }) {
            s.subtitle_outline = i == 0;
            changed = true;
        }
        widgets::hint(
            ui,
            "Position: Unten wie gewohnt oder höher in der Mitte des Bildes.",
        );
        let positions: Vec<String> = SubtitleOptions::POSITIONS
            .iter()
            .map(|p| p.to_string())
            .collect();
        let index = SubtitleOptions::POSITIONS
            .iter()
            .position(|t| t.eq_ignore_ascii_case(&s.subtitle_position))
            .unwrap_or(0);
        if let Some(i) = choice_chips(ui, &positions, index) {
            s.subtitle_position = positions[i].clone();
            changed = true;
        }

        divider(ui);
        widgets::section_title(ui, "Anbieter");
        widgets::hint(ui, "Wird bevorzugt, wenn eine Folge mehrere Quellen hat.");
        let hosters: Vec<String> = Settings::HOSTERS.iter().map(|s| s.to_string()).collect();
        let index = Settings::HOSTERS
            .iter()
            .position(|t| t.eq_ignore_ascii_case(&s.hoster))
            .unwrap_or(0);
        if let Some(i) = choice_chips(ui, &hosters, index) {
            s.hoster = hosters[i].clone();
            changed = true;
        }

        divider(ui);
        widgets::section_title(ui, "Autoplay");
        widgets::hint(
            ui,
            "Startet nach dem Ende einer Folge die nächste Folge der gleichen Staffel.",
        );
        if let Some(i) = choice_chips(ui, &options, if s.autoplay_next { 0 } else { 1 }) {
            s.autoplay_next = i == 0;
            changed = true;
        }
        widgets::hint(
            ui,
            "Nächste Staffel: Startet am Ende der letzten Folge einer Staffel die nächste Staffel. Bei Aus passiert nichts.",
        );
        if let Some(i) = choice_chips(ui, &options, if s.autoplay_next_season { 0 } else { 1 }) {
            s.autoplay_next_season = i == 0;
            changed = true;
        }

        divider(ui);
        widgets::section_title(ui, "Nachtmodus");
        widgets::hint(
            ui,
            "Hebt leise Stimmen an und senkt laute Actionszenen ab. Gilt für die nächste Wiedergabe.",
        );
        if let Some(i) = choice_chips(ui, &options, if s.night_audio { 0 } else { 1 }) {
            s.night_audio = i == 0;
            changed = true;
        }

        divider(ui);
        widgets::section_title(ui, "Player");
        widgets::hint(
            ui,
            "Nova nutzt mpv (unter Windows eingebettet im Nova-Fenster), sonst VLC oder das Standard-Programm. Fehlt mpv, fragt Nova beim Abspielen nach dem Pfad oder bietet die offizielle Download-Seite an.",
        );
        widgets::hint(ui, &crate::player::backend_info_with(Some(&s.mpv_path)));

        if changed {
            self.commit_settings();
        }
    }

    fn settings_general(&mut self, ui: &mut Ui, add_profile: &mut bool, pick_profile: &mut Option<String>) {
        let mut changed = false;
        widgets::section_title(ui, "Neue Folgen");
        widgets::hint(
            ui,
            "Prüft die Favoritenliste auf neue Folgen. Beim App-Start wird immer einmal geprüft, unabhängig von dieser Einstellung.",
        );
        let modes: Vec<String> = CheckMode::ALL.iter().map(|m| m.label().to_string()).collect();
        let current = CheckMode::parse(Some(&self.settings.new_episodes_check));
        let index = CheckMode::ALL.iter().position(|m| *m == current).unwrap_or(0);
        if let Some(i) = choice_chips(ui, &modes, index) {
            self.settings.new_episodes_check = CheckMode::ALL[i].name().to_string();
            changed = true;
        }
        widgets::hint(
            ui,
            "Im Hintergrund prüft Nova regelmäßig, solange die App läuft. Mehr Titel in der Favoritenliste brauchen mehr Daten. Ein größerer Abstand spart Daten.",
        );
        widgets::hint(
            ui,
            &format!(
                "Abstand zwischen zwei Prüfungen: {} Stunden",
                self.settings.new_episodes_hours
            ),
        );
        ui.horizontal(|ui| {
            if ui.add(crate::theme::tonal_button("-")).clicked() {
                self.settings.new_episodes_hours =
                    CheckInterval::clamp(self.settings.new_episodes_hours - 1);
                changed = true;
            }
            ui.label(
                RichText::new(format!("{} Stunden", self.settings.new_episodes_hours))
                    .size(14.5),
            );
            if ui.add(crate::theme::tonal_button("+")).clicked() {
                self.settings.new_episodes_hours =
                    CheckInterval::clamp(self.settings.new_episodes_hours + 1);
                changed = true;
            }
        });

        divider(ui);
        widgets::section_title(ui, "Profile");
        widgets::hint(
            ui,
            "Jedes Profil hat eine eigene Favoritenliste und einen eigenen Fortschritt. Der Umschalter gilt sofort für die ganze App.",
        );
        let ids = self.settings.profiles.clone();
        let labels: Vec<String> = ids.iter().map(|id| profiles::label(id)).collect();
        let index = ids
            .iter()
            .position(|id| *id == self.settings.profile)
            .unwrap_or(0);
        if let Some(i) = choice_chips(ui, &labels, index) {
            if let Some(id) = ids.get(i) {
                *pick_profile = Some(id.clone());
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 110.0).max(140.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.settings_ui.new_profile)
                    .hint_text("Neues Profil (Name)")
                    .desired_width(width),
            );
            if ui.add(crate::theme::tonal_button("Anlegen")).clicked() {
                *add_profile = true;
            }
        });
        if let Some(note) = &self.settings_ui.profile_note {
            widgets::hint(ui, note);
        }
        if changed {
            self.commit_settings();
        }
    }

    fn settings_backup(&mut self, ui: &mut Ui, create_backup: &mut bool, read_backup: &mut Option<String>) {
        widgets::section_title(ui, "Sicherung");
        widgets::hint(
            ui,
            &format!(
                "Erstellt eine Datei mit Favoritenliste und Fortschritt des Profils „{}“ sowie den Einstellungen. Beim Einlesen werden die Einträge zusammengeführt: neuere Stände gewinnen, ältere bleiben draußen. Einstellungen aus der Datei ersetzen die vorhandenen Werte.",
                profiles::label(&self.settings.profile)
            ),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add(crate::theme::tonal_button("Sicherung erstellen")).clicked() {
                *create_backup = true;
            }
        });
        widgets::hint(
            ui,
            &format!(
                "Ordner: {}",
                self.paths.backups_dir().display()
            ),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 140.0).max(160.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.settings_ui.import_path)
                    .hint_text("Pfad zur Sicherung (oder Datei hierher ziehen)")
                    .desired_width(width),
            );
            if ui.add(crate::theme::tonal_button("Sicherung einlesen")).clicked() {
                *read_backup = Some(self.settings_ui.import_path.clone());
            }
        });
        if let Some(note) = &self.settings_ui.backup_note {
            widgets::hint(ui, note);
        }
    }

    fn settings_info(&mut self, ui: &mut Ui, copy_log: &mut bool, clear_log: &mut bool) {
        let dump = diagnose::dump();
        widgets::section_title(ui, "Diagnose");
        widgets::hint(
            ui,
            "Fehlerprotokoll der letzten Zeit. Links und Zugangsdaten werden ausgeblendet. Ein Absturz wird beim nächsten Start angezeigt.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui.add(crate::theme::tonal_button("Protokoll kopieren")).clicked() {
                *copy_log = true;
            }
            if ui.add(crate::theme::tonal_button("Protokoll leeren")).clicked() {
                *clear_log = true;
            }
        });
        if let Some(note) = &self.settings_ui.diagnose_note {
            widgets::hint(ui, note);
        }
        if dump.trim().is_empty() {
            widgets::hint(ui, "Kein Protokoll vorhanden.");
        } else {
            let lines: Vec<&str> = dump.lines().collect();
            let start = lines.len().saturating_sub(40);
            let text = lines[start..].join("\n");
            egui::Frame::none()
                .fill(crate::theme::SURFACE)
                .rounding(egui::Rounding::same(8.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(text)
                                .monospace()
                                .size(11.5)
                                .color(MUTED),
                        )
                        .wrap(),
                    );
                });
        }

        divider(ui);
        widgets::section_title(ui, "Über die App");
        widgets::hint(
            ui,
            "Nova zeigt drei Kataloge: Filme, Serien und Anime. Alle Angaben kommen aus öffentlich abrufbaren Seiten. Die App speichert nur Fortschritt und Favoritenliste auf diesem Gerät.",
        );
        widgets::hint(
            ui,
            "Desktop-Fassung: Die Wiedergabe läuft im externen Player (mpv oder VLC).",
        );
    }
}
