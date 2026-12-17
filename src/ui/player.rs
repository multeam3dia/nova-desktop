//! Player-Seite: Quelle auflösen, externen Player starten, Fortschritt und
//! Autoplay.

use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui};

use crate::app::{App, PlayerArgs, Route};
use crate::catalog::sources::{self, ContentSource};
use crate::core::errors::AppError;
use crate::core::models::{
    is_finished_position, unfinished_position, Episode, ProgressEntry, Settings, Stream,
    MANUAL_DURATION_MS,
};
use crate::core::net::Net;
use crate::data::{diagnose, library_logic};
use crate::player::{self, Backend, PlayerHandle, PlayerRequest};
use crate::store::now_ms;
use crate::theme::{MUTED, SURFACE, TEXT};
use crate::ui::widgets;

pub const AUTOPLAY_COUNTDOWN_SECONDS: u64 = 10;

pub enum PlayStatus {
    Loading,
    Ready { stream: Stream },
    Fail(String),
}

#[derive(Clone)]
pub struct NextTarget {
    pub url: String,
    pub title: String,
    pub season: i32,
    pub number: i32,
}

pub struct PlayerState {
    pub args: PlayerArgs,
    pub status: PlayStatus,
    pub attempt: u64,
    pub resolve_started: bool,
    pub resolve_rx: Option<Receiver<(u64, Result<Stream, String>)>>,
    pub handle: Option<PlayerHandle>,
    pub backend: Option<Backend>,
    /// Windows-Handle des eingebetteten mpv-Fensters, sobald gefunden.
    pub embed_child: Option<u64>,
    pub embedded: bool,
    pub needs_player: bool,
    pub force_fallback: bool,
    pub mpv_input: String,
    pub player_note: Option<String>,
    pub resume_ms: i64,
    pub last_save_ms: i64,
    pub ended: bool,
    /// Wiedergabe vom Nutzer geschlossen (q/Esc), nicht bis zum Ende.
    pub stopped: bool,
    pub next_up: Option<NextTarget>,
    pub next_deadline: Option<Instant>,
    pub next_rx: Option<Receiver<Option<Episode>>>,
}

impl PlayerState {
    pub fn new(args: PlayerArgs) -> PlayerState {
        PlayerState {
            args,
            status: PlayStatus::Loading,
            attempt: 0,
            resolve_started: false,
            resolve_rx: None,
            handle: None,
            backend: None,
            embed_child: None,
            embedded: false,
            needs_player: false,
            force_fallback: false,
            mpv_input: String::new(),
            player_note: None,
            resume_ms: 0,
            last_save_ms: 0,
            ended: false,
            stopped: false,
            next_up: None,
            next_deadline: None,
            next_rx: None,
        }
    }
}

fn spawn_resolve(
    ctx: &egui::Context,
    net: &Net,
    settings: Settings,
    args: PlayerArgs,
    run: u64,
) -> Receiver<(u64, Result<Stream, String>)> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(args.kind);
        let res = (|| -> Result<Stream, String> {
            let hosters = match source.hosters(&net, &args.url) {
                Ok(h) => h,
                Err(e) => {
                    diagnose::record("Player", &format!("{e:?}"));
                    return Err(e.user_message());
                }
            };
            if hosters.is_empty() {
                return Err("Kein Anbieter auf dieser Seite.".to_string());
            }
            let track = settings.track.to_lowercase();
            let preferred = settings.hoster.to_lowercase();
            let mut ordered = hosters;
            ordered.sort_by_key(|h| {
                (
                    if h.track_label.to_lowercase().contains(&track) {
                        0u8
                    } else {
                        1u8
                    },
                    if h.name.to_lowercase() == preferred {
                        0u8
                    } else {
                        1u8
                    },
                )
            });
            let mut last: Option<AppError> = None;
            for hoster in ordered {
                match source.resolve(&net, &hoster, &args.url) {
                    Ok(stream) => return Ok(stream),
                    Err(e) => last = Some(e),
                }
            }
            match last {
                Some(e) => {
                    diagnose::record("Player", &format!("{e:?}"));
                    Err(e.user_message())
                }
                None => Err("Kein Stream gefunden.".to_string()),
            }
        })();
        let _ = tx.send((run, res));
        ctx.request_repaint();
    });
    rx
}

