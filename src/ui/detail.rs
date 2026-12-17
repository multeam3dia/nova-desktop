//! Detailseite: Kopf, Staffeln, Folgen und Markierungen.

use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, FontId, Rect, RichText, Rounding, Sense, Stroke, Ui, vec2};

use crate::app::{App, PlayerArgs};
use crate::catalog::sources;
use crate::core::errors::AppError;
use crate::core::models::{Details, Episode, Kind, ProgressEntry, WatchEntry};
use crate::core::net::Net;
use crate::data::library_logic;
use crate::data::watch_logic;
use crate::data::diagnose;
use crate::store::now_ms;
use crate::theme::{ACCENT, MUTED, ON_ACCENT, SURFACE, SURFACE_VARIANT, TEXT};
use crate::ui::widgets::{self, Load};

pub struct DetailState {
    pub url: String,
    pub kind: Kind,
    pub poster_fallback: Option<String>,
    pub details: Load<Details>,
    pub load_started: bool,
    pub load_rx: Option<Receiver<Result<Details, AppError>>>,
    pub season_index: Option<usize>,
    pub episodes: Load<Vec<Episode>>,
    pub episodes_for: Option<String>,
    pub episodes_rx: Option<Receiver<Result<Vec<Episode>, AppError>>>,
    pub picked_block: Option<usize>,
    pub mark_busy: bool,
    pub mark_rx: Option<Receiver<Option<Vec<Episode>>>>,
    pub mark_target: Option<Episode>,
    pub mark_note: Option<(String, bool)>,
    pub note_at: Option<Instant>,
}

impl DetailState {
    pub fn new(url: String, kind: Kind, poster: Option<String>) -> DetailState {
        DetailState {
            url,
            kind,
            poster_fallback: poster,
            details: Load::Idle,
            load_started: false,
            load_rx: None,
            season_index: None,
            episodes: Load::Idle,
            episodes_for: None,
            episodes_rx: None,
            picked_block: None,
            mark_busy: false,
            mark_rx: None,
            mark_target: None,
            mark_note: None,
            note_at: None,
        }
    }
}

fn spawn_details(
    ctx: &egui::Context,
    net: &Net,
    kind: Kind,
    url: &str,
) -> Receiver<Result<Details, AppError>> {
    let (tx, rx) = channel();
    let net = net.clone();
    let url = url.to_string();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let res = sources::of(kind).details(&net, &url);
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

fn spawn_episodes(
    ctx: &egui::Context,
    net: &Net,
    kind: Kind,
    season_url: &str,
) -> Receiver<Result<Vec<Episode>, AppError>> {
    let (tx, rx) = channel();
    let net = net.clone();
    let season_url = season_url.to_string();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let res = sources::of(kind).episodes(&net, &season_url);
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

fn spawn_earlier(
    ctx: &egui::Context,
    net: &Net,
    kind: Kind,
    seasons: Vec<crate::core::models::Season>,
    season_index: usize,
    cache: std::sync::Arc<crate::data::cache::ContentCache>,
) -> Receiver<Option<Vec<Episode>>> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(kind);
        let earlier = watch_logic::earlier_episodes(&seasons, season_index, &cache, &|url| {
            source.episodes(&net, url)
        });
        let _ = tx.send(earlier);
        ctx.request_repaint();
    });
    rx
}

fn play_args(d: &Details, episode: &Episode, fallback: Option<&String>) -> PlayerArgs {
    let poster = d
        .poster
        .clone()
        .filter(|p| !p.trim().is_empty())
        .or_else(|| fallback.cloned());
    PlayerArgs {
        url: episode.url.clone(),
        kind: d.kind,
        title: episode.title.clone(),
        show_title: d.title.clone(),
        poster,
        season: episode.season,
        number: episode.number,
    }
}

