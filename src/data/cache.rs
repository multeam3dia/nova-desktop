//! Hält Titel-Details und Folgenlisten eine Weile, auch über Neustarts hinweg.
//! Der Dateizugriff wird hereingereicht, damit ein Test den Cache ohne Android
//! prüfen kann.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::core::models::{Details, Episode};

/// Details und Folgenlisten ändern sich selten, deshalb reichen sechs Stunden.
pub const TTL_MS: i64 = 6 * 60 * 60 * 1000;
pub const MAX_ENTRIES: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedDetails {
    pub details: Details,
    pub saved_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedEpisodes {
    pub episodes: Vec<Episode>,
    pub saved_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheFile {
    #[serde(default)]
    pub details: BTreeMap<String, CachedDetails>,
    #[serde(default)]
    pub episodes: BTreeMap<String, CachedEpisodes>,
}

type ReadFn = Box<dyn Fn() -> Option<String> + Send + Sync>;
type WriteFn = Box<dyn Fn(&str) + Send + Sync>;
type NowFn = Box<dyn Fn() -> i64 + Send + Sync>;

struct Inner {
    loaded: bool,
    data: CacheFile,
}

pub struct ContentCache {
    read: ReadFn,
    write: WriteFn,
    now: NowFn,
    inner: Mutex<Inner>,
}

impl ContentCache {
    pub fn new(read: ReadFn, write: WriteFn, now: NowFn) -> ContentCache {
        ContentCache {
            read,
            write,
            now,
            inner: Mutex::new(Inner {
                loaded: false,
                data: CacheFile::default(),
            }),
        }
    }

    fn now_ms(&self) -> i64 {
        (self.now)()
    }

    /// Lädt die Datei beim ersten Zugriff. Gibt eine Kopie der Daten zurück.
    fn load(&self) -> CacheFile {
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if !inner.loaded {
            inner.loaded = true;
            inner.data = (self.read)()
                .and_then(|text| serde_json::from_str::<CacheFile>(&text).ok())
                .unwrap_or_default();
        }
        inner.data.clone()
    }

    fn update(&self, f: impl FnOnce(&mut CacheFile)) {
        // Schreiben, solange der Mutex gehalten wird: sonst kann ein zweiter
        // Thread eine ältere Kopie über die neue schreiben.
        let mut inner = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if !inner.loaded {
            inner.loaded = true;
            inner.data = (self.read)()
                .and_then(|text| serde_json::from_str::<CacheFile>(&text).ok())
                .unwrap_or_default();
        }
        f(&mut inner.data);
        if let Ok(text) = serde_json::to_string(&inner.data) {
            (self.write)(&text);
        }
    }

    /// Details aus dem Cache oder None, wenn sie fehlen oder zu alt sind.
    pub fn details(&self, url: &str) -> Option<Details> {
        self.details_max_age(url, TTL_MS)
    }

    pub fn details_max_age(&self, url: &str, max_age_ms: i64) -> Option<Details> {
        let data = self.load();
        let entry = data.details.get(url)?;
        let age = self.now_ms() - entry.saved_at;
        if (0..=max_age_ms).contains(&age) {
            Some(entry.details.clone())
        } else {
            None
        }
    }

    /// Details aus dem Cache, auch wenn sie alt sind. Für Prüfungen auf neue Folgen.
    pub fn saved_details(&self, url: &str) -> Option<Details> {
        self.load().details.get(url).map(|e| e.details.clone())
    }

    pub fn saved_details_at(&self, url: &str) -> Option<i64> {
        self.load().details.get(url).map(|e| e.saved_at)
    }

    /// Folgenliste aus dem Cache oder None, wenn sie fehlt oder zu alt ist.
    pub fn episodes(&self, season_url: &str) -> Option<Vec<Episode>> {
        self.episodes_max_age(season_url, TTL_MS)
    }

    pub fn episodes_max_age(&self, season_url: &str, max_age_ms: i64) -> Option<Vec<Episode>> {
        let data = self.load();
        let entry = data.episodes.get(season_url)?;
        let age = self.now_ms() - entry.saved_at;
        if (0..=max_age_ms).contains(&age) {
            Some(entry.episodes.clone())
        } else {
            None
        }
    }

    /// Folgenliste aus dem Cache, auch wenn sie alt ist.
    pub fn saved_episodes(&self, season_url: &str) -> Option<Vec<Episode>> {
        self.load()
            .episodes
            .get(season_url)
            .map(|e| e.episodes.clone())
    }

    pub fn saved_episodes_at(&self, season_url: &str) -> Option<i64> {
        self.load().episodes.get(season_url).map(|e| e.saved_at)
    }

    pub fn put_details(&self, url: &str, details: Details) {
        let now = self.now_ms();
        self.update(|file| {
            file.details.insert(
                url.to_string(),
                CachedDetails {
                    details,
                    saved_at: now,
                },
            );
            evict_oldest(&mut file.details);
        });
    }

    pub fn put_episodes(&self, season_url: &str, episodes: Vec<Episode>) {
        let now = self.now_ms();
        self.update(|file| {
            file.episodes.insert(
                season_url.to_string(),
                CachedEpisodes {
                    episodes,
                    saved_at: now,
                },
            );
            evict_oldest(&mut file.episodes);
        });
    }

    pub fn clear(&self) {
        self.update(|file| {
            file.details.clear();
            file.episodes.clear();
        });
    }
}

fn evict_oldest<T: HasSavedAt>(map: &mut BTreeMap<String, T>) {
    if map.len() <= MAX_ENTRIES {
        return;
    }
    let mut ages: Vec<(i64, String)> = map
        .iter()
        .map(|(key, value)| (value.saved_at(), key.clone()))
        .collect();
    ages.sort_by_key(|(saved_at, _)| *saved_at);
    let remove = map.len() - MAX_ENTRIES;
    for (_, key) in ages.into_iter().take(remove) {
        map.remove(&key);
    }
}

trait HasSavedAt {
    fn saved_at(&self) -> i64;
}

impl HasSavedAt for CachedDetails {
    fn saved_at(&self) -> i64 {
        self.saved_at
    }
}

impl HasSavedAt for CachedEpisodes {
    fn saved_at(&self) -> i64 {
        self.saved_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{Kind, SourceId};
    use std::sync::{Arc, Mutex as StdMutex};

    struct Harness {
        file: Arc<StdMutex<Option<String>>>,
        clock: Arc<StdMutex<i64>>,
    }

    impl Harness {
        fn new() -> Harness {
            Harness {
                file: Arc::new(StdMutex::new(None)),
                clock: Arc::new(StdMutex::new(1_000_000)),
            }
        }

        fn cache(&self) -> ContentCache {
            let file_r = self.file.clone();
            let file_w = self.file.clone();
            let clock = self.clock.clone();
            ContentCache::new(
                Box::new(move || file_r.lock().unwrap().clone()),
                Box::new(move |text| {
                    *file_w.lock().unwrap() = Some(text.to_string());
                }),
                Box::new(move || *clock.lock().unwrap()),
            )
        }

        fn advance(&self, ms: i64) {
            *self.clock.lock().unwrap() += ms;
        }
    }

    fn details(title: &str) -> Details {
        Details {
            title: title.into(),
            url: "https://example.test/title".into(),
            source: SourceId::ANIWORLD,
            kind: Kind::ANIME,
            poster: None,
            backdrop: None,
            description: None,
            year: None,
            genres: vec![],
            rating: None,
            extra: None,
            seasons: vec![],
            single: false,
        }
    }

    fn episode(n: i32) -> Episode {
        Episode {
            title: format!("Folge {n}"),
            url: format!("ep{n}"),
            number: n,
            season: 1,
            is_movie: false,
        }
    }

    #[test]
    fn details_stay_for_six_hours() {
        let h = Harness::new();
        let cache = h.cache();
        cache.put_details("u", details("Titel"));
        assert_eq!(cache.details("u").map(|d| d.title), Some("Titel".into()));
        h.advance(TTL_MS);
        assert!(cache.details("u").is_some());
        h.advance(1);
        assert!(cache.details("u").is_none());
    }

    #[test]
    fn old_details_are_still_there_for_checks() {
        let h = Harness::new();
        let cache = h.cache();
        cache.put_details("u", details("Titel"));
        h.advance(TTL_MS * 10);
        assert!(cache.details("u").is_none());
        assert_eq!(
            cache.saved_details("u").map(|d| d.title),
            Some("Titel".into())
        );
    }

    #[test]
    fn episodes_stay_for_six_hours() {
        let h = Harness::new();
        let cache = h.cache();
        let list = vec![episode(1), episode(2)];
        cache.put_episodes("s1", list.clone());
        assert_eq!(cache.episodes("s1"), Some(list.clone()));
        h.advance(TTL_MS + 1);
        assert!(cache.episodes("s1").is_none());
        assert_eq!(cache.saved_episodes("s1"), Some(list));
    }

    #[test]
    fn new_cache_reads_the_stored_file() {
        let h = Harness::new();
        {
            let first = h.cache();
            first.put_details("u", details("Titel"));
            first.put_episodes("s1", vec![episode(1)]);
        }
        assert!(h.file.lock().unwrap().is_some());
        let again = h.cache();
        assert_eq!(again.details("u").map(|d| d.title), Some("Titel".into()));
        assert_eq!(again.episodes("s1").map(|e| e.len()), Some(1));
    }

    #[test]
    fn broken_file_gives_an_empty_cache() {
        let h = Harness::new();
        *h.file.lock().unwrap() = Some("{ kaputt".into());
        let cache = h.cache();
        assert!(cache.details("u").is_none());
        cache.put_details("u", details("Titel"));
        assert_eq!(cache.details("u").map(|d| d.title), Some("Titel".into()));
    }

    #[test]
    fn clear_removes_all_entries() {
        let h = Harness::new();
        let cache = h.cache();
        cache.put_details("u", details("Titel"));
        cache.put_episodes("s1", vec![episode(1)]);
        cache.clear();
        assert!(cache.details("u").is_none());
        assert!(cache.episodes("s1").is_none());
        assert!(h.cache().saved_details("u").is_none());
    }

    #[test]
    fn cache_drops_the_oldest_entries_above_the_limit() {
        let h = Harness::new();
        let cache = h.cache();
        for i in 0..=MAX_ENTRIES {
            if i > 0 {
                h.advance(1);
            }
            cache.put_details(&format!("u{i}"), details(&format!("T{i}")));
        }
        assert!(cache.saved_details("u0").is_none());
        assert!(cache.saved_details("u1").is_some());
        assert!(cache.saved_details(&format!("u{MAX_ENTRIES}")).is_some());
    }
}