fn season_from_url(season_url: &str) -> Option<i32> {
    let last = season_url.rsplit('/').next()?;
    let rest = last.strip_prefix("staffel-")?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i32>().ok()
}

/// Die nächste Folge der gleichen Staffel.
fn next_episode(net: &Net, source: &dyn ContentSource, page_url: &str, number: i32) -> Option<Episode> {
    let (season_url, _) = page_url.rsplit_once("/episode-")?;
    if season_url.trim().is_empty() {
        return None;
    }
    let season = season_from_url(season_url);
    let episodes = source.episodes(net, season_url).ok()?;
    episodes
        .into_iter()
        .filter(|e| season.map_or(true, |s| e.season == s))
        .filter(|e| e.number > number)
        .min_by_key(|e| e.number)
}

/// Die erste Folge der nächsten Staffel.
fn next_season_episode(
    net: &Net,
    source: &dyn ContentSource,
    page_url: &str,
    season: i32,
) -> Option<Episode> {
    if season <= 0 {
        return None;
    }
    let (season_url, _) = page_url.rsplit_once("/episode-")?;
    let (show_url, _) = season_url.rsplit_once("/staffel-")?;
    if show_url.trim().is_empty() || show_url == season_url {
        return None;
    }
    let details = source.details(net, show_url).ok()?;
    let (number, next) = details
        .seasons
        .into_iter()
        .filter_map(|s| {
            s.number
                .filter(|n| (*n as i32) > season)
                .map(|n| (n, s))
        })
        .min_by_key(|(n, _)| *n)?;
    let episodes = source.episodes(net, &next.url).ok()?;
    episodes
        .into_iter()
        .filter(|e| e.season as u32 == number)
        .min_by_key(|e| e.number)
}

fn spawn_next(
    ctx: &egui::Context,
    net: &Net,
    args: PlayerArgs,
    next_season: bool,
) -> Receiver<Option<Episode>> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(args.kind);
        let found = next_episode(&net, source, &args.url, args.number).or_else(|| {
            if next_season {
                next_season_episode(&net, source, &args.url, args.season)
            } else {
                None
            }
        });
        let _ = tx.send(found);
        ctx.request_repaint();
    });
    rx
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "ja"
    } else {
        "nein"
    }
}

fn player_state_summary(p: &PlayerState, fullscreen: bool) -> String {
    let status = match &p.status {
        PlayStatus::Loading => "lädt",
        PlayStatus::Ready { .. } => "bereit",
        PlayStatus::Fail(_) => "fehler",
    };
    let backend = p.backend.map(|b| b.label()).unwrap_or("unbekannt");
    let progress = p
        .handle
        .as_ref()
        .and_then(|h| h.read_progress())
        .map(|(pos, dur)| {
            format!(
                "{:.1} s / {:.1} s",
                pos.max(0) as f64 / 1000.0,
                dur.max(0) as f64 / 1000.0
            )
        })
        .unwrap_or_else(|| "unbekannt".to_string());
    format!(
        "Status: {status}; Backend: {backend}; eingebettet: {}; Vollbild: {}; Player aktiv: {}; mpv-Fenster: {}; Ende: {}; gestoppt: {}; Fortschritt: {progress}",
        yes_no(p.embedded),
        yes_no(fullscreen),
        yes_no(p.handle.is_some()),
        yes_no(p.embed_child.is_some()),
        yes_no(p.ended),
        yes_no(p.stopped),
    )
}

impl App {
    /// Schreibt den Player-Zustand für einen späteren Absturzbericht.
    pub(crate) fn publish_player_state(&self) {
        let text = match &self.player {
            None => "kein Player".to_string(),
            Some(p) => player_state_summary(p, self.player_fullscreen()),
        };
        diagnose::set_player_state(&text);
    }

