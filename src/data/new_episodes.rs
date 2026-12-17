//! Prüfung der Favoritenliste auf neue Folgen, der Speicher dafür und die
//! Regeln für den Zeitabstand.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use crate::core::errors::AppResult;
use crate::core::models::{
    Details, Episode, Kind, NewEpisodeInfo, NewEpisodesFile, WatchEntry,
};
use crate::data::cache::ContentCache;
use crate::data::library_logic::kind_of;

// ---------------------------------------------------------------------------
// Regeln für den Zeitabstand
// ---------------------------------------------------------------------------

pub struct CheckInterval;

impl CheckInterval {
    pub const MIN_HOURS: i32 = 1;
    pub const MAX_HOURS: i32 = 48;
    pub const DEFAULT_HOURS: i32 = 12;
    pub const HOUR_MS: i64 = 60 * 60 * 1000;

    pub fn clamp(hours: i32) -> i32 {
        hours.clamp(Self::MIN_HOURS, Self::MAX_HOURS)
    }

    pub fn interval_ms(hours: i32) -> i64 {
        Self::clamp(hours) as i64 * Self::HOUR_MS
    }

    /// True, wenn eine Prüfung fällig ist, auch wenn es noch keine gab.
    pub fn is_due(last_check_at: Option<i64>, now: i64, hours: i32) -> bool {
        match last_check_at {
            None => true,
            Some(last) => now - last >= Self::interval_ms(hours),
        }
    }
}

/// Wie oft die App die Favoritenliste prüft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckMode {
    Background,
    Foreground,
    Off,
}

impl CheckMode {
    pub const ALL: [CheckMode; 3] = [CheckMode::Background, CheckMode::Foreground, CheckMode::Off];

    pub fn parse(raw: Option<&str>) -> CheckMode {
        match raw {
            Some("BACKGROUND") => CheckMode::Background,
            Some("FOREGROUND") => CheckMode::Foreground,
            Some("OFF") => CheckMode::Off,
            _ => CheckMode::Background,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            CheckMode::Background => "BACKGROUND",
            CheckMode::Foreground => "FOREGROUND",
            CheckMode::Off => "OFF",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            CheckMode::Background => "An",
            CheckMode::Foreground => "Nur im Vordergrund",
            CheckMode::Off => "Aus",
        }
    }
}

// ---------------------------------------------------------------------------
// Reine Helfer
// ---------------------------------------------------------------------------

/// Folgen von `fresh`, die noch nicht in der Liste `saved` waren. Eine fehlende
/// Liste ist ein erster Blick: Nichts zählt als neu, außer die ganze Staffel
/// ist neu (`new_season`) und der Titel selbst war bekannt.
pub fn added(saved: Option<&[Episode]>, fresh: &[Episode], new_season: bool) -> Vec<Episode> {
    let mut unique: Vec<Episode> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for episode in fresh {
        if seen.insert(episode.url.clone()) {
            unique.push(episode.clone());
        }
    }
    let Some(saved) = saved else {
        return if new_season { unique } else { Vec::new() };
    };
    let known: HashSet<&str> = saved.iter().map(|e| e.url.as_str()).collect();
    unique
        .into_iter()
        .filter(|e| !known.contains(e.url.as_str()))
        .collect()
}

/// Die höchste Staffelnummer der neuen Folgen oder die Staffel der Liste.
pub fn season_of(episodes: &[Episode], fallback: Option<i32>) -> Option<i32> {
    let from_episodes = episodes
        .iter()
        .map(|e| e.season)
        .filter(|s| *s > 0)
        .max();
    if from_episodes.is_some() {
        return from_episodes;
    }
    fallback.filter(|s| *s > 0)
}

/// Beschriftung für die Liste in "Neue Folgen", z. B. "2 neue Folgen (Staffel 3)".
pub fn label(count: i32, season: Option<i32>) -> String {
    let head = if count == 1 {
        "1 neue Folge".to_string()
    } else {
        format!("{count} neue Folgen")
    };
    match season {
        Some(s) if s > 0 => format!("{head} (Staffel {s})"),
        _ => head,
    }
}

// ---------------------------------------------------------------------------
// Speicher
// ---------------------------------------------------------------------------

type ReadFn = Box<dyn Fn() -> Option<String> + Send + Sync>;
type WriteFn = Box<dyn Fn(&str) + Send + Sync>;
type NowFn = Box<dyn Fn() -> i64 + Send + Sync>;

