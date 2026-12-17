//! Startseite: Beliebt, A–Z, Genre und Suche.

use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver};
use std::thread;

use eframe::egui::{self, Context, RichText, Ui};

use crate::app::App;
use crate::catalog::sources::{self, Letters};
use crate::core::errors::AppError;
use crate::core::models::{Card, Genre, Kind, PopularRow, ProgressEntry};
use crate::core::net::Net;
use crate::data::{diagnose, library_logic, search, search_history};
use crate::store::{self, Paths};
use crate::core::models::Settings;
use crate::theme::MUTED;
use crate::ui::widgets::{self, Load};

pub const SEC_POPULAR: usize = 0;
pub const SEC_ALPHABET: usize = 1;
pub const SEC_GENRE: usize = 2;
pub const SEC_SEARCH: usize = 3;

const POPULAR_MORE_PAGES: u32 = 6;
const MORE_PAGES: u32 = 3;
const FILTER_ALL_PAGES: u32 = 200;

pub struct HomeState {
    pub kind: Kind,
    pub section: usize,
    pub popular: Option<PopularState>,
    pub alphabet: Option<AlphabetState>,
    pub genre: Option<GenreState>,
    pub search: Option<SearchState>,
}

impl HomeState {
    pub fn new(kind: Kind) -> HomeState {
        HomeState {
            kind,
            section: SEC_POPULAR,
            popular: None,
            alphabet: None,
            genre: None,
            search: None,
        }
    }
}

// --------------------------------------------------------------------------- Beliebt

pub struct PopularState {
    pub items: Load<Vec<PopularRow>>,
    pub rx: Option<Receiver<Result<Vec<PopularRow>, AppError>>>,
    pub selected: usize,
    pub extra: Vec<Card>,
    pub page: u32,
    pub loading_more: bool,
    pub more_done: bool,
    pub more_rx: Option<Receiver<PopularMore>>,
    pub more_run: u64,
}

pub struct PopularMore {
    run: u64,
    added: Vec<Card>,
    page: u32,
    empty: bool,
    error: Option<String>,
}

fn preferred_group(kind: Kind, rows: &[PopularRow]) -> usize {
    if kind == Kind::MOVIE {
        return 0;
    }
    let non_empty: Vec<&PopularRow> = rows.iter().filter(|r| !r.cards.is_empty()).collect();
    non_empty
        .iter()
        .position(|r| r.name.to_lowercase().contains("meistgesehen"))
        .unwrap_or(0)
}

fn spawn_popular_rows(ctx: &Context, net: &Net, kind: Kind) -> Receiver<Result<Vec<PopularRow>, AppError>> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(kind);
        let res = (|| -> Result<Vec<PopularRow>, AppError> {
            let found = source.popular_rows(&net)?;
            if found.is_empty() {
                let cards = source.popular(&net)?;
                Ok(vec![PopularRow {
                    name: "Beliebt".to_string(),
                    cards,
                    more_url: None,
                }])
            } else {
                Ok(found)
            }
        })();
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

fn spawn_popular_more(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    group: PopularRow,
    base: Vec<Card>,
    extra: Vec<Card>,
    page: u32,
    run: u64,
) -> Receiver<PopularMore> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(kind);
        let mut next = page.max(1);
        let limit = next + POPULAR_MORE_PAGES;
        let mut added: Vec<Card> = Vec::new();
        let mut empty = false;
        let mut error = None;
        let mut page_out = page;
        let mut seen: HashSet<String> = base
            .iter()
            .chain(extra.iter())
            .map(|c| c.url.clone())
            .collect();
        while added.is_empty() && next < limit {
            next += 1;
            match source.popular_page(&net, &group, next) {
                Err(e) => {
                    error = Some(format!("{e:?}"));
                    break;
                }
                Ok(fetched) => {
                    if fetched.is_empty() {
                        empty = true;
                        break;
                    }
                    page_out = next;
                    for card in fetched {
                        if seen.insert(card.url.clone()) {
                            added.push(card);
                        }
                    }
                }
            }
        }
        let _ = tx.send(PopularMore {
            run,
            added,
            page: page_out,
            empty,
            error,
        });
        ctx.request_repaint();
    });
    rx
}

fn append_unique(items: &mut Vec<Card>, added: Vec<Card>) {
    let mut seen: HashSet<String> = items.iter().map(|c| c.url.clone()).collect();
    for card in added {
        if seen.insert(card.url.clone()) {
            items.push(card);
        }
    }
}

// --------------------------------------------------------------------------- A–Z

