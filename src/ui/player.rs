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
use crate::mpv_ipc::MpvIpc;
use crate::player::{self, Backend, PlayerHandle, PlayerRequest};
use crate::store::now_ms;
use crate::theme::{MUTED, SURFACE, TEXT};
use crate::ui::widgets;

pub const AUTOPLAY_COUNTDOWN_SECONDS: u64 = 10;
/// Hoehe der Steuerleiste im Vollbild (in Punkten).
pub const PLAYER_BAR_HEIGHT: f32 = 64.0;

/// Führt einen IPC-Befehl aus. Scheitert das Schreiben, wird die
/// Verbindung verworfen und im nächsten Tick neu aufgebaut.
fn send_ipc(p: &mut PlayerState, f: impl FnOnce(&mut MpvIpc) -> bool) {
    if let Some(mut ipc) = p.ipc.take() {
        if f(&mut ipc) {
            p.ipc = Some(ipc);
        }
    }
}

/// Zeit als `m:ss` oder `h:mm:ss`.
pub fn format_time(ms: i64) -> String {
    let total = (ms.max(0) / 1000) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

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
    /// Steuerung des eingebetteten mpv über IPC.
    pub ipc: Option<MpvIpc>,
    pub ipc_path: Option<String>,
    pub paused: bool,
    pub volume: i32,
    /// Position des Schiebereglers in Sekunden.
    pub seek_pos: f64,
    pub seek_dragging: bool,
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
            ipc: None,
            ipc_path: None,
            paused: false,
            volume: 100,
            seek_pos: 0.0,
            seek_dragging: false,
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

impl App {
    /// Beendet den laufenden Player und merkt sich den letzten Stand.
    pub fn stop_player(&mut self) {
        if let Some(mut p) = self.player.take() {
            if let Some(mut h) = p.handle.take() {
                if h.backend() == Backend::System {
                    // Das Standard-Programm ist schon wieder beendet; der
                    // Stream läuft außerhalb von Nova weiter.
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
    }

    /// Beendet die Wiedergabe früh (Esc oder q im Vollbild) und merkt sich
    /// den Stand. Die Folge zählt dabei nicht als gesehen.
    pub fn close_player_early(&mut self) {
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
            p.ipc = None;
            p.ipc_path = None;
            p.ended = false;
            p.stopped = true;
            p.next_up = None;
            p.next_deadline = None;
            p.next_rx = None;
        }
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
        p.ipc = None;
        p.ipc_path = None;
        p.paused = false;
        p.volume = 100;
        p.seek_pos = 0.0;
        p.seek_dragging = false;
        p.next_up = None;
        p.next_deadline = None;
        p.next_rx = None;
        let args = p.args.clone();
        p.resolve_rx = Some(spawn_resolve(ctx, &net, settings, args, run));
    }

    fn play_next_target(&mut self, target: NextTarget) {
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
    }

    /// Wird einmal pro Frame aufgerufen, auch wenn die Player-Seite nicht offen ist.
    pub fn player_tick(&mut self, ctx: &egui::Context) {
        if self.player.is_none() {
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
                        let ipc_path = if wid.is_some() {
                            Some(crate::mpv_ipc::new_pipe_path())
                        } else {
                            None
                        };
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
                            ipc_path: ipc_path.as_deref(),
                        };
                        match player::launch(&req, wid, Some(&self.settings.mpv_path)) {
                            Ok(handle) => {
                                let p = self.player.as_mut().unwrap();
                                p.status = PlayStatus::Ready { stream };
                                p.resume_ms = resume_ms;
                                p.backend = Some(handle.backend());
                                p.embed_child = None;
                                p.embedded = handle.backend() == Backend::Mpv && wid.is_some();
                                p.ipc = None;
                                p.ipc_path = if p.embedded { ipc_path } else { None };
                                p.paused = false;
                                p.volume = 100;
                                p.seek_pos = 0.0;
                                p.seek_dragging = false;
                                p.handle = Some(handle);
                                p.last_save_ms = now_ms();
                                p.ended = false;
                                p.stopped = false;
                            }
                            Err(msg) => {
                                self.player.as_mut().unwrap().status = PlayStatus::Fail(msg);
                            }
                        }
                    }
                    Err(msg) => {
                        self.player.as_mut().unwrap().status = PlayStatus::Fail(msg);
                    }
                }
            }
        }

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

        // Eingebettetes mpv-Fenster finden und für die Steuerleiste
        // verkleinern; IPC-Kanal für Pause, Spulen und Lautstärke verbinden.
        {
            let window_handle = self.window_handle;
            let p = self.player.as_mut().unwrap();
            let running = p.handle.as_mut().map(|h| h.is_running()).unwrap_or(false);
            if p.embedded && p.backend == Some(Backend::Mpv) && running && !p.ended && !p.stopped
            {
                if p.ipc.is_none() {
                    if let Some(path) = p.ipc_path.as_deref() {
                        if let Some(mut ipc) = MpvIpc::connect(path) {
                            ipc.set_volume(p.volume);
                            ipc.set_pause(p.paused);
                            p.ipc = Some(ipc);
                        }
                    }
                }
                if let Some(parent) = window_handle {
                    if p.embed_child
                        .map_or(true, |c| !crate::win_embed::is_window(c))
                    {
                        p.embed_child = crate::win_embed::find_child(parent);
                    }
                    if let Some(child) = p.embed_child {
                        let ppp = ctx.pixels_per_point();
                        let screen = ctx.screen_rect();
                        let width = (screen.width() * ppp).round() as i32;
                        let height =
                            ((screen.height() - PLAYER_BAR_HEIGHT) * ppp).round() as i32;
                        if crate::win_embed::child_size(child) != Some((width, height)) {
                            crate::win_embed::resize_child(child, width, height);
                            crate::win_embed::disable_child_input(child);
                        }
                    }
                }
            }
        }
        let waiting_ipc = self
            .player
            .as_ref()
            .map(|p| p.embedded && p.ipc.is_none() && !p.ended && !p.stopped)
            .unwrap_or(false);
        if waiting_ipc {
            ctx.request_repaint_after(Duration::from_millis(150));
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
                    p.ipc = None;
                    p.ipc_path = None;
                    p.ended = finished;
                    p.stopped = !finished;
                    p.next_up = None;
                    p.next_deadline = None;
                    p.next_rx = None;
                }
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
    }

    /// Schaltet Pause/Abspielen um (Leertaste oder Knopf).
    pub fn player_toggle_pause(&mut self) {
        let Some(p) = self.player.as_mut() else {
            return;
        };
        p.paused = !p.paused;
        let paused = p.paused;
        send_ipc(p, |ipc| ipc.set_pause(paused));
    }

    /// Spult um `seconds` vor oder zurück (Pfeiltasten, Knoepfe).
    pub fn player_seek_relative(&mut self, seconds: f64) {
        let Some(p) = self.player.as_mut() else {
            return;
        };
        send_ipc(p, |ipc| ipc.seek_relative(seconds));
        let target = (p.seek_pos + seconds).max(0.0);
        p.seek_pos = target;
    }

    /// Ändert die Lautstärke um `delta` Prozent (Pfeiltasten).
    pub fn player_volume_step(&mut self, delta: i32) {
        let Some(p) = self.player.as_mut() else {
            return;
        };
        p.volume = (p.volume + delta).clamp(0, 100);
        let volume = p.volume;
        send_ipc(p, |ipc| ipc.set_volume(volume));
    }

    /// Steuerleiste unten im Vollbild: Pause, Spulen, Lautstärke, Beenden.
    pub fn ui_player_controls(&mut self, ui: &mut Ui) {
        let Some(p) = self.player.as_ref() else {
            return;
        };
        let progress = p.handle.as_ref().and_then(|h| h.read_progress());
        let (pos_ms, dur_ms) = progress.unwrap_or((0, 0));
        let duration = (dur_ms.max(0) as f64) / 1000.0;
        let paused = p.paused;
        let mut volume = p.volume;
        let mut seek_pos = p.seek_pos;
        let mut seek_dragging = p.seek_dragging;
        if !seek_dragging && duration > 0.0 {
            seek_pos = ((pos_ms.max(0) as f64) / 1000.0).clamp(0.0, duration);
        }
        let mut toggle_pause = false;
        let mut seek_to: Option<f64> = None;
        let mut volume_changed = false;
        let mut quit = false;

        ui.horizontal_centered(|ui| {
            let label = if paused { "Abspielen" } else { "Pause" };
            if ui.add(crate::theme::tonal_button(label)).clicked() {
                toggle_pause = true;
            }
            if ui.add(crate::theme::tonal_button("-10 s")).clicked() {
                seek_to = Some((seek_pos - 10.0).max(0.0));
            }
            if ui.add(crate::theme::tonal_button("+10 s")).clicked() {
                seek_to = Some((seek_pos + 10.0).min(duration.max(0.0)));
            }
            ui.label(
                RichText::new(format_time((seek_pos * 1000.0) as i64))
                    .size(12.5)
                    .color(MUTED),
            );
            if duration > 0.0 {
                let resp = ui.add(
                    egui::Slider::new(&mut seek_pos, 0.0..=duration)
                        .show_value(false)
                        .text(""),
                );
                if resp.dragged() {
                    seek_dragging = true;
                }
                if resp.drag_stopped() {
                    seek_dragging = false;
                    seek_to = Some(seek_pos);
                } else if resp.changed() && !resp.dragged() {
                    seek_to = Some(seek_pos);
                }
            }
            ui.label(
                RichText::new(format!("/ {}", format_time(dur_ms)))
                    .size(12.5)
                    .color(MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(crate::theme::tonal_button("Beenden")).clicked() {
                    quit = true;
                }
                ui.label(
                    RichText::new(format!("{volume} %"))
                        .size(12.5)
                        .color(MUTED),
                );
                let vresp = ui.add(
                    egui::Slider::new(&mut volume, 0..=100)
                        .show_value(false)
                        .text(""),
                );
                if vresp.changed() {
                    volume_changed = true;
                }
                ui.label(RichText::new("Lautstärke").size(12.5).color(MUTED));
            });
        });

        if let Some(p) = self.player.as_mut() {
            p.seek_pos = seek_pos;
            p.seek_dragging = seek_dragging;
            if volume_changed {
                p.volume = volume;
                send_ipc(p, |ipc| ipc.set_volume(volume));
            }
            if toggle_pause {
                p.paused = !p.paused;
                let paused = p.paused;
                send_ipc(p, |ipc| ipc.set_pause(paused));
            }
            if let Some(seconds) = seek_to {
                p.seek_pos = seconds;
                send_ipc(p, |ipc| ipc.seek_absolute(seconds));
            }
        }
        // Fokus abgeben, damit die Leertaste nicht zusaetzlich den zuletzt
        // geklickten Knopf ausloest (sonst doppeltes Pause/Abspielen).
        if let Some(id) = ui.ctx().memory(|m| m.focused()) {
            ui.ctx().memory_mut(|m| m.surrender_focus(id));
        }
        if quit {
            self.close_player_early();
        }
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
            self.go_back();
            return;
        }
        if let Some(raw) = pick_path {
            let trimmed = raw.trim().to_string();
            if !trimmed.is_empty() && crate::player::mpv_available(Some(&trimmed)) {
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
                p.player_note = Some("Unter diesem Pfad liegt keine mpv-Datei.".to_string());
            }
        }
        if open_download {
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

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(65_000), "1:05");
        assert_eq!(format_time(3_725_000), "1:02:05");
        assert_eq!(format_time(-5), "0:00");
    }
}
