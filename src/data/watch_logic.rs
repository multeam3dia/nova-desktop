//! Reine Helfer zum Markieren von Folgen als gesehen und zum Fortsetzen eines Titels.

use std::collections::BTreeMap;

use crate::core::errors::AppResult;
use crate::core::models::{
    Details, Episode, ProgressEntry, Season, MANUAL_DURATION_MS,
};
use crate::data::cache::ContentCache;
use crate::data::diagnose;
use crate::data::library_logic::MIN_PROGRESS_MS;

fn kind_name(kind: crate::core::models::Kind) -> &'static str {
    match kind {
        crate::core::models::Kind::MOVIE => "MOVIE",
        crate::core::models::Kind::SERIES => "SERIES",
        crate::core::models::Kind::ANIME => "ANIME",
    }
}

/// True, wenn der Eintrag nur als gesehen markiert und nicht gespielt wurde.
pub fn is_manual_watch(entry: &ProgressEntry) -> bool {
    entry.duration_ms == MANUAL_DURATION_MS && entry.position_ms == MANUAL_DURATION_MS
}

/// Ein vollständiger Fortschrittseintrag für eine Folge oder einen Film, den
/// der Nutzer als gesehen markiert hat.
pub fn watched_entry(
    details: &Details,
    episode: &Episode,
    existing: Option<&ProgressEntry>,
    now: i64,
) -> ProgressEntry {
    ProgressEntry {
        key: episode.url.clone(),
        title: episode.title.clone(),
        show_title: details.title.clone(),
        url: episode.url.clone(),
        source: details.source.name().to_string(),
        kind: kind_name(details.kind).to_string(),
        poster: details
            .poster
            .clone()
            .or_else(|| existing.and_then(|e| e.poster.clone())),
        season: episode.season,
        number: episode.number,
        position_ms: MANUAL_DURATION_MS,
        duration_ms: MANUAL_DURATION_MS,
        updated_at: now,
    }
}

/// Die Einträge, die gespeichert werden, wenn `episodes` gesehen werden.
/// Fertige bleiben, wie sie sind.
pub fn watched_entries(
    details: &Details,
    episodes: &[Episode],
    progress: &BTreeMap<String, ProgressEntry>,
    now: i64,
) -> Vec<ProgressEntry> {
    episodes
        .iter()
        .filter_map(|episode| {
            let old = progress.get(&episode.url);
            if old.map_or(false, |o| o.finished()) {
                None
            } else {
                Some(watched_entry(details, episode, old, now))
            }
        })
        .collect()
}

/// Jeder Fortschrittseintrag, der zu diesem Titel gehört.
pub fn entries_for(
    details: &Details,
    progress: &BTreeMap<String, ProgressEntry>,
) -> Vec<ProgressEntry> {
    let prefix = format!("{}/", details.url.trim_end_matches('/'));
    let wanted_kind = kind_name(details.kind);
    progress
        .values()
        .filter(|it| it.kind == wanted_kind)
        .filter(|it| {
            it.show_title == details.title
                || it.url == details.url
                || it.url.starts_with(&prefix)
        })
        .cloned()
        .collect()
}

/// Die Folge zum Weiterschauen: der neueste unfertige Eintrag mit genug
/// Fortschritt. Eine von Hand markierte Folge versteckt kein echtes Weiterspielen.
pub fn resume_entry(
    details: &Details,
    progress: &BTreeMap<String, ProgressEntry>,
) -> Option<ProgressEntry> {
    let mut best: Option<ProgressEntry> = None;
    for entry in entries_for(details, progress) {
        if entry.position_ms < MIN_PROGRESS_MS
            || entry.finished()
            || is_manual_watch(&entry)
        {
            continue;
        }
        let better = match &best {
            None => true,
            Some(prev) => entry.updated_at > prev.updated_at,
        };
        if better {
            best = Some(entry);
        }
    }
    best
}

/// Die Staffel der zuletzt gespielten Folge. Eine von Hand markierte Folge zählt
/// nur, wenn noch nichts gespielt wurde, damit das Markieren einer alten Folge
/// die Detailseite nicht auf diese Staffel zurückzieht.
pub fn last_played_season(
    details: &Details,
    progress: &BTreeMap<String, ProgressEntry>,
) -> Option<i32> {
    let entries = entries_for(details, progress);
    let mut played: Option<&ProgressEntry> = None;
    let mut any: Option<&ProgressEntry> = None;
    for entry in &entries {
        if is_manual_watch(entry) {
            if any.map_or(true, |prev| entry.updated_at > prev.updated_at) {
                any = Some(entry);
            }
        } else if played.map_or(true, |prev| entry.updated_at > prev.updated_at) {
            played = Some(entry);
        } else if any.map_or(true, |prev| entry.updated_at > prev.updated_at) {
            any = Some(entry);
        }
    }
    played.or(any).map(|e| e.season)
}