pub struct AlphabetState {
    pub kind: Kind,
    pub letter: String,
    pub items: Vec<Card>,
    pub page: u32,
    pub state: Load<()>,
    pub all_loaded: bool,
    pub more: bool,
    pub loading_all: bool,
    pub filter: String,
    pub filter_open: bool,
    pub auto_failed: bool,
    pub run: u64,
    pub rx: Option<Receiver<(u64, AlphaMsg)>>,
}

pub enum AlphaMsg {
    First(Result<Vec<Card>, AppError>),
    More {
        added: Vec<Card>,
        page: u32,
        empty: bool,
    },
    All {
        added: Vec<Card>,
        page: u32,
        all_loaded: bool,
    },
}

impl AlphabetState {
    fn new(kind: Kind, ctx: &Context, net: &Net) -> AlphabetState {
        let letter = "A".to_string();
        let run = 1;
        let rx = spawn_alpha_first(ctx, net, kind, &letter, run);
        AlphabetState {
            kind,
            letter,
            items: Vec::new(),
            page: 1,
            state: Load::Loading,
            all_loaded: false,
            more: false,
            loading_all: false,
            filter: String::new(),
            filter_open: false,
            auto_failed: false,
            run,
            rx: Some(rx),
        }
    }
}

fn spawn_alpha_first(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    letter: &str,
    run: u64,
) -> Receiver<(u64, AlphaMsg)> {
    let (tx, rx) = channel();
    let net = net.clone();
    let letter = letter.to_string();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let res = sources::of(kind).by_letter(&net, &letter, 1);
        let _ = tx.send((run, AlphaMsg::First(res)));
        ctx.request_repaint();
    });
    rx
}

fn spawn_alpha_more(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    letter: String,
    from: u32,
    run: u64,
) -> Receiver<(u64, AlphaMsg)> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(kind);
        let mut next = from;
        let mut loaded = 0;
        let mut added: Vec<Card> = Vec::new();
        let mut page_out = from.saturating_sub(1);
        let mut empty = false;
        let mut seen: HashSet<String> = HashSet::new();
        while loaded < MORE_PAGES {
            match source.by_letter(&net, &letter, next) {
                Err(e) => {
                    diagnose::record("A-Z", &format!("{e:?}"));
                    break;
                }
                Ok(got) => {
                    if got.is_empty() {
                        empty = true;
                        break;
                    }
                    for card in got {
                        if seen.insert(card.url.clone()) {
                            added.push(card);
                        }
                    }
                    page_out = next;
                    next += 1;
                    loaded += 1;
                }
            }
        }
        let _ = tx.send((
            run,
            AlphaMsg::More {
                added,
                page: page_out,
                empty,
            },
        ));
        ctx.request_repaint();
    });
    rx
}

fn spawn_alpha_all(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    letter: String,
    from_page: u32,
    run: u64,
) -> Receiver<(u64, AlphaMsg)> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(kind);
        let last = from_page.saturating_add(FILTER_ALL_PAGES);
        let mut next = from_page + 1;
        let mut added: Vec<Card> = Vec::new();
        let mut page_out = from_page;
        let mut seen: HashSet<String> = HashSet::new();
        let mut all_loaded = false;
        while next <= last {
            match source.by_letter(&net, &letter, next) {
                Err(e) => {
                    diagnose::record("A-Z", &format!("{e:?}"));
                    break;
                }
                Ok(got) => {
                    if got.is_empty() {
                        all_loaded = true;
                        break;
                    }
                    for card in got {
                        if seen.insert(card.url.clone()) {
                            added.push(card);
                        }
                    }
                    page_out = next;
                    next += 1;
                }
            }
        }
        let _ = tx.send((
            run,
            AlphaMsg::All {
                added,
                page: page_out,
                all_loaded,
            },
        ));
        ctx.request_repaint();
    });
    rx
}

// --------------------------------------------------------------------------- Genre

pub struct GenreState {
    pub kind: Kind,
    pub genres: Load<Vec<Genre>>,
    pub genres_rx: Option<Receiver<Result<Vec<Genre>, AppError>>>,
    pub selected: Option<Genre>,
    pub cards: Load<Vec<Card>>,
    pub cards_rx: Option<Receiver<(u64, Result<Vec<Card>, AppError>)>>,
    pub more_rx: Option<Receiver<GenreMore>>,
    pub page: u32,
    pub extra: Vec<Card>,
    pub loading_more: bool,
    pub more_done: bool,
    pub run: u64,
}

pub struct GenreMore {
    run: u64,
    added: Vec<Card>,
    page: u32,
    done: bool,
}