    /// Beendet den laufenden Player und merkt sich den letzten Stand.
    pub fn stop_player(&mut self) {
        diagnose::set_last_action("Player stoppen");
        if let Some(mut p) = self.player.take() {
            if let Some(mut h) = p.handle.take() {
                if h.backend() == Backend::System {
                    // Das Standard-Programm ist schon wieder beendet; der
                    // Stream läuft außerhalb von Nova weiter.
                    diagnose::set_player_state("kein Player");
                    return;
                }
                if let Some((pos, dur)) = h.read_progress() {
                    if pos > 0 || dur > 0 {
                        if h.ended() && is_finished_position(pos, dur) {
                            self.write_progress_entry(&p.args, pos, dur);
                        } else {
                            self.write_progress_entry_unfinished(&p.args, pos, dur);
                        }
                    }
                }
                h.kill();
            }
        }
        diagnose::set_player_state("kein Player");
    }

    /// Beendet die Wiedergabe früh (Esc oder q im Vollbild) und merkt sich
    /// den Stand. Die Folge zählt dabei nicht als gesehen.
    pub fn close_player_early(&mut self) {
        diagnose::set_last_action("Player schließen (Esc/q)");
        let Some(args) = self.player.as_ref().map(|p| p.args.clone()) else {
            return;
        };
        let progress = self
            .player
            .as_ref()
            .and_then(|p| p.handle.as_ref())
            .and_then(|h| h.read_progress());
        if let Some((pos, dur)) = progress {
            if pos > 0 || dur > 0 {
                self.write_progress_entry_unfinished(&args, pos, dur);
            }
        }
        if let Some(p) = self.player.as_mut() {
            if let Some(mut h) = p.handle.take() {
                if h.backend() != Backend::System {
                    h.kill();
                }
            }
            p.embed_child = None;
            p.ended = false;
            p.stopped = true;
            p.next_up = None;
            p.next_deadline = None;
            p.next_rx = None;
        }
        self.publish_player_state();
    }

    fn write_progress_entry(&mut self, args: &PlayerArgs, pos: i64, dur: i64) {
        let entry = ProgressEntry {
            key: args.url.clone(),
            title: args.title.clone(),
            show_title: args.show_title.clone(),
            url: args.url.clone(),
            source: sources::of(args.kind).id().name().to_string(),
            kind: args.kind.name().to_string(),
            poster: args.poster.clone(),
            season: args.season,
            number: args.number,
            position_ms: pos,
            duration_ms: dur,
            updated_at: now_ms(),
        };
        let snap = self.snapshot_mut();
        snap.progress.insert(entry.key.clone(), entry);
        self.commit_library();
    }

    /// Speichert einen Stand, der nicht als gesehen zählt (z. B. Schließen
    /// kurz vor dem Ende). Die Position bleibt unter der Gesehen-Schwelle.
    fn write_progress_entry_unfinished(&mut self, args: &PlayerArgs, pos: i64, dur: i64) {
        let pos = unfinished_position(pos, dur);
        self.write_progress_entry(args, pos, dur);
    }

    fn resume_position(&self, url: &str) -> i64 {
        self.snapshot()
            .progress
            .get(url)
            .filter(|e| e.position_ms >= library_logic::MIN_PROGRESS_MS && !e.finished())
            .map(|e| e.position_ms)
            .unwrap_or(0)
    }

    fn save_progress_throttled(&mut self, pos: i64, dur: i64) {
        let Some(p) = self.player.as_ref() else {
            return;
        };
        let now = now_ms();
        if now - p.last_save_ms < 4000 {
            return;
        }
        let args = p.args.clone();
        if let Some(p) = self.player.as_mut() {
            p.last_save_ms = now;
        }
        self.write_progress_entry_unfinished(&args, pos, dur);
    }