/// Die Staffel, die beim Öffnen eines Titels gezeigt wird: die Staffel der
/// Folge, die "Weiterspielen" fortsetzt. Ohne Weiterspielen gewinnt die größte
/// Staffel mit einer fertig gesehenen Folge, sonst die zuletzt gespielte
/// Staffel, sonst "Staffel 1". "Filme" und Specials (Nummer 0) gewinnen nie:
/// Der Nutzer wählt sie von Hand. Danach kommt die erste nummerierte Staffel,
/// dann der erste Eintrag.
pub fn start_season_index(
    details: &Details,
    progress: &BTreeMap<String, ProgressEntry>,
) -> usize {
    if details.seasons.is_empty() {
        return 0;
    }
    let entries = entries_for(details, progress);
    let finished: Option<i32> = entries
        .iter()
        .filter(|it| it.finished() && it.season > 0)
        .map(|it| it.season)
        .filter(|season| details.seasons.iter().any(|s| s.number == Some(*season as u32)))
        .max();
    let mut wanted: Vec<i32> = Vec::new();
    if let Some(resume) = resume_entry(details, progress) {
        if resume.season > 0 {
            wanted.push(resume.season);
        }
    }
    if let Some(season) = finished {
        if !wanted.contains(&season) {
            wanted.push(season);
        }
    }
    if let Some(season) = last_played_season(details, progress) {
        if season > 0 && !wanted.contains(&season) {
            wanted.push(season);
        }
    }
    for season in wanted {
        if let Some(index) = details
            .seasons
            .iter()
            .position(|s| s.number == Some(season as u32))
        {
            return index;
        }
    }
    if let Some(first) = details.seasons.iter().position(|s| s.number == Some(1)) {
        return first;
    }
    details
        .seasons
        .iter()
        .position(|s| s.number.is_some())
        .unwrap_or(0)
}

