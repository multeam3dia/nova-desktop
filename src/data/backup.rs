//! Liest und schreibt die Sicherungsdatei mit Favoritenliste und Fortschritt.

use std::collections::{BTreeMap, HashMap};

use chrono::{Local, TimeZone};

use crate::core::models::{
    BackupSettings, LibraryBackup, LibrarySnapshot, ProgressEntry, Settings, SubtitleOptions,
    WatchEntry,
};
use crate::data::new_episodes::{CheckInterval, CheckMode};

pub const FORMAT: i32 = 1;
pub const MIME: &str = "application/json";

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// Die Werte der Einstellungen, die eine Sicherung mitführt.
pub fn settings_of(settings: &Settings) -> BackupSettings {
    BackupSettings {
        track: Some(settings.track.clone()),
        hoster: Some(settings.hoster.clone()),
        autoplay_next: Some(settings.autoplay_next),
        autoplay_next_season: Some(settings.autoplay_next_season),
        hide_watched: Some(settings.hide_watched),
        subtitle_size: Some(settings.subtitle_size.clone()),
        subtitle_background: Some(settings.subtitle_background),
        subtitle_outline: Some(settings.subtitle_outline),
        subtitle_position: Some(settings.subtitle_position.clone()),
        night_audio: Some(settings.night_audio),
        new_episodes_check: Some(settings.new_episodes_check.clone()),
        new_episodes_hours: Some(settings.new_episodes_hours),
    }
}

fn encode_backup(backup: &LibraryBackup) -> String {
    serde_json::to_string(backup).unwrap_or_default()
}

pub fn encode(
    progress: &BTreeMap<String, ProgressEntry>,
    watchlist: &BTreeMap<String, WatchEntry>,
    now: i64,
    settings: Option<BackupSettings>,
) -> String {
    let mut progress_list: Vec<ProgressEntry> = progress.values().cloned().collect();
    progress_list.sort_by(|a, b| a.key.cmp(&b.key));
    let mut watch_list: Vec<WatchEntry> = watchlist.values().cloned().collect();
    watch_list.sort_by(|a, b| a.url.cmp(&b.url));
    let backup = LibraryBackup {
        format: FORMAT,
        exported_at: now,
        progress: progress_list,
        watchlist: watch_list,
        settings,
    };
    encode_backup(&backup)
}

/// Fortschrittseinträge aus einer Sicherung, die neu oder neuer als der lokale sind.
pub fn merge_progress(
    local: &BTreeMap<String, ProgressEntry>,
    incoming: &[ProgressEntry],
) -> Vec<ProgressEntry> {
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, ProgressEntry> = HashMap::new();
    for entry in incoming {
        match best.get(&entry.key) {
            Some(prev) if prev.updated_at >= entry.updated_at => {}
            _ => {
                if !best.contains_key(&entry.key) {
                    order.push(entry.key.clone());
                }
                best.insert(entry.key.clone(), entry.clone());
            }
        }
    }
    let mut out = Vec::new();
    for key in order {
        let Some(candidate) = best.get(&key) else {
            continue;
        };
        match local.get(&key) {
            Some(old) if candidate.updated_at <= old.updated_at => {}
            _ => out.push(candidate.clone()),
        }
    }
    out
}

/// Favoriteneinträge aus einer Sicherung, die neu oder neuer als der lokale sind.
pub fn merge_watchlist(
    local: &BTreeMap<String, WatchEntry>,
    incoming: &[WatchEntry],
) -> Vec<WatchEntry> {
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, WatchEntry> = HashMap::new();
    for entry in incoming {
        match best.get(&entry.url) {
            Some(prev) if prev.added_at >= entry.added_at => {}
            _ => {
                if !best.contains_key(&entry.url) {
                    order.push(entry.url.clone());
                }
                best.insert(entry.url.clone(), entry.clone());
            }
        }
    }
    let mut out = Vec::new();
    for url in order {
        let Some(candidate) = best.get(&url) else {
            continue;
        };
        match local.get(&url) {
            Some(old) if candidate.added_at <= old.added_at => {}
            _ => out.push(candidate.clone()),
        }
    }
    out
}