    /// Startet die Suche nach einer Quelle neu (auch "Andere Quelle versuchen").
    pub fn start_resolve(&mut self, ctx: &egui::Context) {
        diagnose::set_last_action("Quelle suchen");
        let net = self.net.clone();
        let settings = self.settings.clone();
        let Some(p) = self.player.as_mut() else {
            return;
        };
        p.handle = None;
        p.embed_child = None;
        p.attempt += 1;
        let run = p.attempt;
        p.resolve_started = true;
        p.needs_player = false;
        p.player_note = None;
        p.status = PlayStatus::Loading;
        p.ended = false;
        p.stopped = false;
        p.next_up = None;
        p.next_deadline = None;
        p.next_rx = None;
        let args = p.args.clone();
        p.resolve_rx = Some(spawn_resolve(ctx, &net, settings, args, run));
        self.publish_player_state();
    }

    fn play_next_target(&mut self, target: NextTarget) {
        diagnose::set_last_action("Nächste Folge starten");
        let Some(old) = self.player.as_ref().map(|p| p.args.clone()) else {
            return;
        };
        let show_title = if old.show_title.trim().is_empty() {
            old.title.clone()
        } else {
            old.show_title.clone()
        };
        let next_args = PlayerArgs {
            url: target.url,
            kind: old.kind,
            title: target.title,
            show_title,
            poster: old.poster,
            season: target.season,
            number: target.number,
        };
        self.player = Some(PlayerState::new(next_args.clone()));
        self.route = Route::Player(next_args);
        self.publish_player_state();
    }