impl GenreState {
    fn new(kind: Kind, ctx: &Context, net: &Net) -> GenreState {
        let rx = spawn_genres(ctx, net, kind);
        GenreState {
            kind,
            genres: Load::Loading,
            genres_rx: Some(rx),
            selected: None,
            cards: Load::Idle,
            cards_rx: None,
            more_rx: None,
            page: 1,
            extra: Vec::new(),
            loading_more: false,
            more_done: false,
            run: 0,
        }
    }
}

fn spawn_genres(ctx: &Context, net: &Net, kind: Kind) -> Receiver<Result<Vec<Genre>, AppError>> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let res = sources::of(kind).genres(&net);
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

fn spawn_genre_first(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    slug: String,
    run: u64,
) -> Receiver<(u64, Result<Vec<Card>, AppError>)> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let res = sources::of(kind).by_genre(&net, &slug, 1);
        let _ = tx.send((run, res));
        ctx.request_repaint();
    });
    rx
}

fn spawn_genre_more(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    slug: String,
    base: Vec<Card>,
    extra: Vec<Card>,
    page: u32,
    run: u64,
) -> Receiver<GenreMore> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let source = sources::of(kind);
        let mut next = page;
        let mut loaded = 0;
        let mut added: Vec<Card> = Vec::new();
        let mut page_out = page;
        let mut done = false;
        let mut seen: HashSet<String> = base
            .iter()
            .chain(extra.iter())
            .map(|c| c.url.clone())
            .collect();
        while loaded < MORE_PAGES {
            match source.by_genre(&net, &slug, next + 1) {
                Err(e) => {
                    diagnose::record("Genre", &format!("{e:?}"));
                    break;
                }
                Ok(got) => {
                    if got.is_empty() {
                        done = true;
                        break;
                    }
                    next += 1;
                    page_out = next;
                    for card in got {
                        if seen.insert(card.url.clone()) {
                            added.push(card);
                        }
                    }
                    loaded += 1;
                }
            }
        }
        let _ = tx.send(GenreMore {
            run,
            added,
            page: page_out,
            done,
        });
        ctx.request_repaint();
    });
    rx
}

// --------------------------------------------------------------------------- Suche

pub struct SearchState {
    pub kind: Kind,
    pub query: String,
    pub results: Load<Vec<Card>>,
    pub search_all: bool,
    pub rx: Option<Receiver<(u64, String, Result<Vec<Card>, AppError>)>>,
    pub seq: u64,
    pub searched_scope: Option<i32>,
}

impl SearchState {
    fn new(kind: Kind, _settings: &Settings) -> SearchState {
        SearchState {
            kind,
            query: String::new(),
            results: Load::Idle,
            search_all: false,
            rx: None,
            seq: 0,
            searched_scope: None,
        }
    }
}

pub fn scope_index(kind: Kind, all: bool) -> i32 {
    if all {
        0
    } else {
        1 + kind.index() as i32
    }
}

fn spawn_search(
    ctx: &Context,
    net: &Net,
    kind: Kind,
    clean: String,
    all: bool,
    seq: u64,
) -> Receiver<(u64, String, Result<Vec<Card>, AppError>)> {
    let (tx, rx) = channel();
    let net = net.clone();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let res = (|| -> Result<Vec<Card>, AppError> {
            let found = if all {
                search::all(&net, &clean)?
            } else {
                search::one(&net, kind, &clean)?
            };
            Ok(search::relevance(found, &clean))
        })();
        let _ = tx.send((seq, clean, res));
        ctx.request_repaint();
    });
    rx
}

fn remember_search(settings: &mut Settings, paths: &Paths, scope: i32, text: &str) {
    let key = scope.to_string();
    let existing = settings.searches.get(&key).cloned().unwrap_or_default();
    let next = search_history::add(existing, text);
    if next.is_empty() {
        settings.searches.remove(&key);
    } else {
        settings.searches.insert(key, next);
    }
    store::save_settings(paths, settings);
}

fn diag(tag: &str, e: &AppError) {
    diagnose::record(tag, &format!("{e:?}"));
}

// --------------------------------------------------------------------------- Oberfläche