/// Liest eine Sicherungsdatei. Einträge ohne Link oder Titel werden verworfen.
/// Auch das alte library.json-Format wird angenommen.
pub fn parse(text: &str) -> Option<LibraryBackup> {
    if let Ok(backup) = serde_json::from_str::<LibraryBackup>(text) {
        if backup.format != FORMAT {
            return None;
        }
        let LibraryBackup {
            format,
            exported_at,
            progress,
            watchlist,
            settings,
        } = backup;
        let progress = progress
            .into_iter()
            .filter(|e| !is_blank(&e.key) && !is_blank(&e.url))
            .collect();
        let watchlist = watchlist
            .into_iter()
            .filter(|e| !is_blank(&e.url) && !is_blank(&e.title))
            .collect();
        return Some(LibraryBackup {
            format,
            exported_at,
            progress,
            watchlist,
            settings,
        });
    }
    let legacy = serde_json::from_str::<LibrarySnapshot>(text).ok()?;
    let progress: Vec<ProgressEntry> = legacy
        .progress
        .into_values()
        .filter(|e| !is_blank(&e.key) && !is_blank(&e.url))
        .collect();
    let watchlist: Vec<WatchEntry> = legacy
        .watchlist
        .into_values()
        .filter(|e| !is_blank(&e.url) && !is_blank(&e.title))
        .collect();
    // Das alte Format hat kein Versionsfeld. Ein leeres Objekt ist keine Sicherung.
    if progress.is_empty() && watchlist.is_empty() {
        return None;
    }
    Some(LibraryBackup {
        format: FORMAT,
        exported_at: 0,
        progress,
        watchlist,
        settings: None,
    })
}

/// Ein Dateiname, den der Nutzer wiederfindet, z. B. nova-sicherung-2026-12-15.json.
pub fn file_name(now: i64) -> String {
    let day = match Local.timestamp_millis_opt(now).single() {
        Some(dt) => dt.format("%Y-%m-%d").to_string(),
        None => "0000-00-00".to_string(),
    };
    format!("nova-sicherung-{day}.json")
}