/// Folgen aller Staffeln vor `season_index` für "Bis hierher gesehen".
/// Nutzt zuerst den Cache und lädt eine fehlende Staffel mit `fetch`. Gibt None
/// zurück, wenn eine Staffel nicht gelesen werden kann, damit nichts halb markiert wird.
pub fn earlier_episodes(
    seasons: &[Season],
    season_index: usize,
    cache: &ContentCache,
    fetch: &dyn Fn(&str) -> AppResult<Vec<Episode>>,
) -> Option<Vec<Episode>> {
    let mut out: Vec<Episode> = Vec::new();
    let count = season_index.min(seasons.len());
    for season in &seasons[..count] {
        let episodes = match cache.episodes(&season.url) {
            Some(cached) => cached,
            None => match fetch(&season.url) {
                Ok(fetched) => {
                    cache.put_episodes(&season.url, fetched.clone());
                    fetched
                }
                Err(error) => {
                    diagnose::record("Folgen", &error.user_message());
                    cache.saved_episodes(&season.url)?
                }
            },
        };
        out.extend(episodes);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::errors::AppError;
    use crate::core::models::{Kind, SourceId};
    use std::sync::{Arc, Mutex};

    fn details(title: &str) -> Details {
        Details {
            title: title.into(),
            url: "https://example.test/serie/x".into(),
            source: SourceId::SERIENSTREAM,
            kind: Kind::SERIES,
            poster: Some("https://example.test/p.jpg".into()),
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

    fn with_seasons(seasons: &[(u32, &str)]) -> Details {
        let mut d = details("Titel");
        d.seasons = seasons
            .iter()
            .map(|(n, u)| Season {
                label: format!("Staffel {n}"),
                url: (*u).into(),
                number: if *n == 0 { None } else { Some(*n) },
            })
            .collect();
        d
    }

    fn progress(
        key: &str,
        updated_at: i64,
        season: i32,
        position_ms: i64,
        duration_ms: i64,
    ) -> ProgressEntry {
        ProgressEntry {
            key: key.into(),
            title: key.into(),
            show_title: "Titel".into(),
            url: key.into(),
            source: "SERIENSTREAM".into(),
            kind: "SERIES".into(),
            poster: None,
            season,
            number: 1,
            position_ms,
            duration_ms,
            updated_at,
        }
    }

    fn map(items: Vec<ProgressEntry>) -> BTreeMap<String, ProgressEntry> {
        items.into_iter().map(|e| (e.key.clone(), e)).collect()
    }

    fn ep(url: &str, number: i32, season: i32) -> Episode {
        Episode {
            title: format!("Folge {number}"),
            url: url.into(),
            number,
            season,
            is_movie: false,
        }
    }

    #[test]
    fn watched_entry_marks_episode_as_manual_watch() {
        let entry = watched_entry(
            &details("Titel"),
            &ep("ep3", 3, 1),
            None,
            500,
        );
        assert!(entry.finished());
        assert!(is_manual_watch(&entry));
        assert_eq!(entry.key, "ep3");
        assert_eq!(entry.title, "Folge 3");
        assert_eq!(entry.show_title, "Titel");
        assert_eq!(entry.kind, "SERIES");
        assert_eq!(entry.poster.as_deref(), Some("https://example.test/p.jpg"));
        assert_eq!(entry.number, 3);
        assert_eq!(entry.season, 1);
        assert_eq!(entry.updated_at, 500);
        assert_eq!(entry.duration_ms, 1);
        assert_eq!(entry.position_ms, 1);
    }

    #[test]
    fn watched_entry_replaces_played_progress_with_manual_marker() {
        let old = progress("ep3", 10, 1, 60_000, 1_440_000);
        let entry = watched_entry(&details("Titel"), &ep("ep3", 3, 1), Some(&old), 500);
        assert!(entry.finished());
        assert!(is_manual_watch(&entry));
        assert_eq!(entry.duration_ms, 1);
        assert_eq!(entry.position_ms, 1);
    }

    #[test]
    fn watched_entries_skips_finished_episodes() {
        let d = details("Titel");
        let episodes = vec![ep("ep1", 1, 1), ep("ep2", 2, 1)];
        let map = map(vec![
            progress("ep1", 10, 1, 1_440_000, 1_440_000),
            progress("ep2", 20, 1, 60_000, 1_440_000),
        ]);
        let changes = watched_entries(&d, &episodes, &map, 500);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].key, "ep2");
        assert!(changes[0].finished());
        assert!(is_manual_watch(&changes[0]));
    }

    #[test]
    fn manual_watched_old_episode_does_not_hide_resume() {
        let d = with_seasons(&[(1, "s1"), (2, "s2")]);
        let watching = progress("ep25", 100, 2, 60_000, 1_440_000);
        let manual = watched_entry(&d, &ep("ep1", 1, 1), None, 500);
        let map = map(vec![watching, manual]);
        assert_eq!(resume_entry(&d, &map).unwrap().key, "ep25");
        assert_eq!(last_played_season(&d, &map), Some(2));
    }

    #[test]
    fn resume_picks_newest_unfinished_and_ignores_finished_and_manual() {
        let d = with_seasons(&[(1, "s1")]);
        let map = map(vec![
            progress("ep1", 100, 1, 60_000, 1_440_000),
            progress("ep2", 300, 1, 60_000, 1_440_000),
            progress("ep3", 500, 1, 1_440_000, 1_440_000),
            watched_entry(&d, &ep("ep4", 4, 1), None, 900),
        ]);
        assert_eq!(resume_entry(&d, &map).unwrap().key, "ep2");
        assert_eq!(last_played_season(&d, &map), Some(1));
    }

    #[test]
    fn manual_only_entry_gives_its_season_but_no_resume() {
        let d = with_seasons(&[(1, "s1"), (2, "s2")]);
        let manual = watched_entry(&d, &ep("ep3", 3, 2), None, 500);
        let map = map(vec![manual]);
        assert_eq!(last_played_season(&d, &map), Some(2));
        assert!(resume_entry(&d, &map).is_none());
    }

    #[test]
    fn start_season_uses_last_watched_season() {
        let d = with_seasons(&[(1, "s1"), (2, "s2"), (3, "s3")]);
        let map = map(vec![progress("ep25", 100, 2, 60_000, 1_440_000)]);
        assert_eq!(start_season_index(&d, &map), 1);
    }

    #[test]
    fn start_season_prefers_resume_episode_over_later_finished_episode() {
        let d = with_seasons(&[(1, "s1"), (2, "s2"), (3, "s3")]);
        let map = map(vec![
            progress("ep31", 100, 3, 60_000, 1_440_000),
            progress("ep210", 500, 2, 1_440_000, 1_440_000),
        ]);
        assert_eq!(start_season_index(&d, &map), 2);
    }

    #[test]
    fn start_season_falls_back_to_season_one_without_progress() {
        let mut d = details("Titel");
        d.seasons = vec![
            Season { label: "Filme".into(), url: "f".into(), number: None },
            Season { label: "Staffel 2".into(), url: "s2".into(), number: Some(2) },
            Season { label: "Staffel 1".into(), url: "s1".into(), number: Some(1) },
        ];
        let empty = BTreeMap::new();
        assert_eq!(start_season_index(&d, &empty), 2);
        let no_seasons = details("Titel");
        assert_eq!(start_season_index(&no_seasons, &empty), 0);
    }

    #[test]
    fn start_season_skips_films_when_no_season_one_exists() {
        let mut only_named = details("Titel");
        only_named.seasons = vec![Season { label: "Filme".into(), url: "f".into(), number: None }];
        assert_eq!(start_season_index(&only_named, &BTreeMap::new()), 0);
        let mut numbered = details("Titel");
        numbered.seasons = vec![
            Season { label: "Filme".into(), url: "f".into(), number: None },
            Season { label: "Staffel 5".into(), url: "s5".into(), number: Some(5) },
            Season { label: "Staffel 4".into(), url: "s4".into(), number: Some(4) },
        ];
        assert_eq!(start_season_index(&numbered, &BTreeMap::new()), 1);
    }

    #[test]
    fn start_season_uses_manual_watch_when_nothing_was_played() {
        let d = with_seasons(&[(1, "s1"), (2, "s2")]);
        let manual = watched_entry(&d, &ep("ep3", 3, 2), None, 500);
        let map = map(vec![manual]);
        assert_eq!(start_season_index(&d, &map), 1);
    }

    #[test]
    fn start_season_without_resume_uses_largest_finished_season() {
        let d = with_seasons(&[(1, "s1"), (2, "s2"), (3, "s3")]);
        let map = map(vec![
            progress("ep11", 900, 1, 1_440_000, 1_440_000),
            progress("ep31", 500, 3, 1_440_000, 1_440_000),
        ]);
        assert!(resume_entry(&d, &map).is_none());
        assert_eq!(start_season_index(&d, &map), 2);
    }

    #[test]
    fn start_season_skips_specials_and_unknown_finished_seasons() {
        let mut d = details("Titel");
        d.seasons = vec![
            Season { label: "Specials".into(), url: "s0".into(), number: Some(0) },
            Season { label: "Staffel 1".into(), url: "s1".into(), number: Some(1) },
            Season { label: "Staffel 2".into(), url: "s2".into(), number: Some(2) },
        ];
        let map = map(vec![
            watched_entry(&d, &ep("sp", 1, 0), None, 900),
            progress("ep7", 800, 7, 1_440_000, 1_440_000),
            watched_entry(&d, &ep("ep3", 3, 2), None, 500),
        ]);
        assert_eq!(start_season_index(&d, &map), 2);
    }

    #[test]
    fn start_season_ignores_entries_of_other_titles() {
        let d = with_seasons(&[(1, "s1"), (2, "s2")]);
        let mut other = progress("x", 500, 2, 60_000, 1_440_000);
        other.show_title = "Andere".into();
        other.url = "other".into();
        let map = map(vec![other]);
        assert_eq!(start_season_index(&d, &map), 0);
    }

    fn cache_with_file(file: Arc<Mutex<Option<String>>>) -> ContentCache {
        ContentCache::new(
            Box::new({
                let file = file.clone();
                move || file.lock().unwrap().clone()
            }),
            Box::new(move |text| {
                *file.lock().unwrap() = Some(text.to_string());
            }),
            Box::new(|| 0),
        )
    }

    #[test]
    fn earlier_episodes_uses_cache_and_fetches_missing_season() {
        let file = Arc::new(Mutex::new(None));
        let cache = cache_with_file(file.clone());
        let seasons = vec![
            Season { label: "Staffel 1".into(), url: "https://example.test/s1".into(), number: Some(1) },
            Season { label: "Staffel 2".into(), url: "https://example.test/s2".into(), number: Some(2) },
        ];
        let fetched = Arc::new(Mutex::new(Vec::<String>::new()));
        let fetched_clone = fetched.clone();
        let result = earlier_episodes(&seasons, 1, &cache, &move |url| {
            fetched_clone.lock().unwrap().push(url.to_string());
            Ok(vec![ep("a", 1, 1)])
        });
        assert_eq!(result.unwrap().len(), 1);
        assert_eq!(*fetched.lock().unwrap(), ["https://example.test/s1"]);

        let again = earlier_episodes(&seasons, 1, &cache, &|_| {
            Err(AppError::msg("cache should be used"))
        });
        assert_eq!(again.unwrap()[0].url, "a");

        let none = earlier_episodes(&seasons, 0, &cache, &|_| {
            Err(AppError::msg("no earlier season"))
        });
        assert!(none.unwrap().is_empty());
    }

    #[test]
    fn earlier_episodes_returns_none_when_a_season_fails() {
        let file = Arc::new(Mutex::new(None));
        let cache = cache_with_file(file);
        let seasons = vec![Season {
            label: "Staffel 1".into(),
            url: "https://example.test/s1".into(),
            number: Some(1),
        }];
        let result = earlier_episodes(&seasons, 1, &cache, &|_| Err(AppError::msg("kaputt")));
        assert!(result.is_none());
    }
}
