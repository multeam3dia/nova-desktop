//! Reine Listen-Helfer für die Bibliothek. Ein Test kann sie ohne Oberfläche prüfen.

use std::collections::{BTreeMap, HashMap};

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::core::models::{Episode, Kind, ProgressEntry, WatchEntry};

/// Eine Schwelle für Speichern und Fortsetzen: 10 Sekunden.
pub const MIN_PROGRESS_MS: i64 = 10_000;

/// Die Startseite zeigt 30 Titel. "Meine Liste" zeigt alle.
pub const HOME_CONTINUE_LIMIT: usize = 30;

/// Folgen je Block in einer langen Staffelliste.
pub const EPISODE_BLOCK_SIZE: usize = 20;

/// Eine Staffel mit mehr Folgen als das wird in Blöcke geteilt.
pub const EPISODE_BLOCK_THRESHOLD: usize = 30;

/// Ein Block einer Folgenliste, `start` inklusive, `end` exklusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeBlock {
    pub start: usize,
    pub end: usize,
    pub label: String,
}

/// Kategorie aus dem gespeicherten Namen. Unbekannt zählt wie im Original als Anime.
pub fn kind_of(name: &str) -> Kind {
    Kind::parse(name)
}

/// Vergleichsschlüssel, der deutsche Umlaute wie ihre Grundbuchstaben behandelt.
fn collate_key(text: &str) -> String {
    text.to_lowercase()
        .replace('ä', "a")
        .replace('ö', "o")
        .replace('ü', "u")
        .replace('ß', "ss")
}

/// Jede angefangene Folge oder jeder Film, neueste zuerst.
pub fn started(progress: &BTreeMap<String, ProgressEntry>) -> Vec<ProgressEntry> {
    let mut list: Vec<ProgressEntry> = progress
        .values()
        .filter(|entry| entry.position_ms >= MIN_PROGRESS_MS && !entry.finished())
        .cloned()
        .collect();
    list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    list
}