/// Übernimmt die Einstellungen einer Sicherung. Nur vorhandene und gültige Werte
/// werden geschrieben. Gibt zurück, wie viele Einstellungen übernommen wurden.
pub fn apply_backup(settings: &mut Settings, backup: &BackupSettings) -> usize {
    let mut applied = 0usize;

    if let Some(track) = backup.track.as_deref().map(str::trim) {
        if Settings::TRACKS.contains(&track) {
            settings.track = track.to_string();
            applied += 1;
        }
    }
    if let Some(hoster) = backup.hoster.as_deref().map(str::trim) {
        if Settings::HOSTERS.contains(&hoster) {
            settings.hoster = hoster.to_string();
            applied += 1;
        }
    }
    if let Some(v) = backup.autoplay_next {
        settings.autoplay_next = v;
        applied += 1;
    }
    if let Some(v) = backup.autoplay_next_season {
        settings.autoplay_next_season = v;
        applied += 1;
    }
    if let Some(v) = backup.hide_watched {
        settings.hide_watched = v;
        applied += 1;
    }
    if let Some(size) = backup.subtitle_size.as_deref() {
        if SubtitleOptions::SIZES.contains(&size) {
            settings.subtitle_size = size.to_string();
            applied += 1;
        }
    }
    if let Some(v) = backup.subtitle_background {
        settings.subtitle_background = v;
        applied += 1;
    }
    if let Some(v) = backup.subtitle_outline {
        settings.subtitle_outline = v;
        applied += 1;
    }
    if let Some(pos) = backup.subtitle_position.as_deref() {
        if SubtitleOptions::POSITIONS.contains(&pos) {
            settings.subtitle_position = pos.to_string();
            applied += 1;
        }
    }
    if let Some(v) = backup.night_audio {
        settings.night_audio = v;
        applied += 1;
    }
    if let Some(raw) = backup.new_episodes_check.as_deref() {
        if CheckMode::ALL.iter().any(|m| m.name() == raw) {
            settings.new_episodes_check = raw.to_string();
            applied += 1;
        }
    }
    if let Some(hours) = backup.new_episodes_hours {
        settings.new_episodes_hours = CheckInterval::clamp(hours);
        applied += 1;
    }
    applied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{Kind, SourceId};

    fn progress(key: &str) -> ProgressEntry {
        ProgressEntry {
            key: key.into(),
            title: "Folge 1".into(),
            show_title: "Serie".into(),
            url: key.into(),
            source: "ANIWORLD".into(),
            kind: "ANIME".into(),
            poster: None,
            season: 1,
            number: 1,
            position_ms: 600_000,
            duration_ms: 1_440_000,
            updated_at: 100,
        }
    }

    fn watch(url: &str) -> WatchEntry {
        WatchEntry {
            url: url.into(),
            title: "Titel".into(),
            poster: None,
            source: "FILMO".into(),
            kind: "MOVIE".into(),
            added_at: 200,
        }
    }

    fn map_progress(entries: &[ProgressEntry]) -> BTreeMap<String, ProgressEntry> {
        entries.iter().map(|e| (e.key.clone(), e.clone())).collect()
    }

    fn map_watch(entries: &[WatchEntry]) -> BTreeMap<String, WatchEntry> {
        entries.iter().map(|e| (e.url.clone(), e.clone())).collect()
    }

    #[test]
    fn round_trip_keeps_progress_and_watchlist() {
        let text = encode(
            &map_progress(&[progress("e1"), progress("e2")]),
            &map_watch(&[watch("m1")]),
            123456,
            None,
        );
        let backup = parse(&text).unwrap();
        assert_eq!(backup.progress.len(), 2);
        assert_eq!(backup.watchlist.len(), 1);
        assert_eq!(backup.exported_at, 123456);
        assert_eq!(backup.progress.first().unwrap().show_title, "Serie");
        assert_eq!(backup.watchlist.first().unwrap().title, "Titel");
    }

    #[test]
    fn empty_backup_is_valid() {
        let text = encode(&BTreeMap::new(), &BTreeMap::new(), 1, None);
        let backup = parse(&text).unwrap();
        assert!(backup.progress.is_empty());
        assert!(backup.watchlist.is_empty());
    }

    #[test]
    fn broken_text_and_unknown_format_give_null() {
        assert!(parse("{ kaputt").is_none());
        assert!(parse("{}").is_none());
        assert!(parse(r#"{"format":99}"#).is_none());
    }

    #[test]
    fn old_library_file_is_accepted() {
        let old = r#"
            {
              "progress": {
                "e1": {
                  "key": "e1", "title": "Folge 1", "showTitle": "Serie", "url": "e1",
                  "source": "ANIWORLD", "kind": "ANIME", "season": 1, "number": 1,
                  "positionMs": 600000, "durationMs": 1440000, "updatedAt": 5
                }
              },
              "watchlist": {
                "m1": {
                  "url": "m1", "title": "Film", "source": "FILMO",
                  "kind": "MOVIE", "addedAt": 6
                }
              }
            }
        "#;
        let backup = parse(old).unwrap();
        assert_eq!(backup.progress.len(), 1);
        assert_eq!(backup.progress[0].key, "e1");
        assert_eq!(backup.watchlist[0].url, "m1");
    }

    #[test]
    fn invalid_entries_are_dropped() {
        let text = r#"
            {
              "format": 1,
              "progress": [
                {"key": "", "title": "x", "showTitle": "x", "url": "u", "source": "ANIWORLD", "kind": "ANIME"},
                {"key": "k", "title": "x", "showTitle": "x", "url": "u", "source": "ANIWORLD", "kind": "ANIME"}
              ],
              "watchlist": [
                {"url": "m1", "title": " ", "source": "FILMO", "kind": "MOVIE"},
                {"url": "m2", "title": "Film", "source": "FILMO", "kind": "MOVIE"}
              ]
            }
        "#;
        let backup = parse(text).unwrap();
        assert_eq!(backup.progress.len(), 1);
        assert_eq!(backup.progress[0].key, "k");
        assert_eq!(backup.watchlist.len(), 1);
        assert_eq!(backup.watchlist[0].url, "m2");
    }

    #[test]
    fn settings_travel_with_the_backup() {
        let settings = BackupSettings {
            track: Some("Englisch".into()),
            subtitle_size: Some("Groß".into()),
            subtitle_outline: Some(false),
            subtitle_position: Some("Mitte".into()),
            night_audio: Some(true),
            new_episodes_hours: Some(6),
            ..Default::default()
        };
        let text = encode(
            &map_progress(&[progress("e1")]),
            &map_watch(&[watch("m1")]),
            1,
            Some(settings.clone()),
        );
        let backup = parse(&text).unwrap();
        assert_eq!(backup.settings, Some(settings));
    }

    #[test]
    fn merge_takes_only_newer_or_new_progress() {
        let mut local = BTreeMap::new();
        let mut a = progress("a");
        a.updated_at = 200;
        let mut b = progress("b");
        b.updated_at = 100;
        let mut d = progress("d");
        d.updated_at = 100;
        local.insert(a.key.clone(), a);
        local.insert(b.key.clone(), b);
        local.insert(d.key.clone(), d);

        let inc = |key: &str, at: i64| {
            let mut e = progress(key);
            e.updated_at = at;
            e
        };
        let incoming = vec![
            inc("a", 150),
            inc("b", 300),
            inc("b", 250),
            inc("c", 50),
            inc("d", 100),
        ];
        let merged = merge_progress(&local, &incoming);
        let keys: std::collections::HashSet<&str> = merged.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["b", "c"].into_iter().collect());
        assert_eq!(merged.iter().find(|e| e.key == "b").unwrap().updated_at, 300);
    }

    #[test]
    fn merge_takes_only_newer_or_new_watchlist_titles() {
        let mut local = BTreeMap::new();
        let mut m1 = watch("m1");
        m1.added_at = 200;
        local.insert(m1.url.clone(), m1);
        let mut old = watch("m1");
        old.added_at = 150;
        let mut m2 = watch("m2");
        m2.added_at = 50;
        let merged = merge_watchlist(&local, &[old, m2]);
        assert_eq!(merged.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(), vec!["m2"]);
    }

    #[test]
    fn file_name_has_the_day() {
        let name = file_name(0);
        assert!(name.starts_with("nova-sicherung-"));
        assert!(name.ends_with(".json"));
        assert!(name.len() > "nova-sicherung-.json".len());
    }

    #[test]
    fn apply_backup_takes_only_valid_values() {
        let mut settings = Settings::default();
        let backup = BackupSettings {
            track: Some("Englisch".into()),
            hoster: Some("Nope".into()),
            subtitle_size: Some("Riesig".into()),
            subtitle_position: Some("Mitte".into()),
            new_episodes_check: Some("OFF".into()),
            new_episodes_hours: Some(99),
            ..Default::default()
        };
        let applied = apply_backup(&mut settings, &backup);
        assert_eq!(applied, 4);
        assert_eq!(settings.track, "Englisch");
        assert_eq!(settings.hoster, "VOE");
        assert_eq!(settings.subtitle_size, "Normal");
        assert_eq!(settings.subtitle_position, "Mitte");
        assert_eq!(settings.new_episodes_check, "OFF");
        assert_eq!(settings.new_episodes_hours, 48);
        let _ = (Kind::MOVIE, SourceId::FILMO);
    }
}