    /// Wird einmal pro Frame aufgerufen, auch wenn die Player-Seite nicht offen ist.
    pub fn player_tick(&mut self, ctx: &egui::Context) {
        if self.player.is_none() {
            diagnose::set_player_state("kein Player");
            return;
        }
        let need_start = self
            .player
            .as_ref()
            .map(|p| !p.resolve_started)
            .unwrap_or(false);
        if need_start {
            // Vor dem Abspielen prüfen, ob mpv da ist. Sonst den Nutzer
            // fragen (Pfad wählen, offizielle Seite öffnen oder ohne mpv).
            let mpv_ok = crate::player::mpv_available(Some(&self.settings.mpv_path));
            let forced = crate::player::backend_forced();
            let fallback = self
                .player
                .as_ref()
                .map(|p| p.force_fallback)
                .unwrap_or(false);
            if !forced && !mpv_ok && !fallback {
                let p = self.player.as_mut().unwrap();
                p.needs_player = true;
                ctx.request_repaint_after(Duration::from_secs(1));
            } else {
                self.start_resolve(ctx);
            }
        }

        // Ergebnis der Quellensuche
        let received = widgets::poll_task(&mut self.player.as_mut().unwrap().resolve_rx);
        if let Some((run, res)) = received {
            let current = self.player.as_ref().unwrap().attempt;
            if run == current {
                match res {
                    Ok(stream) => {
                        let args = self.player.as_ref().unwrap().args.clone();
                        let resume_ms = self.resume_position(&args.url);
                        let settings = self.settings.clone();
                        let wid = self.window_handle;
                        let req = PlayerRequest {
                            title: &args.title,
                            show_title: &args.show_title,
                            stream: &stream,
                            start_ms: resume_ms,
                            subtitle_size: &settings.subtitle_size,
                            subtitle_background: settings.subtitle_background,
                            subtitle_outline: settings.subtitle_outline,
                            subtitle_position: &settings.subtitle_position,
                            night_audio: settings.night_audio,
                        };
                        self.publish_player_state();
                        match player::launch(&req, wid, Some(&self.settings.mpv_path)) {
                            Ok(handle) => {
                                let backend = handle.backend();
                                diagnose::set_last_action(&format!(
                                    "Player starten ({})",
                                    backend.label()
                                ));
                                let p = self.player.as_mut().unwrap();
                                p.status = PlayStatus::Ready { stream };
                                p.resume_ms = resume_ms;
                                p.backend = Some(backend);
                                p.embed_child = None;
                                p.embedded = backend == Backend::Mpv && wid.is_some();
                                p.handle = Some(handle);
                                p.last_save_ms = now_ms();
                                p.ended = false;
                                p.stopped = false;
                            }
                            Err(msg) => {
                                diagnose::set_last_action("Player starten fehlgeschlagen");
                                self.player.as_mut().unwrap().status = PlayStatus::Fail(msg);
                            }
                        }
                    }
                    Err(msg) => {
                        diagnose::set_last_action("Quelle suchen fehlgeschlagen");
                        self.player.as_mut().unwrap().status = PlayStatus::Fail(msg);
                    }
                }
            }
        }
        self.publish_player_state();

        // Ergebnis der Suche nach der nächsten Folge
        let next_found = widgets::poll_task(&mut self.player.as_mut().unwrap().next_rx);
        if let Some(found) = next_found {
            if let Some(ep) = found {
                let p = self.player.as_mut().unwrap();
                if p.ended && p.next_up.is_none() && matches!(p.status, PlayStatus::Ready { .. }) {
                    p.next_up = Some(NextTarget {
                        url: ep.url,
                        title: ep.title,
                        season: ep.season,
                        number: ep.number,
                    });
                    p.next_deadline =
                        Some(Instant::now() + Duration::from_secs(AUTOPLAY_COUNTDOWN_SECONDS));
                }
            }
        }

        // Eingaben an das eingebettete mpv-Fenster weiterleiten, damit
        // Steuerleiste und Tasten im Vollbild reagieren.
        {
            let window_handle = self.window_handle;
            let fullscreen = self.player_fullscreen();
            let p = self.player.as_mut().unwrap();
            let running = p.handle.as_mut().map(|h| h.is_running()).unwrap_or(false);
            if p.embedded && p.backend == Some(Backend::Mpv) && running && !p.ended && !p.stopped {
                if let Some(parent) = window_handle {
                    if p.embed_child
                        .map_or(true, |c| !crate::win_embed::is_window(c))
                    {
                        p.embed_child = crate::win_embed::find_child(parent);
                    }
                    // Vor der Eingabe den Zustand mit dem gefundenen
                    // mpv-Fenster festhalten.
                    diagnose::set_player_state(&player_state_summary(p, fullscreen));
                    if let Some(child) = p.embed_child {
                        if !crate::win_embed::forward_input(child, ctx) {
                            diagnose::set_last_action("Eingabe an mpv fehlgeschlagen");
                            p.embed_child = None;
                        }
                    }
                }
            }
        }

        // Läuft der Player noch? Fortschritt merken.
        let player_state = {
            let p = self.player.as_mut().unwrap();
            match p.handle.as_mut() {
                Some(h) if h.backend() != Backend::System => {
                    let running = h.is_running();
                    let ended = h.ended();
                    let progress = h.read_progress();
                    Some((running, ended, progress))
                }
                _ => None,
            }
        };
        if let Some((running, ended, progress)) = player_state {
            // Solange der Player läuft, regelmäßig nachsehen (Fortschritt, Ende).
            ctx.request_repaint_after(Duration::from_millis(500));
            if let Some((pos, dur)) = progress {
                if pos > 0 || dur > 0 {
                    self.save_progress_throttled(pos, dur);
                }
            }
            if !running || ended {
                let args = self.player.as_ref().unwrap().args.clone();
                let final_progress = self
                    .player
                    .as_ref()
                    .unwrap()
                    .handle
                    .as_ref()
                    .and_then(|h| h.read_progress());
                // Nur ein natuerliches Ende (eof) nahe am Schluss zaehlt als
                // gesehen. Schliessen mit q/Esc oder ein vorzeitiger Abbruch
                // des Streams beendet die Wiedergabe nur.
                let finished = ended
                    && final_progress
                        .map_or(false, |(pos, dur)| is_finished_position(pos, dur));
                if let Some((pos, dur)) = final_progress {
                    if pos > 0 || dur > 0 {
                        if finished {
                            self.write_progress_entry(&args, pos, dur);
                        } else {
                            self.write_progress_entry_unfinished(&args, pos, dur);
                        }
                    }
                }
                {
                    let p = self.player.as_mut().unwrap();
                    p.handle = None;
                    p.embed_child = None;
                    p.ended = finished;
                    p.stopped = !finished;
                    p.next_up = None;
                    p.next_deadline = None;
                    p.next_rx = None;
                }
                diagnose::set_last_action(if finished {
                    "Wiedergabe beendet"
                } else {
                    "Wiedergabe abgebrochen"
                });
                if finished && self.settings.autoplay_next {
                    let rx = spawn_next(ctx, &self.net, args, self.settings.autoplay_next_season);
                    self.player.as_mut().unwrap().next_rx = Some(rx);
                }
            }
        }

        // Countdown für die nächste Folge
        let due = {
            let p = self.player.as_mut().unwrap();
            match (p.next_up.clone(), p.next_deadline) {
                (Some(target), Some(deadline)) => {
                    let now = Instant::now();
                    if now >= deadline {
                        Some(target)
                    } else {
                        // Damit die Anzeige "Nächste Folge in N s" mitzählt.
                        ctx.request_repaint_after(Duration::from_millis(200));
                        None
                    }
                }
                _ => None,
            }
        };
        if let Some(target) = due {
            self.play_next_target(target);
        }

        if matches!(
            self.player.as_ref().map(|p| &p.status),
            Some(PlayStatus::Loading)
        ) {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        self.publish_player_state();
    }

    pub fn ui_player(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.player.is_none() {
            return;
        }
        let mut back = false;
        let mut retry_source = false;
        let mut mark_seen = false;
        let mut start_next = false;
        let mut cancel_next = false;
        let mut mpv_input = self
            .player
            .as_ref()
            .map(|p| p.mpv_input.clone())
            .unwrap_or_default();
        let mut pick_path: Option<String> = None;
        let mut open_download = false;
        let mut fallback_now = false;

        {
            let p = self.player.as_ref().unwrap();
            let args = &p.args;
            ui.horizontal(|ui| {
                if ui.add(crate::theme::tonal_button("Zurück")).clicked() {
                    back = true;
                }
                ui.label(RichText::new("Player").size(13.5).color(MUTED));
            });
            ui.add_space(10.0);
            let headline = if args.show_title.trim().is_empty() {
                args.title.clone()
            } else {
                args.show_title.clone()
            };
            ui.label(RichText::new(&headline).size(24.0).strong().color(TEXT));
            if !args.title.trim().is_empty() && args.title != headline {
                ui.label(RichText::new(&args.title).size(15.0).color(MUTED));
            }
            ui.add_space(14.0);

            if p.needs_player {
                ui.label(
                    RichText::new("mpv nicht gefunden")
                        .size(20.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(4.0);
                widgets::hint(
                    ui,
                    "Nova nutzt mpv für die Wiedergabe, den Fortschritt und Autoplay. Ist mpv schon installiert, wähle hier die Programmdatei oder den mpv-Ordner. Sonst lade mpv von der offiziellen Seite.",
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 160.0).max(200.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut mpv_input)
                            .hint_text("Pfad zu mpv.exe oder zum mpv-Ordner")
                            .desired_width(width),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        pick_path = Some(mpv_input.clone());
                    }
                    if ui.add(crate::theme::primary_button("Pfad übernehmen")).clicked() {
                        pick_path = Some(mpv_input.clone());
                    }
                });
                if let Some(note) = &p.player_note {
                    widgets::hint(ui, note);
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(crate::theme::tonal_button("mpv herunterladen (offizielle Seite)"))
                        .clicked()
                    {
                        open_download = true;
                    }
                    if ui
                        .add(crate::theme::tonal_button("Ohne mpv fortfahren"))
                        .clicked()
                    {
                        fallback_now = true;
                    }
                });
                widgets::hint(
                    ui,
                    "Ohne mpv läuft die Wiedergabe in VLC oder im Standard-Programm. Fortschritt und Autoplay brauchen mpv.",
                );
            } else {
            match &p.status {
                PlayStatus::Loading => {
                    widgets::loading_box(ui, "Stream wird vorbereitet …");
                }
                PlayStatus::Fail(msg) => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.label(
                            RichText::new("Kein Stream gefunden")
                                .size(20.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(13.5).color(MUTED));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.add_space((ui.available_width() - 440.0).max(0.0) / 2.0);
                            if ui
                                .add(crate::theme::tonal_button("Andere Quelle versuchen"))
                                .clicked()
                            {
                                retry_source = true;
                            }
                            if ui.add(crate::theme::tonal_button("Zurück")).clicked() {
                                back = true;
                            }
                        });
                    });
                }
                PlayStatus::Ready { stream: _ } => {
                    let backend = p.backend.unwrap_or(Backend::Mpv);
                    if !p.stopped && !p.ended {
                        if backend == Backend::System {
                            widgets::hint(ui, "Wiedergabe im Standard-Programm geöffnet.");
                        } else {
                            widgets::hint(ui, &format!("Wiedergabe in {} läuft.", backend.label()));
                        }
                        ui.add_space(8.0);
                    }

                    if p.stopped {
                        ui.add_space(8.0);
                        ui.label(RichText::new("Wiedergabe beendet.").size(16.0).color(TEXT));
                        ui.add_space(6.0);
                        widgets::hint(
                            ui,
                            "Der Player wurde geschlossen. Der Fortschritt bleibt gespeichert.",
                        );
                        ui.add_space(8.0);
                        if ui
                            .add(crate::theme::tonal_button("Nochmal abspielen"))
                            .clicked()
                        {
                            retry_source = true;
                        }
                    } else if backend != Backend::System {
                        if p.embedded && !p.ended && p.next_up.is_none() {
                            // Eingebettet: mpv zeichnet in diesem Fenster, die
                            // Player-Seite liegt darunter. Nur die Steuerung
                            // für das Ende der Folge zeigen.
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add(crate::theme::tonal_button("Andere Quelle versuchen"))
                                    .clicked()
                                {
                                    retry_source = true;
                                }
                                if ui
                                    .add(crate::theme::tonal_button("Als gesehen markieren"))
                                    .clicked()
                                {
                                    mark_seen = true;
                                }
                            });
                        } else if p.ended && p.next_up.is_none() && p.next_rx.is_none() {
                            ui.label(
                                RichText::new("Wiedergabe beendet.").size(16.0).color(TEXT),
                            );
                            ui.add_space(6.0);
                            if ui
                                .add(crate::theme::tonal_button("Nochmal abspielen"))
                                .clicked()
                            {
                                retry_source = true;
                            }
                        } else if p.ended && p.next_up.is_none() && p.next_rx.is_some() {
                            widgets::hint(ui, "Nächste Folge wird gesucht …");
                        } else if !p.ended && p.next_up.is_none() {
                            let text = if p.embedded {
                                "Wiedergabe läuft eingebettet in diesem Fenster."
                            } else {
                                "Der Player läuft in einem eigenen Fenster. Schließe ihn dort, um zurückzukehren; danach geht es hier weiter."
                            };
                            widgets::hint(ui, text);
                        }
                    }

                    if let Some(target) = &p.next_up {
                        let secs = p
                            .next_deadline
                            .map(|dl| {
                                let rem = dl.saturating_duration_since(Instant::now());
                                rem.as_secs_f64().ceil() as u64
                            })
                            .unwrap_or(0);
                        ui.add_space(16.0);
                        egui::Frame::none()
                            .fill(SURFACE)
                            .rounding(egui::Rounding::same(12.0))
                            .inner_margin(egui::Margin::same(16.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Nächste Folge in {secs} s"))
                                        .size(14.0)
                                        .color(MUTED),
                                );
                                ui.label(
                                    RichText::new(&target.title)
                                        .size(18.0)
                                        .strong()
                                        .color(TEXT),
                                );
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if ui.add(crate::theme::primary_button("Jetzt starten")).clicked()
                                    {
                                        start_next = true;
                                    }
                                    if ui.add(crate::theme::tonal_button("Abbrechen")).clicked() {
                                        cancel_next = true;
                                    }
                                });
                            });
                    }

                    if !p.stopped {
                        ui.add_space(14.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(crate::theme::tonal_button("Andere Quelle versuchen"))
                                .clicked()
                            {
                                retry_source = true;
                            }
                            if ui
                                .add(crate::theme::tonal_button("Als gesehen markieren"))
                                .clicked()
                            {
                                mark_seen = true;
                            }
                        });
                    }
                }
            }
            }
        }

        if let Some(p) = self.player.as_mut() {
            p.mpv_input = mpv_input;
        }
        if back {
            diagnose::set_last_action("Player verlassen");
            self.go_back();
            return;
        }
        if let Some(raw) = pick_path {
            let trimmed = raw.trim().to_string();
            if !trimmed.is_empty() && crate::player::mpv_available(Some(&trimmed)) {
                diagnose::set_last_action("mpv-Pfad übernehmen");
                self.settings.mpv_path = trimmed;
                self.commit_settings();
                if let Some(p) = self.player.as_mut() {
                    p.mpv_input.clear();
                    p.force_fallback = false;
                    p.needs_player = false;
                    p.player_note = None;
                }
                self.start_resolve(&ctx);
            } else if let Some(p) = self.player.as_mut() {
                diagnose::set_last_action("mpv-Pfad ungültig");
                p.player_note = Some("Unter diesem Pfad liegt keine mpv-Datei.".to_string());
            }
        }
        if open_download {
            diagnose::set_last_action("mpv-Downloadseite öffnen");
            crate::player::open_url(crate::player::MPV_DOWNLOAD_URL);
        }
        if fallback_now {
            if let Some(p) = self.player.as_mut() {
                p.force_fallback = true;
                p.needs_player = false;
            }
            self.start_resolve(&ctx);
        }
        if retry_source {
            self.start_resolve(&ctx);
        }
        if cancel_next {
            diagnose::set_last_action("Autoplay abbrechen");
            if let Some(p) = self.player.as_mut() {
                p.next_up = None;
                p.next_deadline = None;
            }
        }
        if start_next {
            if let Some(target) = self.player.as_ref().and_then(|p| p.next_up.clone()) {
                self.play_next_target(target);
            }
        }
        if mark_seen {
            diagnose::set_last_action("Als gesehen markieren");
            if let Some(args) = self.player.as_ref().map(|p| p.args.clone()) {
                let entry = ProgressEntry {
                    key: args.url.clone(),
                    title: args.title.clone(),
                    show_title: args.show_title.clone(),
                    url: args.url.clone(),
                    source: sources::of(args.kind).id().name().to_string(),
                    kind: args.kind.name().to_string(),
                    poster: args.poster.clone(),
                    season: args.season,
                    number: args.number,
                    position_ms: MANUAL_DURATION_MS,
                    duration_ms: MANUAL_DURATION_MS,
                    updated_at: now_ms(),
                };
                self.snapshot_mut().progress.insert(entry.key.clone(), entry);
                self.commit_library();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::Kind;

    #[test]
    fn player_state_summary_stays_short_and_hides_title() {
        let args = PlayerArgs {
            url: "https://example.org/folge".to_string(),
            kind: Kind::ANIME,
            title: "Geheimer Titel".to_string(),
            show_title: "Serie".to_string(),
            poster: None,
            season: 1,
            number: 2,
        };
        let mut p = PlayerState::new(args);
        let text = player_state_summary(&p, false);
        assert!(text.contains("Status: lädt"));
        assert!(text.contains("Backend: unbekannt"));
        assert!(text.contains("eingebettet: nein"));
        assert!(text.contains("Vollbild: nein"));
        assert!(text.contains("Player aktiv: nein"));
        assert!(text.contains("mpv-Fenster: nein"));
        assert!(text.contains("Ende: nein"));
        assert!(text.contains("gestoppt: nein"));
        assert!(text.contains("Fortschritt: unbekannt"));
        assert!(!text.contains("Geheimer"));
        assert!(!text.contains("example.org"));
        p.embedded = true;
        p.ended = true;
        let text = player_state_summary(&p, true);
        assert!(text.contains("eingebettet: ja"));
        assert!(text.contains("Vollbild: ja"));
        assert!(text.contains("Ende: ja"));
    }
}

