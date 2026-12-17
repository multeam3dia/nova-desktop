//! Der Anwendungszustand: Einstellungen, Bibliothek, Navigation und
//! Hintergrundarbeiten. Die Oberfläche liegt in `ui/`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;

use eframe::egui;

use crate::catalog::sources;
use crate::core::models::{
    Card, Kind, LibrarySnapshot, NewEpisodeInfo, ProgressEntry, Settings, WatchEntry,
};
use crate::core::net::Net;
use crate::data::backup;
use crate::data::cache::ContentCache;
use crate::data::diagnose;
use crate::data::library_logic;
use crate::data::new_episodes::{self, CheckInterval, CheckMode, NewEpisodesStore};
use crate::data::search_history;
use crate::store::{self, now_ms, LibraryFile, Paths};
use crate::theme;
use crate::ui::detail::DetailState;
use crate::ui::home::HomeState;
use crate::ui::images::Posters;
use crate::ui::library::LibraryState;
use crate::ui::player::PlayerState;
use crate::ui::settings::SettingsState;
use crate::update::{self, UpdateInfo};

/// Angaben für den Player: welche Folge oder welcher Film läuft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerArgs {
    pub url: String,
    pub kind: Kind,
    pub title: String,
    pub show_title: String,
    pub poster: Option<String>,
    pub season: i32,
    pub number: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Library,
    Settings,
    Detail {
        url: String,
        kind: Kind,
        poster: Option<String>,
    },
    Player(PlayerArgs),
}

/// Stand des laufenden Updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Downloading,
    Failed(String),
}

pub struct UpdateInstall {
    pub phase: UpdatePhase,
    pub rx: Option<Receiver<Result<PathBuf, String>>>,
}

impl Route {
    pub fn is_main(&self) -> bool {
        matches!(self, Route::Home | Route::Library | Route::Settings)
    }
}