fn resume_label(d: &Details, entry: &ProgressEntry) -> String {
    if d.single {
        return "Weiterspielen".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if entry.season > 0 {
        parts.push(format!("S{}", entry.season));
    }
    if entry.number > 0 {
        parts.push(format!("E{}", entry.number));
    }
    if parts.is_empty() {
        "Weiterspielen".to_string()
    } else {
        format!("Weiterspielen ({})", parts.join(" · "))
    }
}

/// Eine Folgenzeile. Gibt (Abspielen, Gesehen umschalten, Bis hierher) zurück.
fn episode_row(
    ui: &mut Ui,
    episode: &Episode,
    watched: bool,
    progress: Option<f32>,
    show_up_to: bool,
) -> (bool, bool, bool) {
    let mut play = false;
    let mut toggle = false;
    let mut up_to = false;
    let height = if progress.is_some() { 50.0 } else { 42.0 };
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

    let btn_watch_w = 104.0;
    let btn_up_w = 100.0;
    let buttons_w = btn_watch_w + if show_up_to { btn_up_w + 6.0 } else { 0.0 } + 6.0;
    let text_rect = Rect::from_min_max(rect.min, egui::pos2(rect.max.x - buttons_w, rect.max.y));

    let text_resp = ui.interact(
        text_rect,
        ui.id().with(("episode", &episode.url)),
        Sense::click(),
    );
    let bg = if text_resp.hovered() {
        SURFACE_VARIANT
    } else if ui.rect_contains_pointer(rect) {
        SURFACE
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
    }
    let clip = text_rect;
    let painter = ui.painter().with_clip_rect(clip);
    let number = if episode.is_movie {
        "Film".to_string()
    } else {
        format!("E{}", episode.number)
    };
    painter.text(
        egui::pos2(rect.left() + 10.0, rect.top() + 12.0),
        Align2::LEFT_TOP,
        number,
        FontId::proportional(12.5),
        MUTED,
    );
    let title_color = if text_resp.hovered() { ACCENT } else { TEXT };
    painter.text(
        egui::pos2(rect.left() + 52.0, rect.top() + 10.0),
        Align2::LEFT_TOP,
        &episode.title,
        FontId::proportional(14.5),
        title_color,
    );
    if let Some(pct) = progress {
        let bar = Rect::from_min_size(
            egui::pos2(rect.left() + 52.0, rect.bottom() - 9.0),
            vec2((text_rect.width() - 62.0).max(40.0), 3.0),
        );
        painter.rect_filled(bar, Rounding::same(2.0), SURFACE_VARIANT);
        painter.rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * pct.clamp(0.0, 1.0), bar.height())),
            Rounding::same(2.0),
            ACCENT,
        );
    }
    if text_resp.clicked() {
        play = true;
    }

    // Gesehen-Knopf
    let watch_rect = Rect::from_min_size(
        egui::pos2(rect.max.x - buttons_w + 4.0, rect.center().y - 14.0),
        vec2(btn_watch_w, 28.0),
    );
    let watch_text = if watched { "Gesehen" } else { "Als gesehen" };
    let watch_fill = if watched { ACCENT } else { SURFACE_VARIANT };
    let watch_color = if watched { ON_ACCENT } else { TEXT };
    let mut watch_rich = RichText::new(watch_text).size(12.5).color(watch_color);
    if watched {
        watch_rich = watch_rich.strong();
    }
    let watch_btn = egui::Button::new(watch_rich)
    .fill(watch_fill)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(14.0));
    if ui.put(watch_rect, watch_btn).clicked() {
        toggle = true;
    }
    if show_up_to {
        let up_rect = Rect::from_min_size(
            egui::pos2(rect.max.x - btn_up_w - 2.0, rect.center().y - 14.0),
            vec2(btn_up_w, 28.0),
        );
        let up_btn = egui::Button::new(RichText::new("Bis hierher").size(12.5).color(TEXT))
            .fill(SURFACE_VARIANT)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(14.0));
        if ui.put(up_rect, up_btn).clicked() {
            up_to = true;
        }
    }
    (play, toggle, up_to)
}