impl App {
    pub fn ui_home(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();

        let kind_labels: Vec<String> = Kind::ALL.iter().map(|k| k.label().to_string()).collect();
        let kind_index = Kind::ALL
            .iter()
            .position(|k| *k == self.home.kind)
            .unwrap_or(0);
        if let Some(i) = widgets::chip_flow(ui, &kind_labels, Some(kind_index), false) {
            if i != kind_index {
                self.home = HomeState::new(Kind::ALL[i]);
            }
        }
        ui.add_space(2.0);

        let sec_labels: Vec<String> = ["Beliebt", "A–Z", "Genre", "Suche"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if let Some(i) = widgets::chip_flow(ui, &sec_labels, Some(self.home.section), true) {
            if i != self.home.section {
                self.home.section = i;
                self.home.popular = None;
                self.home.alphabet = None;
                self.home.genre = None;
                self.home.search = None;
            }
        }
        ui.add_space(8.0);

        let kind = self.home.kind;
        match self.home.section {
            SEC_POPULAR => {
                if self.home.popular.is_none() {
                    let items = Load::Loading;
                    let rx = spawn_popular_rows(&ctx, &self.net, kind);
                    self.home.popular = Some(PopularState {
                        items,
                        rx: Some(rx),
                        selected: 0,
                        extra: Vec::new(),
                        page: 0,
                        loading_more: false,
                        more_done: false,
                        more_rx: None,
                        more_run: 0,
                    });
                }
            }
            SEC_ALPHABET => {
                if self.home.alphabet.is_none() {
                    self.home.alphabet = Some(AlphabetState::new(kind, &ctx, &self.net));
                }
            }
            SEC_GENRE => {
                if self.home.genre.is_none() {
                    self.home.genre = Some(GenreState::new(kind, &ctx, &self.net));
                }
            }
            _ => {
                if self.home.search.is_none() {
                    self.home.search = Some(SearchState::new(kind, &self.settings));
                }
            }
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let section = self.home.section;
                match section {
                    SEC_POPULAR => self.home_popular(ui, &ctx),
                    SEC_ALPHABET => self.home_alphabet(ui, &ctx),
                    SEC_GENRE => self.home_genre(ui, &ctx),
                    _ => self.home_search(ui, &ctx),
                }
            });
    }