/// Die angefangenen Titel für "Weiterschauen". `kind` und `letter` grenzen ein,
/// `by_title` sortiert A–Z, sonst neueste zuerst.
pub fn visible(
    progress: &BTreeMap<String, ProgressEntry>,
    kind: Option<Kind>,
    letter: Option<&str>,
    by_title: bool,
) -> Vec<ProgressEntry> {
    let mut filtered: Vec<ProgressEntry> = started(progress)
        .into_iter()
        .filter(|it| kind.map_or(true, |k| kind_of(&it.kind) == k))
        .filter(|it| letter.map_or(true, |l| letter_of(it.display_title()) == l))
        .collect();
    if by_title {
        filtered.sort_by(|a, b| {
            collate_key(a.display_title())
                .cmp(&collate_key(b.display_title()))
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
    }
    filtered
}

/// Angefangene Titel je Kategorie, für die Kategorie-Chips von "Weiterschauen".
pub fn continue_counts(progress: &BTreeMap<String, ProgressEntry>) -> HashMap<Kind, usize> {
    let mut counts = HashMap::new();
    for entry in started(progress) {
        *counts.entry(kind_of(&entry.kind)).or_insert(0) += 1;
    }
    counts
}

/// Die kurze "Weiterschauen"-Reihe auf der Startseite, neueste zuerst.
pub fn home_row(
    progress: &BTreeMap<String, ProgressEntry>,
    kind: Option<Kind>,
) -> Vec<ProgressEntry> {
    started(progress)
        .into_iter()
        .filter(|it| kind.map_or(true, |k| kind_of(&it.kind) == k))
        .take(HOME_CONTINUE_LIMIT)
        .collect()
}

/// Favoriteneinträge einer Kategorie oder alle, wenn `kind` None ist.
/// `by_title` sortiert A–Z, sonst neueste zuerst.
pub fn watchlist(
    list: &BTreeMap<String, WatchEntry>,
    kind: Option<Kind>,
    by_title: bool,
    letter: Option<&str>,
) -> Vec<WatchEntry> {
    let mut filtered: Vec<WatchEntry> = list
        .values()
        .filter(|it| kind.map_or(true, |k| kind_of(&it.kind) == k))
        .filter(|it| letter.map_or(true, |l| letter_of(&it.title) == l))
        .cloned()
        .collect();
    if by_title {
        filtered.sort_by(|a, b| {
            collate_key(&a.title)
                .cmp(&collate_key(&b.title))
                .then_with(|| b.added_at.cmp(&a.added_at))
        });
    } else {
        filtered.sort_by(|a, b| b.added_at.cmp(&a.added_at));
    }
    filtered
}

/// Favoriteneinträge je Kategorie.
pub fn watch_counts(list: &BTreeMap<String, WatchEntry>) -> HashMap<Kind, usize> {
    let mut counts = HashMap::new();
    for entry in list.values() {
        *counts.entry(kind_of(&entry.kind)).or_insert(0) += 1;
    }
    counts
}

/// Folgen einer Staffel, die nicht fertig sind, in der Reihenfolge der Quelle.
pub fn unwatched(
    episodes: &[Episode],
    progress: &BTreeMap<String, ProgressEntry>,
) -> Vec<Episode> {
    episodes
        .iter()
        .filter(|ep| progress.get(&ep.url).map_or(true, |p| !p.finished()))
        .cloned()
        .collect()
}

/// Wie viele Folgen einer Staffel ganz gesehen sind.
pub fn watched_count(episodes: &[Episode], progress: &BTreeMap<String, ProgressEntry>) -> usize {
    episodes
        .iter()
        .filter(|ep| progress.get(&ep.url).map_or(false, |p| p.finished()))
        .count()
}

/// Die erste Folge einer Staffel, die nicht fertig ist, oder None, wenn alle fertig sind.
pub fn next_unwatched(
    episodes: &[Episode],
    progress: &BTreeMap<String, ProgressEntry>,
) -> Option<Episode> {
    episodes
        .iter()
        .find(|ep| progress.get(&ep.url).map_or(true, |p| !p.finished()))
        .cloned()
}

/// True, wenn jede Folge der Liste markiert oder zu Ende gespielt ist.
pub fn all_watched(episodes: &[Episode], progress: &BTreeMap<String, ProgressEntry>) -> bool {
    !episodes.is_empty()
        && episodes
            .iter()
            .all(|ep| progress.get(&ep.url).map_or(false, |p| p.finished()))
}

/// Blöcke für eine lange Folgenliste, z. B. "1–20", "21–40". Eine kurze Liste bleibt ein Block.
pub fn episode_blocks(episodes: &[Episode]) -> Vec<EpisodeBlock> {
    let len = episodes.len();
    if len == 0 {
        return Vec::new();
    }
    if len <= EPISODE_BLOCK_THRESHOLD {
        return vec![EpisodeBlock {
            start: 0,
            end: len,
            label: block_label(episodes, 0, len),
        }];
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < len {
        let end = (start + EPISODE_BLOCK_SIZE).min(len);
        out.push(EpisodeBlock {
            start,
            end,
            label: block_label(episodes, start, end),
        });
        start += EPISODE_BLOCK_SIZE;
    }
    out
}

fn block_label(episodes: &[Episode], start: usize, end: usize) -> String {
    let first = episodes
        .get(start)
        .map(|e| e.number)
        .filter(|n| *n > 0)
        .unwrap_or((start + 1) as i32);
    let last = episodes
        .get(end.saturating_sub(1))
        .map(|e| e.number)
        .filter(|n| *n > 0)
        .unwrap_or(end as i32);
    if first == last {
        first.to_string()
    } else {
        format!("{first}–{last}")
    }
}

/// Der Block mit dem neuesten Fortschritt, sonst der erste.
pub fn block_index_for(
    episodes: &[Episode],
    progress: &BTreeMap<String, ProgressEntry>,
) -> usize {
    if episodes.is_empty() {
        return 0;
    }
    let mut newest: Option<(usize, i64)> = None;
    for (i, ep) in episodes.iter().enumerate() {
        if let Some(entry) = progress.get(&ep.url) {
            let better = match newest {
                None => true,
                Some((_, at)) => entry.updated_at > at,
            };
            if better {
                newest = Some((i, entry.updated_at));
            }
        }
    }
    match newest {
        Some((index, _)) => index / EPISODE_BLOCK_SIZE,
        None => 0,
    }
}

/// Jede Folge vom Anfang der Liste bis einschließlich `target`.
pub fn episodes_up_to(episodes: &[Episode], target: &Episode) -> Vec<Episode> {
    if let Some(index) = episodes.iter().position(|e| e.url == target.url) {
        return episodes[..=index].to_vec();
    }
    episodes
        .iter()
        .filter(|e| e.number <= target.number)
        .cloned()
        .collect()
}

/// Erster Buchstabe eines Titels für die A–Z-Leiste. "0-9" deckt Ziffern und
/// Symbole ab. Akzente und Umlaute zählen als ihr einfacher Buchstabe, also
/// steht "Über" unter U.
pub fn letter_of(title: &str) -> String {
    let trimmed = title.trim();
    let Some(first) = trimmed.chars().next() else {
        return "0-9".to_string();
    };
    let upper: String = first.to_uppercase().collect();
    let upper_first = upper.chars().next().unwrap_or(first);
    let plain: String = upper_first
        .to_string()
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect();
    match plain.chars().next() {
        Some(c) if c.is_ascii_uppercase() => c.to_string(),
        _ => "0-9".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(key: &str, position: i64, duration: i64, updated_at: i64) -> ProgressEntry {
        ProgressEntry {
            key: key.into(),
            title: key.into(),
            show_title: key.into(),
            url: key.into(),
            source: "ANIWORLD".into(),
            kind: "ANIME".into(),
            poster: None,
            season: 0,
            number: 0,
            position_ms: position,
            duration_ms: duration,
            updated_at,
        }
    }

    fn map(items: Vec<ProgressEntry>) -> BTreeMap<String, ProgressEntry> {
        items.into_iter().map(|e| (e.key.clone(), e)).collect()
    }

    fn watch(url: &str, title: &str, kind: Kind, added_at: i64) -> WatchEntry {
        WatchEntry {
            url: url.into(),
            title: title.into(),
            poster: None,
            source: "FILMO".into(),
            kind: match kind {
                Kind::MOVIE => "MOVIE",
                Kind::SERIES => "SERIES",
                Kind::ANIME => "ANIME",
            }
            .into(),
            added_at,
        }
    }

    fn ep(n: i32) -> Episode {
        Episode {
            title: format!("Folge {n}"),
            url: format!("ep{n}"),
            number: n,
            season: 1,
            is_movie: false,
        }
    }

    #[test]
    fn skips_short_and_finished_entries() {
        let map = map(vec![
            progress("a", 60_000, 1_440_000, 300),
            progress("b", 5_000, 1_440_000, 200),
            progress("c", 1_400_000, 1_440_000, 100),
        ]);
        let keys: Vec<String> = started(&map).into_iter().map(|e| e.key).collect();
        assert_eq!(keys, ["a"]);
    }

    #[test]
    fn progress_threshold_is_ten_seconds() {
        let map = map(vec![
            progress("a", MIN_PROGRESS_MS, 1_440_000, 1),
            progress("b", MIN_PROGRESS_MS - 1, 1_440_000, 2),
        ]);
        assert_eq!(MIN_PROGRESS_MS, 10_000);
        assert_eq!(started(&map)[0].key, "a");
        assert_eq!(started(&map).len(), 1);
    }

    #[test]
    fn newest_comes_first() {
        let map = map(vec![
            progress("old", 60_000, 1_440_000, 100),
            progress("new", 60_000, 1_440_000, 300),
        ]);
        let keys: Vec<String> = started(&map).into_iter().map(|e| e.key).collect();
        assert_eq!(keys, ["new", "old"]);
    }

    #[test]
    fn visible_shows_all_started_entries() {
        let map = map((1..=34)
            .map(|n| progress(&format!("e{n}"), 60_000, 1_440_000, n))
            .collect());
        let all = visible(&map, None, None, false);
        assert_eq!(all.len(), 34);
        assert_eq!(all[0].key, "e34");
        assert!(all.iter().any(|e| e.key == "e4"));
    }

    #[test]
    fn watchlist_sort_by_title_and_date() {
        let map: BTreeMap<String, WatchEntry> = vec![
            watch("1", "Zebra", Kind::MOVIE, 300),
            watch("2", "alpha", Kind::MOVIE, 100),
            watch("3", "Beta", Kind::MOVIE, 200),
            watch("4", "Alphateam", Kind::SERIES, 400),
        ]
        .into_iter()
        .map(|e| (e.url.clone(), e))
        .collect();
        let by_title: Vec<String> = watchlist(&map, Some(Kind::MOVIE), true, None)
            .into_iter()
            .map(|e| e.url)
            .collect();
        assert_eq!(by_title, ["2", "3", "1"]);
        let by_date: Vec<String> = watchlist(&map, Some(Kind::MOVIE), false, None)
            .into_iter()
            .map(|e| e.url)
            .collect();
        assert_eq!(by_date, ["1", "3", "2"]);
    }

    #[test]
    fn watchlist_counts_by_kind() {
        let map: BTreeMap<String, WatchEntry> = vec![
            watch("1", "Zebra", Kind::MOVIE, 100),
            watch("2", "alpha", Kind::MOVIE, 100),
            watch("3", "Beta", Kind::MOVIE, 100),
            watch("4", "Alphateam", Kind::SERIES, 100),
            watch("5", "Über", Kind::ANIME, 100),
        ]
        .into_iter()
        .map(|e| (e.url.clone(), e))
        .collect();
        let counts = watch_counts(&map);
        assert_eq!(counts.get(&Kind::MOVIE), Some(&3));
        assert_eq!(counts.get(&Kind::SERIES), Some(&1));
        assert_eq!(counts.get(&Kind::ANIME), Some(&1));
    }

    #[test]
    fn watchlist_sorts_umlauts_like_german() {
        let map: BTreeMap<String, WatchEntry> = vec![
            watch("z", "Zebra", Kind::MOVIE, 100),
            watch("u", "Über", Kind::MOVIE, 100),
            watch("a", "Ärger", Kind::MOVIE, 100),
            watch("o", "Öl", Kind::MOVIE, 100),
        ]
        .into_iter()
        .map(|e| (e.url.clone(), e))
        .collect();
        let urls: Vec<String> = watchlist(&map, None, true, None)
            .into_iter()
            .map(|e| e.url)
            .collect();
        assert_eq!(urls, ["a", "o", "u", "z"]);
    }

    #[test]
    fn home_row_shows_up_to_thirty() {
        let map = map((1..=35)
            .map(|n| progress(&format!("e{n}"), 60_000, 1_440_000, n))
            .collect());
        let row = home_row(&map, None);
        assert_eq!(HOME_CONTINUE_LIMIT, 30);
        assert_eq!(row.len(), 30);
        assert_eq!(row[0].key, "e35");
        assert!(row.iter().all(|e| e.key != "e1"));
        assert!(home_row(&BTreeMap::new(), None).is_empty());
    }

    #[test]
    fn letter_of_titles() {
        assert_eq!(letter_of("Alpha"), "A");
        assert_eq!(letter_of("Ärger"), "A");
        assert_eq!(letter_of("Über"), "U");
        assert_eq!(letter_of("Öl"), "O");
        assert_eq!(letter_of("  zebra"), "Z");
        assert_eq!(letter_of("3 Body Problem"), "0-9");
        assert_eq!(letter_of(""), "0-9");
    }

    #[test]
    fn watchlist_letter_filter() {
        let map: BTreeMap<String, WatchEntry> = vec![
            watch("a", "Alpha", Kind::MOVIE, 100),
            watch("u", "Über", Kind::MOVIE, 100),
            watch("z", "Zebra", Kind::MOVIE, 100),
            watch("n", "3 Body Problem", Kind::MOVIE, 100),
        ]
        .into_iter()
        .map(|e| (e.url.clone(), e))
        .collect();
        let u = |letter: &str| -> Vec<String> {
            watchlist(&map, None, false, Some(letter))
                .into_iter()
                .map(|e| e.url)
                .collect()
        };
        assert_eq!(u("A"), ["a"]);
        assert_eq!(u("U"), ["u"]);
        assert_eq!(u("0-9"), ["n"]);
        assert!(u("B").is_empty());
    }

    #[test]
    fn continue_filter_sort_and_letters() {
        let entry = |key: &str, kind: Kind, show: &str, updated_at: i64| ProgressEntry {
            key: key.into(),
            title: "Folge 1".into(),
            show_title: show.into(),
            url: key.into(),
            source: "ANIWORLD".into(),
            kind: match kind {
                Kind::MOVIE => "MOVIE",
                Kind::SERIES => "SERIES",
                Kind::ANIME => "ANIME",
            }
            .into(),
            poster: None,
            season: 0,
            number: 0,
            position_ms: 60_000,
            duration_ms: 1_440_000,
            updated_at,
        };
        let map = map(vec![
            entry("m", Kind::MOVIE, "Zebra", 100),
            entry("s", Kind::SERIES, "Alpha", 300),
            entry("a", Kind::ANIME, "Ärger", 200),
        ]);
        let keys = |v: Vec<ProgressEntry>| -> Vec<String> { v.into_iter().map(|e| e.key).collect() };
        assert_eq!(keys(visible(&map, None, None, false)), ["s", "a", "m"]);
        assert_eq!(keys(visible(&map, None, None, true)), ["s", "a", "m"]);
        assert_eq!(keys(visible(&map, Some(Kind::SERIES), None, false)), ["s"]);
        assert_eq!(keys(visible(&map, None, Some("A"), false)), ["s", "a"]);
        let counts = continue_counts(&map);
        assert_eq!(counts.get(&Kind::MOVIE), Some(&1));
        assert_eq!(counts.get(&Kind::SERIES), Some(&1));
        assert_eq!(counts.get(&Kind::ANIME), Some(&1));
    }

    #[test]
    fn watched_episodes_and_next_unwatched() {
        let episodes = vec![ep(1), ep(2), ep(3), ep(4)];
        let map = map(vec![
            progress("ep1", 1_400_000, 1_440_000, 100),
            progress("ep2", 60_000, 1_440_000, 200),
        ]);
        assert_eq!(watched_count(&episodes, &map), 1);
        assert_eq!(next_unwatched(&episodes, &map).unwrap().title, "Folge 2");
        let urls: Vec<String> = unwatched(&episodes, &map).into_iter().map(|e| e.url).collect();
        assert_eq!(urls, ["ep2", "ep3", "ep4"]);
    }

    #[test]
    fn next_unwatched_starts_at_first_episode_and_ends_when_all_are_done() {
        let episodes = vec![ep(1), ep(2)];
        let empty = BTreeMap::new();
        assert_eq!(watched_count(&episodes, &empty), 0);
        assert_eq!(next_unwatched(&episodes, &empty).unwrap().url, "ep1");
        let done = map(vec![
            progress("ep1", 1_400_000, 1_440_000, 100),
            progress("ep2", 1_400_000, 1_440_000, 200),
        ]);
        assert_eq!(watched_count(&episodes, &done), 2);
        assert!(unwatched(&episodes, &done).is_empty());
        assert!(next_unwatched(&episodes, &done).is_none());
        assert!(next_unwatched(&[], &done).is_none());
    }

    #[test]
    fn watchlist_splits_by_category() {
        let map: BTreeMap<String, WatchEntry> = vec![
            watch("m", "m", Kind::MOVIE, 100),
            watch("s", "s", Kind::SERIES, 200),
            watch("a", "a", Kind::ANIME, 300),
        ]
        .into_iter()
        .map(|e| (e.url.clone(), e))
        .collect();
        let u = |kind: Option<Kind>| -> Vec<String> {
            watchlist(&map, kind, false, None).into_iter().map(|e| e.url).collect()
        };
        assert_eq!(u(None), ["a", "s", "m"]);
        assert_eq!(u(Some(Kind::SERIES)), ["s"]);
        assert_eq!(u(Some(Kind::ANIME)), ["a"]);
    }

    #[test]
    fn short_season_stays_one_block() {
        let episodes: Vec<Episode> = (1..=30).map(ep).collect();
        let blocks = episode_blocks(&episodes);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].start, 0);
        assert_eq!(blocks[0].end, 30);
        assert_eq!(blocks[0].label, "1–30");
        assert!(episode_blocks(&[]).is_empty());
    }

    #[test]
    fn long_season_splits_into_blocks_of_twenty() {
        let episodes: Vec<Episode> = (1..=45).map(ep).collect();
        let blocks = episode_blocks(&episodes);
        let labels: Vec<&str> = blocks.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["1–20", "21–40", "41–45"]);
        assert_eq!(blocks[1].start, 20);
        assert_eq!(blocks[1].end, 40);
        assert_eq!(blocks[2].end, 45);
    }

    #[test]
    fn block_with_newest_progress_is_the_default() {
        let episodes: Vec<Episode> = (1..=45).map(ep).collect();
        let mut map = BTreeMap::new();
        map.insert("ep3".to_string(), progress("ep3", 60_000, 1_440_000, 10));
        map.insert("ep25".to_string(), progress("ep25", 60_000, 1_440_000, 50));
        assert_eq!(block_index_for(&episodes, &map), 1);
        assert_eq!(block_index_for(&episodes, &BTreeMap::new()), 0);
        assert_eq!(block_index_for(&[], &map), 0);
    }

    #[test]
    fn episodes_up_to_includes_the_chosen_one() {
        let list = vec![ep(1), ep(2), ep(3), ep(4), ep(5)];
        let up_to: Vec<String> = episodes_up_to(&list, &list[2]).into_iter().map(|e| e.url).collect();
        assert_eq!(up_to, ["ep1", "ep2", "ep3"]);
        let other = Episode {
            title: "Andere".into(),
            url: "other".into(),
            number: 2,
            season: 1,
            is_movie: false,
        };
        let up_to: Vec<String> = episodes_up_to(&list, &other).into_iter().map(|e| e.url).collect();
        assert_eq!(up_to, ["ep1", "ep2"]);
    }

    #[test]
    fn all_watched_needs_at_least_one_episode() {
        let empty = BTreeMap::new();
        assert!(!all_watched(&[], &empty));
        let list = vec![ep(1), ep(2)];
        assert!(!all_watched(&list, &empty));
        let done = map(vec![
            progress("ep1", 1_440_000, 1_440_000, 1),
            progress("ep2", 1_440_000, 1_440_000, 2),
        ]);
        assert!(all_watched(&list, &done));
    }
}