impl App {
    pub fn ui_detail(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.detail.is_none() {
            return;
        }
        let progress = self.snapshot().progress;

        // Details laden / Ergebnis abholen
        let received = widgets::poll_task(&mut self.detail.as_mut().unwrap().load_rx);
        if let Some(res) = received {
            let st = self.detail.as_mut().unwrap();
            match res {
                Ok(d) => st.details = Load::Ok(d),
                Err(e) => {
                    diagnose::record("Details", &format!("{e:?}"));
                    st.details = Load::Fail(e.user_message());
                }
            }
        }
        {
            let cache = self.cache.clone();
            let net = self.net.clone();
            let st = self.detail.as_mut().unwrap();
            if !st.load_started && matches!(st.details, Load::Idle | Load::Loading) {
                st.load_started = true;
                match cache.details(&st.url) {
                    Some(cached) => st.details = Load::Ok(cached),
                    None => {
                        st.details = Load::Loading;
                        st.load_rx = Some(spawn_details(&ctx, &net, st.kind, &st.url));
                    }
                }
            }
        }
        // Staffel wählen, sobald die Details da sind.
        {
            let pick = match &self.detail.as_ref().unwrap().details {
                Load::Ok(d) => {
                    let st = self.detail.as_ref().unwrap();
                    if st.season_index.is_none() {
                        Some(watch_logic::start_season_index(d, &progress))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(index) = pick {
                self.detail.as_mut().unwrap().season_index = Some(index);
            }
        }
        // Folgen der gewählten Staffel
        let received_eps = widgets::poll_task(&mut self.detail.as_mut().unwrap().episodes_rx);
        if let Some(res) = received_eps {
            let st = self.detail.as_mut().unwrap();
            match res {
                Ok(list) => {
                    if let Some(url) = &st.episodes_for {
                        self.cache.put_episodes(url, list.clone());
                    }
                    st.episodes = Load::Ok(list);
                }
                Err(e) => {
                    diagnose::record("Folgen", &format!("{e:?}"));
                    st.episodes = Load::Fail(e.user_message());
                }
            }
        }
        {
            let season_url = {
                let st = self.detail.as_ref().unwrap();
                match &st.details {
                    Load::Ok(d) => st
                        .season_index
                        .and_then(|i| d.seasons.get(i))
                        .map(|s| s.url.clone()),
                    _ => None,
                }
            };
            if let Some(season_url) = season_url {
                let st = self.detail.as_mut().unwrap();
                if st.episodes_for.as_deref() != Some(season_url.as_str()) {
                    st.episodes_for = Some(season_url.clone());
                    st.episodes_rx = None;
                    st.picked_block = None;
                    match self.cache.episodes(&season_url) {
                        Some(cached) => st.episodes = Load::Ok(cached),
                        None => {
                            st.episodes = Load::Loading;
                            st.episodes_rx =
                                Some(spawn_episodes(&ctx, &self.net, st.kind, &season_url));
                        }
                    }
                }
            }
        }

        // "Bis hierher" fertig geladen?
        let earlier_done = widgets::poll_task(&mut self.detail.as_mut().unwrap().mark_rx);
        if let Some(earlier) = earlier_done {
            let target = {
                let st = self.detail.as_mut().unwrap();
                st.mark_busy = false;
                st.mark_target.take()
            };
            if let Some(target) = target {
                match earlier {
                    None => {
                        let st = self.detail.as_mut().unwrap();
                        st.mark_note = Some((
                            "Frühere Staffeln konnten nicht geladen werden. Bitte nochmal versuchen."
                                .to_string(),
                            true,
                        ));
                        st.note_at = Some(Instant::now());
                    }
                    Some(earlier_eps) => {
                        let details = self
                            .detail
                            .as_ref()
                            .unwrap()
                            .details
                            .value()
                            .cloned();
                        let list = self
                            .detail
                            .as_ref()
                            .unwrap()
                            .episodes
                            .value()
                            .cloned()
                            .unwrap_or_default();
                        if let Some(details) = details {
                            let up_to = library_logic::episodes_up_to(&list, &target);
                            let mut all = earlier_eps;
                            all.extend(up_to);
                            let current = self.snapshot().progress;
                            if library_logic::all_watched(&all, &current) {
                                let snap = self.snapshot_mut();
                                for e in &all {
                                    snap.progress.remove(&e.url);
                                }
                            } else {
                                let entries =
                                    watch_logic::watched_entries(&details, &all, &current, now_ms());
                                let snap = self.snapshot_mut();
                                for e in entries {
                                    snap.progress.insert(e.key.clone(), e);
                                }
                            }
                            self.commit_library();
                        }
                    }
                }
            }
        }
        // Fehlermeldung verschwindet nach 5 Sekunden.
        {
            let st = self.detail.as_mut().unwrap();
            if let Some(at) = st.note_at {
                if at.elapsed() > Duration::from_secs(5) {
                    st.mark_note = None;
                    st.note_at = None;
                }
            }
        }

        // Rendern
        let saved = self.snapshot().watchlist;
        let hide_watched = self.settings.hide_watched;
        let mut action_back = false;
        let mut retry_details = false;
        let mut retry_episodes = false;
        let mut pick_season: Option<usize> = None;
        let mut pick_block: Option<usize> = None;
        let mut toggle_fav = false;
        let mut hide_toggled = false;
        let mut play_this: Option<PlayerArgs> = None;
        let mut mark_single: Option<Episode> = None;
        let mut mark_up_to: Option<Episode> = None;
        let mut toggle_season = false;

        {
            let posters = &mut self.posters;
            let st = self.detail.as_mut().unwrap();
            let kind_label = match st.kind {
                Kind::MOVIE => "Film",
                Kind::SERIES => "Serie",
                Kind::ANIME => "Anime",
            };
            ui.horizontal(|ui| {
                if ui.add(crate::theme::tonal_button("Zurück")).clicked() {
                    action_back = true;
                }
                ui.label(RichText::new(kind_label).size(13.5).color(MUTED));
            });
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let details_state = std::mem::replace(&mut st.details, Load::Idle);
                    match details_state {
                        Load::Idle | Load::Loading => {
                            widgets::loading_box(ui, "Wird geladen …");
                            st.details = Load::Loading;
                        }
                        Load::Fail(msg) => {
                            if widgets::error_box(ui, &msg, Some("Nochmal versuchen")) {
                                retry_details = true;
                                st.details = Load::Loading;
                            } else {
                                st.details = Load::Fail(msg);
                            }
                        }
                        Load::Ok(d) => {
                            let resume = watch_logic::resume_entry(&d, &progress);
                            let poster = d
                                .poster
                                .clone()
                                .filter(|p| !p.trim().is_empty())
                                .or_else(|| {
                                    st.poster_fallback
                                        .clone()
                                        .filter(|p| !p.trim().is_empty())
                                });
                            let fallback_ref = st.poster_fallback.clone();

                            // Kopf
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(vec2(110.0, 165.0), Sense::hover());
                                posters.paint(ui, poster.as_deref(), rect, 10.0);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&d.title).size(22.0).strong().color(TEXT),
                                    );
                                    let meta: Vec<String> = [d.year.clone(), d.rating.clone(), d.extra.clone()]
                                        .into_iter()
                                        .flatten()
                                        .filter(|s| !s.trim().is_empty())
                                        .collect();
                                    if !meta.is_empty() {
                                        ui.label(RichText::new(meta.join(" · ")).size(12.5).color(MUTED));
                                    }
                                    if !d.genres.is_empty() {
                                        ui.label(
                                            RichText::new(d.genres.join(", "))
                                                .size(12.5)
                                                .color(ACCENT),
                                        );
                                    }
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if let Some(entry) = &resume {
                                            if ui
                                                .add(crate::theme::primary_button(&resume_label(&d, entry)))
                                                .clicked()
                                            {
                                                let ep = Episode {
                                                    title: entry.title.clone(),
                                                    url: entry.url.clone(),
                                                    number: entry.number,
                                                    season: entry.season,
                                                    is_movie: d.single,
                                                };
                                                play_this = Some(play_args(&d, &ep, fallback_ref.as_ref()));
                                            }
                                        }
                                        if d.single {
                                            if ui
                                                .add(crate::theme::tonal_button("Ansehen"))
                                                .clicked()
                                            {
                                                let ep = Episode {
                                                    title: d.title.clone(),
                                                    url: d.url.clone(),
                                                    number: 1,
                                                    season: 0,
                                                    is_movie: true,
                                                };
                                                play_this = Some(play_args(&d, &ep, fallback_ref.as_ref()));
                                            }
                                        }
                                        let is_saved = saved.contains_key(&d.url);
                                        let fav_text = if is_saved { "In Favoriten" } else { "Favoriten" };
                                        let fav_btn = if is_saved {
                                            crate::theme::primary_button(fav_text)
                                        } else {
                                            crate::theme::tonal_button(fav_text)
                                        };
                                        if ui.add(fav_btn).clicked() {
                                            toggle_fav = true;
                                        }
                                    });
                                });
                            });
                            if let Some(desc) = &d.description {
                                if !desc.trim().is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new(desc).size(14.0).color(MUTED));
                                }
                            }
                            ui.add_space(8.0);

                            // Staffeln
                            if !d.single && !d.seasons.is_empty() {
                                let labels: Vec<String> =
                                    d.seasons.iter().map(|s| s.label.clone()).collect();
                                let selected = st.season_index;
                                if let Some(chosen) = widgets::chip_flow(ui, &labels, selected, true) {
                                    match selected {
                                        Some(cur) if cur == chosen => retry_episodes = true,
                                        _ => pick_season = Some(chosen),
                                    }
                                }
                                ui.add_space(6.0);
                            }

                            // Folgen
                            let episodes_state = std::mem::replace(&mut st.episodes, Load::Idle);
                            match episodes_state {
                                Load::Idle | Load::Loading => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Spinner::new().size(18.0));
                                        ui.label(RichText::new("Wird geladen …").size(13.5).color(MUTED));
                                    });
                                    st.episodes = Load::Loading;
                                }
                                Load::Fail(msg) => {
                                    ui.label(RichText::new(&msg).size(13.0).color(MUTED));
                                    ui.add_space(4.0);
                                    if ui.add(crate::theme::tonal_button("Nochmal versuchen")).clicked() {
                                        retry_episodes = true;
                                        st.episodes = Load::Loading;
                                    } else {
                                        st.episodes = Load::Fail(msg);
                                    }
                                }
                                Load::Ok(list) => {
                                    let blocks = library_logic::episode_blocks(&list);
                                    let default_block = library_logic::block_index_for(&list, &progress);
                                    let active_block = st
                                        .picked_block
                                        .unwrap_or(default_block)
                                        .min(blocks.len().saturating_sub(1));
                                    let in_block: Vec<Episode> = match blocks.get(active_block) {
                                        Some(b) if !d.single => list[b.start..b.end].to_vec(),
                                        _ => list.clone(),
                                    };
                                    let season_all_watched = library_logic::all_watched(&list, &progress);
                                    let shown: Vec<Episode> = if d.single {
                                        list.clone()
                                    } else if hide_watched {
                                        library_logic::unwatched(&in_block, &progress)
                                    } else {
                                        in_block.clone()
                                    };

                                    if !d.single && !list.is_empty() {
                                        let watched = library_logic::watched_count(&list, &progress);
                                        let next = library_logic::next_unwatched(&list, &progress);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(format!("{watched} von {} gesehen", list.len()))
                                                    .size(13.5)
                                                    .color(MUTED)
                                                    .strong(),
                                            );
                                            if widgets::chip(ui, "Gesehene ausblenden", hide_watched, true) {
                                                hide_toggled = true;
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            if let Some(n) = &next {
                                                let label = if n.number > 0 {
                                                    format!("Nächste Folge (E{})", n.number)
                                                } else {
                                                    "Nächste Folge".to_string()
                                                };
                                                if ui.add(crate::theme::tonal_button(&label)).clicked() {
                                                    play_this = Some(play_args(&d, n, fallback_ref.as_ref()));
                                                }
                                            }
                                            let season_label = if season_all_watched {
                                                "Staffel als ungesehen"
                                            } else {
                                                "Staffel als gesehen"
                                            };
                                            if ui.add(crate::theme::tonal_button(season_label)).clicked() {
                                                toggle_season = true;
                                            }
                                        });
                                        if blocks.len() > 1 {
                                            let labels: Vec<String> =
                                                blocks.iter().map(|b| b.label.clone()).collect();
                                            if let Some(i) =
                                                widgets::chip_flow(ui, &labels, Some(active_block), true)
                                            {
                                                pick_block = Some(i);
                                            }
                                        }
                                        if shown.is_empty() {
                                            ui.add_space(4.0);
                                            let msg = if season_all_watched {
                                                "Alle Folgen gesehen."
                                            } else {
                                                "In diesem Bereich sind alle Folgen gesehen."
                                            };
                                            ui.label(RichText::new(msg).size(13.5).color(MUTED));
                                        }
                                        ui.add_space(4.0);
                                    }

                                    for episode in &shown {
                                        let entry = progress.get(&episode.url);
                                        let watched = entry.map(|e| e.finished()).unwrap_or(false);
                                        let pct = entry
                                            .filter(|e| !e.finished())
                                            .map(|e| e.percent())
                                            .filter(|p| *p > 0.0);
                                        let (play, toggle, up) = episode_row(
                                            ui,
                                            episode,
                                            watched,
                                            pct,
                                            !d.single,
                                        );
                                        if play {
                                            play_this = Some(play_args(&d, episode, fallback_ref.as_ref()));
                                        }
                                        if toggle {
                                            mark_single = Some(episode.clone());
                                        }
                                        if up {
                                            mark_up_to = Some(episode.clone());
                                        }
                                    }
                                    ui.add_space(24.0);
                                    st.episodes = Load::Ok(list);
                                }
                            }
                            st.details = Load::Ok(d);
                        }
                    }
                });

            // Hinweis unten (Busy / Fehler)
            if st.mark_busy {
                if let Some((text, is_error)) = &st.mark_note {
                    ui.label(RichText::new(text).size(13.0).color(if *is_error { crate::theme::DANGER } else { MUTED }));
                } else {
                    ui.label(RichText::new("Wird markiert …").size(13.0).color(MUTED));
                }
            } else if let Some((text, _)) = &st.mark_note {
                ui.label(RichText::new(text).size(13.0).color(crate::theme::DANGER));
            }
        }

        // Aktionen anwenden
        if action_back {
            self.go_back();
            return;
        }
        if retry_details {
            let ctx2 = ctx.clone();
            let net = self.net.clone();
            let st = self.detail.as_mut().unwrap();
            st.details = Load::Loading;
            st.load_rx = Some(spawn_details(&ctx2, &net, st.kind, &st.url.clone()));
            st.load_started = true;
        }
        if let Some(index) = pick_season {
            if let Some(st) = self.detail.as_mut() {
                st.season_index = Some(index);
                st.picked_block = None;
                st.episodes_for = None;
                st.episodes = Load::Idle;
                st.episodes_rx = None;
                st.mark_note = None;
                st.note_at = None;
            }
        }
        if let Some(block) = pick_block {
            if let Some(st) = self.detail.as_mut() {
                st.picked_block = Some(block);
            }
        }
        if retry_episodes {
            let season_url = {
                let st = self.detail.as_ref().unwrap();
                match &st.details {
                    Load::Ok(d) => st.season_index.and_then(|i| d.seasons.get(i)).map(|s| s.url.clone()),
                    _ => None,
                }
            };
            if let Some(season_url) = season_url {
                let st = self.detail.as_mut().unwrap();
                st.episodes_for = Some(season_url.clone());
                st.episodes = Load::Loading;
                st.episodes_rx = None;
                let rx = spawn_episodes(&ctx, &self.net, st.kind, &season_url);
                st.episodes_rx = Some(rx);
            }
        }
        if toggle_fav {
            let details = self.detail.as_ref().and_then(|s| s.details.value().cloned());
            let fallback_poster = self
                .detail
                .as_ref()
                .and_then(|s| s.poster_fallback.clone())
                .filter(|p| !p.trim().is_empty());
            if let Some(d) = details {
                let mut removed_url: Option<String> = None;
                {
                    let snap = self.snapshot_mut();
                    if snap.watchlist.contains_key(&d.url) {
                        snap.watchlist.remove(&d.url);
                        removed_url = Some(d.url.clone());
                    } else {
                        let poster = d
                            .poster
                            .clone()
                            .filter(|p| !p.trim().is_empty())
                            .or(fallback_poster);
                        snap.watchlist.insert(
                            d.url.clone(),
                            WatchEntry {
                                url: d.url.clone(),
                                title: d.title.clone(),
                                poster,
                                source: d.source.name().to_string(),
                                kind: d.kind.name().to_string(),
                                added_at: now_ms(),
                            },
                        );
                    }
                }
                self.commit_library();
                if let Some(url) = removed_url {
                    let profile = self.settings.profile.clone();
                    self.new_episodes.remove(&profile, &url);
                    self.new_entries = self.new_episodes.entries();
                }
            }
        }
        if hide_toggled {
            self.settings.hide_watched = !self.settings.hide_watched;
            self.commit_settings();
        }
        if let Some(episode) = mark_single {
            if let Some(d) = self.detail.as_ref().and_then(|s| s.details.value().cloned()) {
                if !self.detail.as_ref().unwrap().mark_busy {
                    let current = self.snapshot().progress;
                    if current.get(&episode.url).map(|e| e.finished()).unwrap_or(false) {
                        self.snapshot_mut().progress.remove(&episode.url);
                    } else {
                        let entries = watch_logic::watched_entries(&d, &[episode], &current, now_ms());
                        let snap = self.snapshot_mut();
                        for e in entries {
                            snap.progress.insert(e.key.clone(), e);
                        }
                    }
                    self.commit_library();
                }
            }
        }
        if let Some(target) = mark_up_to {
            let busy = self.detail.as_ref().unwrap().mark_busy;
            if !busy {
                let info = {
                    let st = self.detail.as_ref().unwrap();
                    match &st.details {
                        Load::Ok(d) => Some((d.seasons.clone(), st.season_index.unwrap_or(0), d.kind)),
                        _ => None,
                    }
                };
                if let Some((seasons, season_index, kind)) = info {
                    let rx = spawn_earlier(
                        &ctx,
                        &self.net,
                        kind,
                        seasons,
                        season_index,
                        self.cache.clone(),
                    );
                    let st = self.detail.as_mut().unwrap();
                    st.mark_busy = true;
                    st.mark_note = None;
                    st.note_at = None;
                    st.mark_target = Some(target);
                    st.mark_rx = Some(rx);
                }
            }
        }
        if toggle_season {
            let info = {
                let st = self.detail.as_ref().unwrap();
                match (&st.details, &st.episodes) {
                    (Load::Ok(d), Load::Ok(list)) => Some((d.clone(), list.clone())),
                    _ => None,
                }
            };
            if let Some((d, list)) = info {
                if !self.detail.as_ref().unwrap().mark_busy {
                    let current = self.snapshot().progress;
                    if library_logic::all_watched(&list, &current) {
                        let snap = self.snapshot_mut();
                        for e in &list {
                            snap.progress.remove(&e.url);
                        }
                    } else {
                        let entries = watch_logic::watched_entries(&d, &list, &current, now_ms());
                        let snap = self.snapshot_mut();
                        for e in entries {
                            snap.progress.insert(e.key.clone(), e);
                        }
                    }
                    self.commit_library();
                }
            }
        }
        if let Some(args) = play_this {
            self.navigate_player(args);
        }
    }
}