    fn home_popular(&mut self, ui: &mut Ui, ctx: &Context) {
        let progress = self.snapshot().progress;
        let continue_entries = library_logic::home_row(&progress, Some(self.home.kind));
        let mut action_open: Option<Card> = None;
        let mut action_play: Option<ProgressEntry> = None;

        {
            let App {
                home,
                posters,
                net,
                ..
            } = self;
            let Some(pop) = home.popular.as_mut() else {
                return;
            };

            if let Some(res) = widgets::poll_task(&mut pop.rx) {
                pop.extra.clear();
                pop.page = 0;
                pop.more_done = false;
                pop.loading_more = false;
                pop.more_rx = None;
                pop.more_run += 1;
                match res {
                    Ok(rows) => {
                        pop.selected = preferred_group(home.kind, &rows);
                        pop.items = Load::Ok(rows);
                    }
                    Err(e) => {
                        diag("Beliebt", &e);
                        pop.items = Load::Fail(e.user_message());
                    }
                }
            }
            if let Some(m) = widgets::poll_task(&mut pop.more_rx) {
                pop.loading_more = false;
                if m.run == pop.more_run {
                    if let Some(err) = &m.error {
                        diagnose::record("Beliebt", err);
                    }
                    if m.page > 0 {
                        pop.page = m.page;
                    }
                    if !m.added.is_empty() {
                        append_unique(&mut pop.extra, m.added);
                    } else if m.empty {
                        pop.more_done = true;
                    }
                }
            }

            if !continue_entries.is_empty() {
                widgets::section_title(ui, "Weiterschauen");
                let mut clicked: Option<ProgressEntry> = None;
                egui::ScrollArea::horizontal()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for entry in &continue_entries {
                                if widgets::continue_card(ui, posters, entry) {
                                    clicked = Some(entry.clone());
                                }
                            }
                        });
                    });
                if let Some(e) = clicked {
                    action_play = Some(e);
                }
                ui.add_space(8.0);
            }

            let state = std::mem::replace(&mut pop.items, Load::Idle);
            match state {
                Load::Idle | Load::Loading => {
                    widgets::loading_box(ui, "Wird geladen …");
                    pop.items = Load::Loading;
                }
                Load::Fail(msg) => {
                    if widgets::error_box(ui, &msg, Some("Nochmal versuchen")) {
                        pop.rx = Some(spawn_popular_rows(ctx, net, home.kind));
                        pop.items = Load::Loading;
                    } else {
                        pop.items = Load::Fail(msg);
                    }
                }
                Load::Ok(rows) => {
                    let non_empty: Vec<PopularRow> = rows
                        .iter()
                        .filter(|r| !r.cards.is_empty())
                        .cloned()
                        .collect();
                    if non_empty.is_empty() {
                        widgets::empty_box(ui, "Keine Inhalte gefunden.");
                        pop.items = Load::Ok(rows);
                    } else {
                    let index = pop.selected.min(non_empty.len() - 1);
                    if non_empty.len() > 1 {
                        let labels: Vec<String> = non_empty.iter().map(|r| r.name.clone()).collect();
                        if let Some(next) = widgets::chip_flow(ui, &labels, Some(index), true) {
                            if next != pop.selected {
                                pop.selected = next;
                                pop.extra.clear();
                                pop.page = 0;
                                pop.more_done = false;
                                pop.loading_more = false;
                                pop.more_rx = None;
                                pop.more_run += 1;
                            }
                            ui.add_space(6.0);
                        }
                    }
                    let index = pop.selected.min(non_empty.len() - 1);
                    let group = non_empty[index].clone();
                    let mut cards = group.cards.clone();
                    cards.extend(pop.extra.clone());
                    if let Some(card) = widgets::poster_grid(ui, posters, &cards, false) {
                        action_open = Some(card);
                    }
                    if group.more_url.is_some() && !pop.more_done {
                        ui.add_space(8.0);
                        let label = if pop.loading_more {
                            "Wird geladen …"
                        } else {
                            "Mehr laden"
                        };
                        let width = ui.available_width();
                        if ui
                            .add_sized([width, 40.0], crate::theme::tonal_button(label))
                            .clicked()
                            && !pop.loading_more
                        {
                            pop.more_run += 1;
                            let run = pop.more_run;
                            pop.loading_more = true;
                            let net2 = net.clone();
                            pop.more_rx = Some(spawn_popular_more(
                                ctx,
                                &net2,
                                home.kind,
                                group.clone(),
                                group.cards.clone(),
                                pop.extra.clone(),
                                pop.page,
                                run,
                            ));
                        }
                    }
                    pop.items = Load::Ok(rows);
                    }
                }
            }
        }

        if let Some(card) = action_open {
            self.navigate_detail(&card);
        } else if let Some(entry) = action_play {
            self.play_progress(&entry);
        }
    }

    fn home_alphabet(&mut self, ui: &mut Ui, ctx: &Context) {
        let mut action_open: Option<Card> = None;
        {
            let App {
                home,
                posters,
                net,
                ..
            } = self;
            let Some(alp) = home.alphabet.as_mut() else {
                return;
            };

            if let Some((run, msg)) = widgets::poll_task(&mut alp.rx) {
                if run == alp.run {
                    match msg {
                        AlphaMsg::First(res) => {
                            alp.more = false;
                            alp.loading_all = false;
                            match res {
                                Ok(cards) => {
                                    alp.all_loaded = cards.is_empty();
                                    alp.items = cards;
                                    alp.page = 1;
                                    alp.state = Load::Ok(());
                                }
                                Err(e) => {
                                    diag("A-Z", &e);
                                    alp.state = Load::Fail(e.user_message());
                                }
                            }
                        }
                        AlphaMsg::More {
                            added,
                            page,
                            empty,
                        } => {
                            alp.more = false;
                            append_unique(&mut alp.items, added);
                            if page > 0 {
                                alp.page = page;
                            }
                            if empty {
                                alp.all_loaded = true;
                            }
                        }
                        AlphaMsg::All {
                            added,
                            page,
                            all_loaded,
                        } => {
                            alp.loading_all = false;
                            append_unique(&mut alp.items, added);
                            if page > 0 {
                                alp.page = page;
                            }
                            if all_loaded {
                                alp.all_loaded = true;
                            } else {
                                alp.auto_failed = true;
                            }
                        }
                    }
                }
            }

            let needle = if alp.filter_open {
                alp.filter.trim().to_string()
            } else {
                String::new()
            };
            if !needle.is_empty()
                && alp.state.is_ok()
                && !alp.all_loaded
                && !alp.more
                && !alp.loading_all
                && !alp.auto_failed
                && alp.rx.is_none()
            {
                alp.run += 1;
                let run = alp.run;
                alp.loading_all = true;
                let net2 = net.clone();
                let letter = alp.letter.clone();
                let page = alp.page;
                alp.rx = Some(spawn_alpha_all(ctx, &net2, home.kind, letter, page, run));
            }

            // Buchstabenleiste
            let letters = Letters::all();
            let letter_labels: Vec<String> = letters.iter().map(|l| Letters::label(l)).collect();
            let selected = letters.iter().position(|l| *l == alp.letter);
            if let Some(i) = widgets::chip_flow(ui, &letter_labels, selected, true) {
                let next = letters[i].clone();
                if next != alp.letter {
                    alp.letter = next;
                    alp.items.clear();
                    alp.page = 1;
                    alp.all_loaded = false;
                    alp.more = false;
                    alp.loading_all = false;
                    alp.filter.clear();
                    alp.filter_open = false;
                    alp.auto_failed = false;
                    alp.state = Load::Loading;
                    alp.run += 1;
                    let run = alp.run;
                    let net2 = net.clone();
                    let letter = alp.letter.clone();
                    alp.rx = Some(spawn_alpha_first(ctx, &net2, home.kind, &letter, run));
                }
            }
            ui.add_space(4.0);

            // Filter
            let filter_label = if alp.filter_open { "Filter aus" } else { "Filter" };
            let toggle_clicked = widgets::chip(ui, filter_label, alp.filter_open, false);
            if toggle_clicked {
                if alp.filter_open {
                    alp.filter_open = false;
                    alp.filter.clear();
                    alp.auto_failed = false;
                } else {
                    alp.filter_open = true;
                }
            }
            if alp.filter_open {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut alp.filter)
                        .hint_text("Im Verzeichnis filtern")
                        .desired_width(ui.available_width()),
                );
                if resp.changed() {
                    alp.auto_failed = false;
                }
            }
            ui.add_space(6.0);

            let shown: Vec<Card> = if needle.is_empty() {
                alp.items.clone()
            } else {
                alp.items
                    .iter()
                    .filter(|c| search::matches(&c.title, &needle))
                    .cloned()
                    .collect()
            };

            let state = std::mem::replace(&mut alp.state, Load::Idle);
            match state {
                Load::Idle | Load::Loading => {
                    widgets::loading_box(ui, "Wird geladen …");
                    alp.state = Load::Loading;
                }
                Load::Fail(msg) => {
                    if widgets::error_box(ui, &msg, Some("Nochmal versuchen")) {
                        alp.run += 1;
                        let run = alp.run;
                        let net2 = net.clone();
                        let letter = alp.letter.clone();
                        alp.rx = Some(spawn_alpha_first(ctx, &net2, home.kind, &letter, run));
                        alp.state = Load::Loading;
                    } else {
                        alp.state = Load::Fail(msg);
                    }
                }
                Load::Ok(()) => {
                    if shown.is_empty() && (alp.loading_all || alp.more) {
                        widgets::loading_box(ui, "Wird geladen …");
                    } else if shown.is_empty() {
                        let label = Letters::label(&alp.letter);
                        widgets::empty_box(ui, &format!("Unter „{label}“ steht nichts."));
                    } else {
                        if let Some(card) = widgets::poster_grid(ui, posters, &shown, false) {
                            action_open = Some(card);
                        }
                        if !alp.all_loaded {
                            ui.add_space(8.0);
                            let label = if alp.more || alp.loading_all {
                                "Wird geladen …".to_string()
                            } else {
                                format!("Mehr laden ({})", shown.len())
                            };
                            let width = ui.available_width();
                            if ui
                                .add_sized([width, 40.0], crate::theme::tonal_button(&label))
                                .clicked()
                                && !alp.more
                                && !alp.loading_all
                            {
                                alp.run += 1;
                                let run = alp.run;
                                alp.more = true;
                                let net2 = net.clone();
                                let letter = alp.letter.clone();
                                let from = alp.page + 1;
                                alp.rx = Some(spawn_alpha_more(ctx, &net2, home.kind, letter, from, run));
                            }
                        }
                    }
                    alp.state = Load::Ok(());
                }
            }
        }
        if let Some(card) = action_open {
            self.navigate_detail(&card);
        }
    }

    fn home_genre(&mut self, ui: &mut Ui, ctx: &Context) {
        let mut action_open: Option<Card> = None;
        {
            let App {
                home,
                posters,
                net,
                ..
            } = self;
            let Some(g) = home.genre.as_mut() else {
                return;
            };

            if let Some(res) = widgets::poll_task(&mut g.genres_rx) {
                match res {
                    Ok(list) => g.genres = Load::Ok(list),
                    Err(e) => {
                        diag("Genre", &e);
                        g.genres = Load::Fail(e.user_message());
                    }
                }
            }
            if let Some((run, res)) = widgets::poll_task(&mut g.cards_rx) {
                if run == g.run {
                    match res {
                        Ok(cards) => g.cards = Load::Ok(cards),
                        Err(e) => {
                            diag("Genre", &e);
                            g.cards = Load::Fail(e.user_message());
                        }
                    }
                }
            }
            if let Some(m) = widgets::poll_task(&mut g.more_rx) {
                if m.run == g.run {
                    g.loading_more = false;
                    if !m.added.is_empty() {
                        append_unique(&mut g.extra, m.added);
                    }
                    if m.page > 0 {
                        g.page = m.page;
                    }
                    if m.done {
                        g.more_done = true;
                    }
                }
            }

            // Genres
            let mut pick: Option<usize> = None;
            let mut retry_genres = false;
            let genres_state = std::mem::replace(&mut g.genres, Load::Idle);
            match genres_state {
                Load::Idle | Load::Loading => {
                    widgets::loading_box(ui, "Wird geladen …");
                    g.genres = Load::Loading;
                }
                Load::Fail(msg) => {
                    if widgets::error_box(ui, &msg, Some("Nochmal versuchen")) {
                        retry_genres = true;
                    } else {
                        g.genres = Load::Fail(msg);
                    }
                }
                Load::Ok(list) => {
                    let mut labels = vec!["Alle Genres".to_string()];
                    labels.extend(list.iter().map(|x| x.name.clone()));
                    let selected_index = match &g.selected {
                        None => 0,
                        Some(sel) => list
                            .iter()
                            .position(|x| x.slug == sel.slug)
                            .map(|i| i + 1)
                            .unwrap_or(0),
                    };
                    if let Some(i) = widgets::chip_flow(ui, &labels, Some(selected_index), true) {
                        pick = Some(i);
                    }
                    g.genres = Load::Ok(list);
                }
            }
            if retry_genres {
                g.genres = Load::Loading;
                g.genres_rx = Some(spawn_genres(ctx, net, home.kind));
            }

            if let Some(i) = pick {
                let next = match &g.genres {
                    Load::Ok(list) => {
                        if i == 0 {
                            None
                        } else {
                            list.get(i - 1).cloned()
                        }
                    }
                    _ => None,
                };
                let same = match (&next, &g.selected) {
                    (Some(a), Some(b)) => a.slug == b.slug,
                    (None, None) => true,
                    _ => false,
                };
                g.run += 1;
                g.more_rx = None;
                g.loading_more = false;
                g.extra.clear();
                g.page = 1;
                g.more_done = false;
                if same {
                    if let Some(sel) = &g.selected {
                        let slug = sel.slug.clone();
                        let run = g.run;
                        let net2 = net.clone();
                        g.cards = Load::Loading;
                        g.cards_rx = Some(spawn_genre_first(ctx, &net2, home.kind, slug, run));
                    }
                } else {
                    g.selected = next;
                    match &g.selected {
                        Some(sel) => {
                            let slug = sel.slug.clone();
                            let run = g.run;
                            let net2 = net.clone();
                            g.cards = Load::Loading;
                            g.cards_rx = Some(spawn_genre_first(ctx, &net2, home.kind, slug, run));
                        }
                        None => {
                            g.cards = Load::Idle;
                            g.cards_rx = None;
                        }
                    }
                }
            }
            ui.add_space(6.0);

            let mut retry_cards = false;
            let cards_state = std::mem::replace(&mut g.cards, Load::Idle);
            match cards_state {
                Load::Idle => {
                    widgets::empty_box(ui, "Wähle ein Genre.");
                    g.cards = Load::Idle;
                }
                Load::Loading => {
                    widgets::loading_box(ui, "Wird geladen …");
                    g.cards = Load::Loading;
                }
                Load::Fail(msg) => {
                    if widgets::error_box(ui, &msg, Some("Nochmal versuchen")) {
                        retry_cards = true;
                    } else {
                        g.cards = Load::Fail(msg);
                    }
                }
                Load::Ok(list) => {
                    let mut cards = list.clone();
                    cards.extend(g.extra.clone());
                    if let Some(card) = widgets::poster_grid(ui, posters, &cards, false) {
                        action_open = Some(card);
                    }
                    if !g.more_done {
                        ui.add_space(8.0);
                        let label = if g.loading_more {
                            "Wird geladen …"
                        } else {
                            "Mehr laden"
                        };
                        let width = ui.available_width();
                        if ui
                            .add_sized([width, 40.0], crate::theme::tonal_button(label))
                            .clicked()
                            && !g.loading_more
                        {
                            if let Some(sel) = g.selected.clone() {
                                g.run += 1;
                                let run = g.run;
                                g.loading_more = true;
                                let net2 = net.clone();
                                g.more_rx = Some(spawn_genre_more(
                                    ctx,
                                    &net2,
                                    home.kind,
                                    sel.slug.clone(),
                                    list.clone(),
                                    g.extra.clone(),
                                    g.page,
                                    run,
                                ));
                            }
                        }
                    }
                    g.cards = Load::Ok(list);
                }
            }
            if retry_cards {
                if let Some(sel) = g.selected.clone() {
                    g.run += 1;
                    let run = g.run;
                    let net2 = net.clone();
                    g.cards = Load::Loading;
                    g.cards_rx = Some(spawn_genre_first(ctx, &net2, home.kind, sel.slug, run));
                }
            }
        }
        if let Some(card) = action_open {
            self.navigate_detail(&card);
        }
    }

    fn home_search(&mut self, ui: &mut Ui, ctx: &Context) {
        let mut action_open: Option<Card> = None;
        {
            let App {
                home,
                posters,
                net,
                settings,
                paths,
                ..
            } = self;
            let kind = home.kind;
            let Some(s) = home.search.as_mut() else {
                return;
            };

            if let Some((seq, clean, res)) = widgets::poll_task(&mut s.rx) {
                if seq == s.seq {
                    match res {
                        Ok(cards) => {
                            s.results = Load::Ok(cards);
                            let scope = s.searched_scope.unwrap_or_else(|| scope_index(kind, s.search_all));
                            remember_search(settings, paths, scope, &clean);
                        }
                        Err(e) => {
                            diag("Suche", &e);
                            s.results = Load::Fail(e.user_message());
                        }
                    }
                }
            }

            let mut do_search = false;
            let mut query_changed_by_chip: Option<String> = None;

            let width = (ui.available_width() - 110.0).max(160.0);
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut s.query)
                        .hint_text("Titel suchen")
                        .desired_width(width),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_search = true;
                }
                if ui.add(crate::theme::primary_button("Suchen")).clicked() {
                    do_search = true;
                }
            });
            ui.add_space(4.0);
            if widgets::chip(ui, "Alle Kategorien", s.search_all, true) {
                s.search_all = !s.search_all;
                let scope = scope_index(kind, s.search_all);
                if !s.query.trim().is_empty() && s.searched_scope != Some(scope) {
                    do_search = true;
                }
            }
            ui.add_space(6.0);

            let scope = scope_index(kind, s.search_all);
            let history = settings.history(scope);
            if !history.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    ui.label(RichText::new("Zuletzt gesucht:").size(12.5).color(MUTED));
                    for term in &history {
                        if widgets::chip(ui, term, false, false) {
                            query_changed_by_chip = Some(term.clone());
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Verlauf löschen").size(12.5).color(MUTED))
                                .fill(egui::Color32::TRANSPARENT)
                                .stroke(egui::Stroke::NONE),
                        )
                        .clicked()
                    {
                        settings.searches.remove(&scope.to_string());
                        store::save_settings(paths, settings);
                    }
                });
                ui.add_space(6.0);
            }

            if let Some(term) = query_changed_by_chip {
                s.query = term;
                do_search = true;
            }
            if do_search {
                let clean = s.query.trim().to_string();
                if !clean.is_empty() {
                    s.seq += 1;
                    let seq = s.seq;
                    let scope = scope_index(kind, s.search_all);
                    s.searched_scope = Some(scope);
                    s.results = Load::Loading;
                    let net2 = net.clone();
                    s.rx = Some(spawn_search(ctx, &net2, kind, clean, s.search_all, seq));
                }
            }

            let state = std::mem::replace(&mut s.results, Load::Idle);
            match state {
                Load::Idle => {
                    widgets::empty_box(ui, "Tippe einen Titel ein.");
                    s.results = Load::Idle;
                }
                Load::Loading => {
                    widgets::loading_box(ui, "Wird geladen …");
                    s.results = Load::Loading;
                }
                Load::Fail(msg) => {
                    if widgets::error_box(ui, &msg, Some("Nochmal versuchen")) {
                        let clean = s.query.trim().to_string();
                        if !clean.is_empty() {
                            s.seq += 1;
                            let seq = s.seq;
                            let scope = scope_index(kind, s.search_all);
                            s.searched_scope = Some(scope);
                            s.results = Load::Loading;
                            let net2 = net.clone();
                            s.rx = Some(spawn_search(ctx, &net2, kind, clean, s.search_all, seq));
                        } else {
                            s.results = Load::Idle;
                        }
                    } else {
                        s.results = Load::Fail(msg);
                    }
                }
                Load::Ok(cards) => {
                    if cards.is_empty() {
                        let query = s.query.trim().to_string();
                        let message = if s.search_all {
                            format!("Kein Treffer für „{query}“.")
                        } else {
                            format!("Kein Treffer für „{query}“ in {}.", kind.label())
                        };
                        widgets::empty_box(ui, &message);
                    } else if let Some(card) = widgets::poster_grid(ui, posters, &cards, s.search_all) {
                        action_open = Some(card);
                    }
                    s.results = Load::Ok(cards);
                }
            }
        }
        if let Some(card) = action_open {
            self.navigate_detail(&card);
        }
    }
}