struct Inner {
    loaded: bool,
    data: NewEpisodesFile,
}

/// Speichert die Titel mit ungesehenen neuen Folgen je Profil und den Zeitpunkt
/// der letzten Prüfung. Die Einträge bleiben, bis der Titel geöffnet wird oder
/// die Favoritenliste verlässt.
pub struct NewEpisodesStore {
    read: ReadFn,
    write: WriteFn,
    now: NowFn,
    inner: Mutex<Inner>,
}

impl NewEpisodesStore {
    pub fn new(read: ReadFn, write: WriteFn, now: NowFn) -> NewEpisodesStore {
        NewEpisodesStore {
            read,
            write,
            now,
            inner: Mutex::new(Inner {
                loaded: false,
                data: NewEpisodesFile::default(),
            }),
        }
    }

    fn ensure_loaded(inner: &mut Inner, read: &ReadFn) {
        if !inner.loaded {
            inner.loaded = true;
            inner.data = read()
                .and_then(|text| serde_json::from_str::<NewEpisodesFile>(&text).ok())
                .unwrap_or_default();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn publish(&self, data: &NewEpisodesFile) {
        if let Ok(text) = serde_json::to_string(data) {
            (self.write)(&text);
        }
    }

    /// Alle Einträge aller Profile.
    pub fn entries(&self) -> BTreeMap<String, BTreeMap<String, NewEpisodeInfo>> {
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        inner.data.profiles.clone()
    }

    pub fn for_profile(&self, profile: &str) -> BTreeMap<String, NewEpisodeInfo> {
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        inner.data.profiles.get(profile).cloned().unwrap_or_default()
    }

    /// Fügt neue Folgen zum Eintrag hinzu. Ein ungesehener Eintrag behält seine ältere Zahl.
    pub fn add(&self, profile: &str, url: &str, count: i32, season: Option<i32>) {
        if count <= 0 {
            return;
        }
        let now = (self.now)();
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        let old = inner.data.profiles.get(profile).cloned().unwrap_or_default();
        let prev = old.get(url);
        let merged = NewEpisodeInfo {
            count: prev.map(|p| p.count).unwrap_or(0) + count,
            season: [prev.and_then(|p| p.season), season]
                .into_iter()
                .flatten()
                .max(),
            updated_at: now,
        };
        let mut next_profile = old;
        next_profile.insert(url.to_string(), merged);
        inner
            .data
            .profiles
            .insert(profile.to_string(), next_profile);
        self.publish(&inner.data);
    }

    pub fn remove(&self, profile: &str, url: &str) {
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        let old = inner.data.profiles.get(profile).cloned().unwrap_or_default();
        if !old.contains_key(url) {
            return;
        }
        let mut next_profile = old.clone();
        next_profile.remove(url);
        if next_profile.is_empty() {
            inner.data.profiles.remove(profile);
        } else {
            inner.data.profiles.insert(profile.to_string(), next_profile);
        }
        self.publish(&inner.data);
    }

    /// Entfernt Einträge, deren Titel nicht mehr in der Favoritenliste sind.
    pub fn prune(&self, profile: &str, keep: &HashSet<String>) {
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        let old = inner.data.profiles.get(profile).cloned().unwrap_or_default();
        let next_profile: BTreeMap<String, NewEpisodeInfo> = old
            .iter()
            .filter(|(key, _)| keep.contains(*key))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if next_profile.len() == old.len() {
            return;
        }
        if next_profile.is_empty() {
            inner.data.profiles.remove(profile);
        } else {
            inner.data.profiles.insert(profile.to_string(), next_profile);
        }
        self.publish(&inner.data);
    }

    pub fn last_check_at(&self, profile: &str) -> Option<i64> {
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        inner.data.last_check.get(profile).copied()
    }

    pub fn set_last_check_at(&self, profile: &str, at: i64) {
        let mut inner = self.lock();
        Self::ensure_loaded(&mut inner, &self.read);
        inner.data.last_check.insert(profile.to_string(), at);
        self.publish(&inner.data);
    }
}

// ---------------------------------------------------------------------------
// Prüfung
// ---------------------------------------------------------------------------

/// Vergleicht die frischen Details und Folgenlisten jedes Favoritentitels mit
/// den Listen im Cache. Die Netzaufrufe werden hereingereicht, damit ein Test
/// den Vergleich ohne Oberfläche prüfen kann. Gibt die Zahl der Titel mit neuen
/// Folgen aus diesem Lauf zurück.
pub fn check(
    profile: &str,
    watchlist: &[WatchEntry],
    cache: &ContentCache,
    store: &NewEpisodesStore,
    fetch_details: &dyn Fn(Kind, &str) -> AppResult<Details>,
    fetch_episodes: &dyn Fn(Kind, &str) -> AppResult<Vec<Episode>>,
) -> i32 {
    let keep: HashSet<String> = watchlist.iter().map(|w| w.url.clone()).collect();
    store.prune(profile, &keep);
    let mut changed = 0i32;
    for entry in watchlist {
        let kind = kind_of(&entry.kind);
        // Filme haben keine Folgen, also gibt es nichts zu prüfen.
        if kind == Kind::MOVIE {
            continue;
        }
        let saved_details = cache.saved_details(&entry.url);
        let fresh_details = match fetch_details(kind, &entry.url) {
            Ok(d) => d,
            Err(_) => continue,
        };
        if fresh_details.single {
            // Eine bekannte Serie wird durch eine einzelne kaputte Seite nicht
            // zu einem Film.
            if saved_details.as_ref().is_some_and(|d| !d.single) {
                continue;
            }
            cache.put_details(&entry.url, fresh_details);
            store.remove(profile, &entry.url);
            continue;
        }
        let seasons: Vec<crate::core::models::Season> = fresh_details
            .seasons
            .iter()
            .filter(|s| s.number.is_some())
            .cloned()
            .collect();
        if seasons.is_empty() {
            continue;
        }
        if let Some(saved) = &saved_details {
            let fresh_urls: HashSet<&str> = seasons.iter().map(|s| s.url.as_str()).collect();
            let missing_season = saved
                .seasons
                .iter()
                .filter(|s| s.number.is_some())
                .any(|s| !fresh_urls.contains(s.url.as_str()));
            if missing_season {
                continue;
            }
        }

        let Some(saved_details) = saved_details else {
            // Erster Blick auf diesen Titel: nur die Listen als Basis speichern.
            for season in &seasons {
                if let Ok(episodes) = fetch_episodes(kind, &season.url) {
                    if !episodes.is_empty() {
                        cache.put_episodes(&season.url, episodes);
                    }
                }
            }
            cache.put_details(&entry.url, fresh_details);
            continue;
        };

        // Erst alle Staffeln lesen; wenn eine fehlt oder eine bekannte Staffel
        // plötzlich leer ist, bleibt der Cache unverändert.
        let mut fetched: Vec<(crate::core::models::Season, Vec<Episode>)> = Vec::new();
        let mut complete = true;
        for season in &seasons {
            match fetch_episodes(kind, &season.url) {
                Ok(episodes) => {
                    if episodes.is_empty() && cache.saved_episodes(&season.url).is_some() {
                        complete = false;
                        break;
                    }
                    fetched.push((season.clone(), episodes));
                }
                Err(_) => {
                    complete = false;
                    break;
                }
            }
        }
        if !complete {
            continue;
        }

        let known_seasons: HashSet<String> =
            saved_details.seasons.iter().map(|s| s.url.clone()).collect();
        let mut new_count = 0i32;
        let mut new_season_no: Option<i32> = None;
        for (season, episodes) in &fetched {
            let saved = cache.saved_episodes(&season.url);
            let new_episodes = added(
                saved.as_deref(),
                episodes,
                !known_seasons.contains(&season.url),
            );
            if !new_episodes.is_empty() {
                new_count += new_episodes.len() as i32;
                let number = season_of(&new_episodes, season.number.map(|n| n as i32));
                if let Some(number) = number {
                    if new_season_no.map_or(true, |cur| number > cur) {
                        new_season_no = Some(number);
                    }
                }
            }
        }
        // Den Cache erst ändern, wenn jede Staffel gelesen werden konnte. Bei
        // einem Netzfehler sieht die nächste Prüfung dieselben Listen wieder.
        for (season, episodes) in fetched {
            if !episodes.is_empty() {
                cache.put_episodes(&season.url, episodes);
            }
        }
        cache.put_details(&entry.url, fresh_details);
        if new_count > 0 {
            store.add(profile, &entry.url, new_count, new_season_no);
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{Season, SourceId};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    fn episode(n: i32, season: i32) -> Episode {
        Episode {
            title: format!("Folge {n}"),
            url: format!("s{season}ep{n}"),
            number: n,
            season,
            is_movie: false,
        }
    }

    fn season(n: u32) -> Season {
        Season {
            label: format!("Staffel {n}"),
            url: format!("https://example.test/s{n}"),
            number: Some(n),
        }
    }

    fn details(seasons: Vec<Season>, single: bool) -> Details {
        Details {
            title: "Titel".into(),
            url: "https://example.test/title".into(),
            source: SourceId::SERIENSTREAM,
            kind: Kind::SERIES,
            poster: None,
            backdrop: None,
            description: None,
            year: None,
            genres: vec![],
            rating: None,
            extra: None,
            seasons,
            single,
        }
    }

    fn watch(kind: Kind, url: &str) -> WatchEntry {
        WatchEntry {
            url: url.into(),
            title: "Titel".into(),
            poster: None,
            source: if kind == Kind::MOVIE { "FILMO" } else { "SERIENSTREAM" }.into(),
            kind: match kind {
                Kind::MOVIE => "MOVIE",
                Kind::SERIES => "SERIES",
                Kind::ANIME => "ANIME",
            }
            .into(),
            added_at: 100,
        }
    }

    #[test]
    fn first_sight_counts_nothing_until_the_season_is_new() {
        let fresh = vec![episode(1, 1), episode(2, 1)];
        assert!(added(None, &fresh, false).is_empty());
        assert_eq!(added(None, &fresh, true), fresh);
    }

    #[test]
    fn added_returns_only_unknown_episodes() {
        let saved = vec![episode(1, 1), episode(2, 1)];
        let fresh = vec![episode(1, 1), episode(2, 1), episode(3, 1), episode(3, 1)];
        assert_eq!(added(Some(&saved), &fresh, false), vec![episode(3, 1)]);
        assert!(added(Some(&saved), &saved, false).is_empty());
    }

    #[test]
    fn season_of_uses_the_highest_episode_season() {
        assert_eq!(season_of(&[episode(1, 3), episode(2, 2)], Some(1)), Some(3));
        assert_eq!(season_of(&[Episode { title: "x".into(), url: "x".into(), number: 1, season: 0, is_movie: false }], Some(2)), Some(2));
        assert_eq!(season_of(&[Episode { title: "x".into(), url: "x".into(), number: 1, season: 0, is_movie: false }], None), None);
    }

    #[test]
    fn label_shows_count_and_season() {
        assert_eq!(label(1, None), "1 neue Folge");
        assert_eq!(label(2, Some(0)), "2 neue Folgen");
        assert_eq!(label(1, Some(3)), "1 neue Folge (Staffel 3)");
        assert_eq!(label(12, Some(4)), "12 neue Folgen (Staffel 4)");
    }

    #[test]
    fn interval_stays_between_one_and_forty_eight_hours() {
        assert_eq!(CheckInterval::clamp(0), 1);
        assert_eq!(CheckInterval::clamp(-5), 1);
        assert_eq!(CheckInterval::clamp(99), 48);
        assert_eq!(CheckInterval::clamp(12), 12);
        assert_eq!(CheckInterval::interval_ms(12), 12 * CheckInterval::HOUR_MS);
    }

    #[test]
    fn check_is_due_after_the_interval() {
        let now = 10 * CheckInterval::HOUR_MS;
        assert!(CheckInterval::is_due(None, now, 12));
        assert!(!CheckInterval::is_due(Some(now - 11 * CheckInterval::HOUR_MS), now, 12));
        assert!(CheckInterval::is_due(Some(now - 12 * CheckInterval::HOUR_MS), now, 12));
        assert!(!CheckInterval::is_due(Some(now - 12 * CheckInterval::HOUR_MS), now, 48));
    }

    #[test]
    fn check_mode_parses() {
        assert_eq!(CheckMode::parse(None), CheckMode::Background);
        assert_eq!(CheckMode::parse(Some("BACKGROUND")), CheckMode::Background);
        assert_eq!(CheckMode::parse(Some("FOREGROUND")), CheckMode::Foreground);
        assert_eq!(CheckMode::parse(Some("OFF")), CheckMode::Off);
        assert_eq!(CheckMode::parse(Some("kaputt")), CheckMode::Background);
        assert_eq!(CheckMode::Background.label(), "An");
        assert_eq!(CheckMode::Foreground.label(), "Nur im Vordergrund");
        assert_eq!(CheckMode::Off.label(), "Aus");
    }

    struct StoreHarness {
        file: Arc<Mutex<Option<String>>>,
        clock: Arc<Mutex<i64>>,
    }

    impl StoreHarness {
        fn new() -> Self {
            StoreHarness {
                file: Arc::new(Mutex::new(None)),
                clock: Arc::new(Mutex::new(1000)),
            }
        }
        fn store(&self) -> NewEpisodesStore {
            let file_r = self.file.clone();
            let file_w = self.file.clone();
            let clock = self.clock.clone();
            NewEpisodesStore::new(
                Box::new(move || file_r.lock().unwrap().clone()),
                Box::new(move |text| {
                    *file_w.lock().unwrap() = Some(text.to_string());
                }),
                Box::new(move || *clock.lock().unwrap()),
            )
        }
    }

    #[test]
    fn store_keeps_unseen_entries_and_adds_new_ones() {
        let h = StoreHarness::new();
        let s = h.store();
        s.add("p", "u", 1, Some(2));
        *h.clock.lock().unwrap() = 2000;
        s.add("p", "u", 2, Some(3));
        let info = s.for_profile("p")["u"].clone();
        assert_eq!(info.count, 3);
        assert_eq!(info.season, Some(3));
        assert_eq!(info.updated_at, 2000);

        let again = h.store();
        assert_eq!(again.for_profile("p")["u"].count, 3);
        again.set_last_check_at("p", 5000);
        assert_eq!(h.store().last_check_at("p"), Some(5000));

        again.prune("p", &["other".to_string()].into_iter().collect());
        assert!(h.store().for_profile("p").is_empty());

        again.add("p", "u", 1, None);
        again.remove("p", "u");
        assert!(h.store().for_profile("p").is_empty());
    }

    struct FakeCheck {
        cache_file: Arc<Mutex<Option<String>>>,
        store_file: Arc<Mutex<Option<String>>>,
        cache: ContentCache,
        store: NewEpisodesStore,
        seasons: Vec<Season>,
        episodes: BTreeMap<String, Vec<Episode>>,
        fail: bool,
        single: bool,
        watchlist: Vec<WatchEntry>,
    }

    impl FakeCheck {
        fn new(watchlist: Vec<WatchEntry>) -> Self {
            let cache_file = Arc::new(Mutex::new(None::<String>));
            let store_file = Arc::new(Mutex::new(None::<String>));
            let cf_r = cache_file.clone();
            let cf_w = cache_file.clone();
            let cache = ContentCache::new(
                Box::new(move || cf_r.lock().unwrap().clone()),
                Box::new(move |text| *cf_w.lock().unwrap() = Some(text.to_string())),
                Box::new(|| 0),
            );
            let sf_r = store_file.clone();
            let sf_w = store_file.clone();
            let store = NewEpisodesStore::new(
                Box::new(move || sf_r.lock().unwrap().clone()),
                Box::new(move |text| *sf_w.lock().unwrap() = Some(text.to_string())),
                Box::new(|| 0),
            );
            let mut episodes = BTreeMap::new();
            episodes.insert("https://example.test/s1".to_string(), vec![episode(1, 1), episode(2, 1)]);
            episodes.insert("https://example.test/s2".to_string(), vec![episode(1, 2)]);
            FakeCheck {
                cache_file,
                store_file,
                cache,
                store,
                seasons: vec![season(1), season(2)],
                episodes,
                fail: false,
                single: false,
                watchlist,
            }
        }

        fn check(&self) -> i32 {
            let seasons = self.seasons.clone();
            let single = self.single;
            let fail = self.fail;
            let episodes = self.episodes.clone();
            check(
                "p",
                &self.watchlist,
                &self.cache,
                &self.store,
                &move |_, _| {
                    if fail {
                        Err(crate::core::AppError::msg("Netz weg"))
                    } else {
                        Ok(details(seasons.clone(), single))
                    }
                },
                &move |_, url| {
                    if fail {
                        Err(crate::core::AppError::msg("Netz weg"))
                    } else {
                        Ok(episodes.get(url).cloned().unwrap_or_default())
                    }
                },
            )
        }
    }

    #[test]
    fn first_check_saves_base_and_second_check_finds_new_episodes() {
        let mut fake = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        assert_eq!(fake.check(), 0);
        assert_eq!(fake.check(), 0);
        assert!(fake.store.for_profile("p").is_empty());

        fake.episodes
            .insert("https://example.test/s2".to_string(), vec![episode(1, 2), episode(2, 2)]);
        assert_eq!(fake.check(), 1);
        let info = fake.store.for_profile("p")["https://example.test/title"].clone();
        assert_eq!(info.count, 1);
        assert_eq!(info.season, Some(2));

        assert_eq!(fake.check(), 0);
        assert_eq!(
            fake.store.for_profile("p")["https://example.test/title"].count,
            1
        );

        fake.episodes.insert(
            "https://example.test/s2".to_string(),
            vec![episode(1, 2), episode(2, 2), episode(3, 2), episode(4, 2)],
        );
        assert_eq!(fake.check(), 1);
        assert_eq!(
            fake.store.for_profile("p")["https://example.test/title"].count,
            3
        );
        let _ = (&fake.cache_file, &fake.store_file);
    }

    #[test]
    fn a_whole_new_season_counts_as_new_episodes() {
        let mut fake = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        assert_eq!(fake.check(), 0);
        fake.seasons = vec![season(1), season(2), season(3)];
        fake.episodes
            .insert("https://example.test/s3".to_string(), vec![episode(1, 3), episode(2, 3)]);
        assert_eq!(fake.check(), 1);
        let info = fake.store.for_profile("p")["https://example.test/title"].clone();
        assert_eq!(info.count, 2);
        assert_eq!(info.season, Some(3));
    }

    #[test]
    fn network_error_keeps_the_base_and_the_entries() {
        let mut fake = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        fake.check();
        fake.episodes.insert(
            "https://example.test/s1".to_string(),
            vec![episode(1, 1), episode(2, 1), episode(3, 1)],
        );
        fake.fail = true;
        assert_eq!(fake.check(), 0);
        assert!(fake.store.for_profile("p").is_empty());

        fake.fail = false;
        assert_eq!(fake.check(), 1);
        assert_eq!(
            fake.store.for_profile("p")["https://example.test/title"].count,
            1
        );
    }

    #[test]
    fn empty_episode_list_does_not_poison_the_cache() {
        let mut fake = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        assert_eq!(fake.check(), 0);
        fake.episodes.insert("https://example.test/s1".to_string(), Vec::new());
        assert_eq!(fake.check(), 0);
        assert_eq!(fake.cache.saved_episodes("https://example.test/s1").unwrap().len(), 2);
        fake.episodes.insert(
            "https://example.test/s1".to_string(),
            vec![episode(1, 1), episode(2, 1), episode(3, 1)],
        );
        assert_eq!(fake.check(), 1);
        assert_eq!(
            fake.store.for_profile("p")["https://example.test/title"].count,
            1
        );
    }

    #[test]
    fn missing_season_does_not_poison_the_cache() {
        let mut fake = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        assert_eq!(fake.check(), 0);
        fake.seasons = vec![season(1)];
        assert_eq!(fake.check(), 0);
        fake.seasons = vec![season(1), season(2)];
        fake.episodes.insert(
            "https://example.test/s2".to_string(),
            vec![episode(1, 2), episode(2, 2)],
        );
        assert_eq!(fake.check(), 1);
        assert_eq!(
            fake.store.for_profile("p")["https://example.test/title"].count,
            1
        );
    }

    #[test]
    fn single_glitch_does_not_replace_a_known_series() {
        let mut fake = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        assert_eq!(fake.check(), 0);
        fake.single = true;
        assert_eq!(fake.check(), 0);
        assert!(!fake.cache.saved_details("https://example.test/title").unwrap().single);
        fake.single = false;
        fake.episodes.insert(
            "https://example.test/s1".to_string(),
            vec![episode(1, 1), episode(2, 1), episode(3, 1)],
        );
        assert_eq!(fake.check(), 1);
    }

    #[test]
    fn movies_are_skipped_and_removed_titles_are_pruned() {
        let fake = FakeCheck::new(vec![watch(Kind::MOVIE, "https://example.test/film")]);
        assert_eq!(fake.check(), 0);
        assert!(fake.store.for_profile("p").is_empty());

        let mut with_series = FakeCheck::new(vec![watch(Kind::SERIES, "https://example.test/title")]);
        with_series.check();
        with_series.episodes.insert(
            "https://example.test/s1".to_string(),
            vec![episode(1, 1), episode(2, 1), episode(3, 1)],
        );
        assert_eq!(with_series.check(), 1);
        assert_eq!(with_series.store.for_profile("p").len(), 1);

        let next = check(
            "p",
            &[],
            &with_series.cache,
            &with_series.store,
            &|_, _| Err(crate::core::AppError::msg("nicht nötig")),
            &|_, _| Err(crate::core::AppError::msg("nicht nötig")),
        );
        assert_eq!(next, 0);
        assert!(with_series.store.for_profile("p").is_empty());
    }
}