pub struct App {
    pub paths: Paths,
    pub net: Net,
    pub settings: Settings,
    pub library: LibraryFile,
    pub cache: Arc<ContentCache>,
    pub new_episodes: Arc<NewEpisodesStore>,
    pub new_entries: BTreeMap<String, BTreeMap<String, NewEpisodeInfo>>,
    pub posters: Posters,
    pub route: Route,
    pub history: Vec<Route>,
    pub home: HomeState,
    pub detail: Option<DetailState>,
    pub lib_ui: LibraryState,
    pub settings_ui: SettingsState,
    pub player: Option<PlayerState>,
    pub start_checked: HashSet<String>,
    pub check_rx: Option<Receiver<(String, i32)>>,
    /// Natives Fenster-Handle (Windows: HWND), damit mpv eingebettet laufen kann.
    pub window_handle: Option<u64>,
    /// Neueste Version, falls sie neuer als die laufende ist.
    pub update: Option<UpdateInfo>,
    /// Update-Hinweis in dieser Sitzung ausgeblendet.
    pub update_dismissed: bool,
    pub update_rx: Option<Receiver<Option<UpdateInfo>>>,
    /// Laufender Download oder Fehler beim automatischen Update.
    pub update_install: Option<UpdateInstall>,
    /// True, solange das Fenster für die Wiedergabe im Vollbild ist.
    pub window_fullscreen: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme::setup(&cc.egui_ctx);
        update::cleanup_old();
        let paths = Paths::new();
        let settings = store::load_settings(&paths);
        let library = store::load_library(&paths, &settings.profiles);
        diagnose::init_crash_file(paths.file("nova-crash.txt"));
        let net = Net::http();
        let cache = store::make_cache(&paths);
        let new_episodes = store::make_new_episodes(&paths);
        let new_entries = new_episodes.entries();
        let posters = Posters::new(net.clone());
        let (update_tx, update_rx) = channel();
        let update_ctx = cc.egui_ctx.clone();
        thread::spawn(move || {
            let info = update::check_latest();
            let _ = update_tx.send(info);
            update_ctx.request_repaint();
        });
        App {
            paths,
            net,
            settings,
            library,
            cache,
            new_episodes,
            new_entries,
            posters,
            route: Route::Home,
            history: Vec::new(),
            home: HomeState::new(Kind::MOVIE),
            detail: None,
            lib_ui: LibraryState::new(),
            settings_ui: SettingsState::new(),
            player: None,
            start_checked: HashSet::new(),
            check_rx: None,
            window_handle: None,
            update: None,
            update_dismissed: false,
            update_rx: Some(update_rx),
            update_install: None,
            window_fullscreen: false,
        }
    }

    /// Kopie von Fortschritt und Favoritenliste des aktiven Profils.
    pub fn snapshot(&self) -> LibrarySnapshot {
        self.library
            .profiles
            .get(&self.settings.profile)
            .cloned()
            .unwrap_or_default()
    }

    pub fn snapshot_mut(&mut self) -> &mut LibrarySnapshot {
        let profile = self.settings.profile.clone();
        self.library.profiles.entry(profile).or_default()
    }

    pub fn commit_library(&self) {
        store::save_library(&self.paths, &self.library);
    }

    pub fn commit_settings(&self) {
        store::save_settings(&self.paths, &self.settings);
    }

    /// True, während mpv eingebettet im Vollbild läuft. Dann zeigt Nova nur
    /// das Bild und die eigene Steuerleiste; sie kommt zurück, sobald der
    /// Player beendet ist. Eigene Player-Fenster (VLC, mpv ohne Einbettung)
    /// behalten ihre eigene Steuerung und Novas normale Oberfläche.
    pub fn player_fullscreen(&self) -> bool {
        match &self.player {
            Some(p) => {
                p.embedded
                    && p.backend == Some(crate::player::Backend::Mpv)
                    && !p.ended
                    && !p.stopped
                    && !p.needs_player
                    && matches!(p.status, crate::ui::player::PlayStatus::Ready { .. })
            }
            None => false,
        }
    }

    pub fn new_count(&self) -> usize {
        self.new_entries
            .get(&self.settings.profile)
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub fn remember_search(&mut self, scope: i32, text: &str) {
        let key = scope.to_string();
        let existing = self.settings.searches.get(&key).cloned().unwrap_or_default();
        let next = search_history::add(existing, text);
        if next.is_empty() {
            self.settings.searches.remove(&key);
        } else {
            self.settings.searches.insert(key, next);
        }
        self.commit_settings();
    }

    pub fn clear_search_history(&mut self, scope: i32) {
        self.settings.searches.remove(&scope.to_string());
        self.commit_settings();
    }

    /// Ein geöffneter Titel gilt als gesehen: der Hinweis auf neue Folgen fällt weg.
    pub fn new_episodes_seen(&mut self, url: &str) {
        let profile = self.settings.profile.clone();
        self.new_episodes.remove(&profile, url);
        self.new_entries = self.new_episodes.entries();
    }

    pub fn navigate_detail(&mut self, card: &Card) {
        self.stop_player();
        let route = Route::Detail {
            url: card.url.clone(),
            kind: card.kind,
            poster: card.poster.clone(),
        };
        self.detail = Some(DetailState::new(card.url.clone(), card.kind, card.poster.clone()));
        self.history.push(self.route.clone());
        self.route = route;
        self.new_episodes_seen(&card.url);
    }

    pub fn navigate_detail_raw(&mut self, url: &str, kind: Kind, poster: Option<String>) {
        self.stop_player();
        let route = Route::Detail {
            url: url.to_string(),
            kind,
            poster: poster.clone(),
        };
        self.detail = Some(DetailState::new(url.to_string(), kind, poster));
        self.history.push(self.route.clone());
        self.route = route;
        self.new_episodes_seen(url);
    }

    pub fn navigate_player(&mut self, args: PlayerArgs) {
        self.stop_player();
        self.player = Some(PlayerState::new(args.clone()));
        self.history.push(self.route.clone());
        self.route = Route::Player(args);
    }

    pub fn play_progress(&mut self, entry: &ProgressEntry) {
        self.navigate_player(PlayerArgs {
            url: entry.url.clone(),
            kind: Kind::parse(&entry.kind),
            title: entry.title.clone(),
            show_title: entry.show_title.clone(),
            poster: entry.poster.clone(),
            season: entry.season,
            number: entry.number,
        });
    }

    pub fn go_back(&mut self) {
        if matches!(self.route, Route::Player(_)) {
            self.stop_player();
        }
        self.player = None;
        if let Some(prev) = self.history.pop() {
            if !matches!(prev, Route::Detail { .. } | Route::Player(_)) {
                self.detail = None;
            }
            self.route = prev;
        }
    }

    pub fn go_main(&mut self, route: Route) {
        self.stop_player();
        self.detail = None;
        self.history.clear();
        self.route = route;
    }

    /// Übernimmt eine Sicherungsdatei in das aktuelle Profil. Gibt den Text
    /// für die Rückmeldung zurück.
    pub fn import_backup(&mut self, path: &Path) -> String {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(_) => return "Die Datei konnte nicht gelesen werden.".to_string(),
        };
        let Some(backup) = backup::parse(&text) else {
            return "Die Datei ist keine gültige Sicherung.".to_string();
        };
        let (progress_count, watch_count) = {
            let snap = self.snapshot_mut();
            let progress = backup::merge_progress(&snap.progress, &backup.progress);
            let watch = backup::merge_watchlist(&snap.watchlist, &backup.watchlist);
            let counts = (progress.len(), watch.len());
            for entry in progress {
                snap.progress.insert(entry.key.clone(), entry);
            }
            for entry in watch {
                snap.watchlist.insert(entry.url.clone(), entry);
            }
            counts
        };
        self.commit_library();
        let mut setting_note = String::new();
        if let Some(bs) = &backup.settings {
            let applied = backup::apply_backup(&mut self.settings, bs);
            if applied > 0 {
                self.settings = self.settings.clone().normalized();
                self.library.ensure_profiles(&self.settings.profiles);
                self.commit_settings();
                self.commit_library();
                setting_note = format!(" {applied} Einstellungen übernommen.");
            }
        }
        format!(
            "Übernommen: {progress_count} Fortschritte und {watch_count} Titel in der Favoritenliste.{setting_note}"
        )
    }

    fn new_episodes_tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.check_rx {
            match rx.try_recv() {
                Ok((profile, changed)) => {
                    self.check_rx = None;
                    self.new_episodes.set_last_check_at(&profile, now_ms());
                    self.new_entries = self.new_episodes.entries();
                    diagnose::log(
                        "NeueFolgen",
                        &format!("Prüfung abgeschlossen: {changed} Titel mit neuen Folgen"),
                    );
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.check_rx = None;
                }
            }
        }
        if self.check_rx.is_some() {
            return;
        }

        let profile = self.settings.profile.clone();
        let mode = CheckMode::parse(Some(&self.settings.new_episodes_check));
        let hours = self.settings.new_episodes_hours;
        let first_this_run = self.start_checked.insert(profile.clone());
        let now = now_ms();
        let last = self.new_episodes.last_check_at(&profile);
        let due = first_this_run
            || (mode != CheckMode::Off && CheckInterval::is_due(last, now, hours));
        if !due {
            return;
        }
        let watchlist: Vec<WatchEntry> = self.snapshot().watchlist.values().cloned().collect();
        if watchlist.is_empty() {
            self.new_episodes.set_last_check_at(&profile, now);
            self.new_entries = self.new_episodes.entries();
            return;
        }
        let net = self.net.clone();
        let cache = self.cache.clone();
        let store = self.new_episodes.clone();
        let profile2 = profile.clone();
        let (tx, rx) = channel();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let changed = new_episodes::check(
                &profile2,
                &watchlist,
                &cache,
                &store,
                &|kind, url| sources::of(kind).details(&net, url),
                &|kind, url| sources::of(kind).episodes(&net, url),
            );
            let _ = tx.send((profile2, changed));
            ctx2.request_repaint();
        });
        self.check_rx = Some(rx);
    }

    /// Lädt die neue Version herunter und tauscht sie gegen die laufende aus.
    pub fn start_update_install(&mut self, ctx: &egui::Context) {
        if self.update_install.is_some() {
            return;
        }
        let Some(info) = self.update.clone() else {
            return;
        };
        let Some(asset) = info.download_asset().cloned() else {
            crate::player::open_url(&info.url);
            return;
        };
        let dest = std::env::temp_dir().join(format!("nova-update-{}.bin", std::process::id()));
        let _ = std::fs::remove_file(&dest);
        let (tx, rx) = channel();
        let ctx2 = ctx.clone();
        thread::spawn(move || {
            let res = update::download_file(&asset.url, &dest)
                .map(|_| dest.clone())
                .map_err(|e| {
                    let _ = std::fs::remove_file(&dest);
                    e
                });
            let _ = tx.send(res);
            ctx2.request_repaint();
        });
        self.update_install = Some(UpdateInstall {
            phase: UpdatePhase::Downloading,
            rx: Some(rx),
        });
    }

    fn set_update_failed(&mut self, message: String) {
        self.update_install = Some(UpdateInstall {
            phase: UpdatePhase::Failed(message),
            rx: None,
        });
    }

    fn update_tick(&mut self, ctx: &egui::Context) {
        // Ergebnis der Versionsprüfung
        if let Some(rx) = &self.update_rx {
            match rx.try_recv() {
                Ok(info) => {
                    self.update = info;
                    self.update_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.update_rx = None;
                }
            }
        }
        // Ergebnis des Downloads
        let state = match self.update_install.as_ref().and_then(|u| u.rx.as_ref()) {
            Some(rx) => rx.try_recv(),
            None => return,
        };
        match state {
            Ok(Ok(downloaded)) => {
                if let Some(install) = &mut self.update_install {
                    install.rx = None;
                }
                match update::apply_downloaded(&downloaded) {
                    Ok(exe) => {
                        let _ = std::fs::remove_file(&downloaded);
                        match update::launch(&exe) {
                            Ok(()) => {
                                self.update_install = None;
                                self.stop_player();
                                self.commit_library();
                                self.commit_settings();
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(e) => self.set_update_failed(e),
                        }
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&downloaded);
                        self.set_update_failed(e);
                    }
                }
            }
            Ok(Err(e)) => self.set_update_failed(e),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.set_update_failed(
                "Der Download wurde unerwartet beendet.".to_string(),
            ),
        }
    }

    fn handle_dropped(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        let Some(path) = dropped.first() else {
            return;
        };
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false);
        if !is_json {
            return;
        }
        let note = self.import_backup(path);
        self.go_main(Route::Settings);
        self.settings_ui.category = crate::ui::settings::CAT_BACKUP;
        self.settings_ui.backup_note = Some(note);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if self.window_handle.is_none() {
                self.window_handle = _frame.window_handle().ok().and_then(|h| match h.as_raw() {
                    RawWindowHandle::Win32(win) => Some(win.hwnd.get() as u64),
                    _ => None,
                });
            }
        }
        self.update_tick(ctx);
        self.new_episodes_tick(ctx);
        // Tastatur im Vollbild: Leertaste Pause, Pfeile spulen und
        // Lautstaerke, q/Esc beendet die Wiedergabe.
        if self.player_fullscreen() {
            let (space, left, right, up, down, quit) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Q),
                )
            });
            if quit {
                self.close_player_early();
            } else {
                if space {
                    self.player_toggle_pause();
                }
                if left {
                    self.player_seek_relative(-5.0);
                }
                if right {
                    self.player_seek_relative(5.0);
                }
                if up {
                    self.player_volume_step(5);
                }
                if down {
                    self.player_volume_step(-5);
                }
            }
        }
        self.player_tick(ctx);
        // Während der Wiedergabe geht das Fenster ins Vollbild: keine
        // Titelleiste, kein Rahmen, Taskleiste weg. Danach kommt das
        // normale Fenster mit Leiste zurück.
        let fullscreen = self.player_fullscreen();
        let actual = ctx.input(|i| i.viewport().fullscreen);
        if fullscreen != self.window_fullscreen || actual.is_some_and(|a| a != fullscreen) {
            if actual != Some(fullscreen) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
            }
            self.window_fullscreen = fullscreen;
        }
        self.posters.poll(ctx);
        self.handle_dropped(ctx);
        crate::ui::render(self, ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_player();
        self.commit_library();
        self.commit_settings();
    }
}

/// Kleine Hilfe für Screens: öffnet eine Karte aus dem Raster.
pub fn card_kind_label(kind: Kind) -> &'static str {
    kind.single()
}

pub fn library_home_row(progress: &BTreeMap<String, ProgressEntry>, kind: Kind) -> Vec<ProgressEntry> {
    library_logic::home_row(progress, Some(kind))
}
