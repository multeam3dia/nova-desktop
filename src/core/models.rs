//! Datenmodelle. Die JSON-Namen entsprechen den Backup- und Cache-Dateien der
//! Android-App, damit Sicherungen hin und her wandern können.

use serde::{Deserialize, Serialize};

/// Die drei Kataloge der App. Die Seite dahinter bleibt in der Oberfläche unsichtbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Kind {
    #[default]
    MOVIE,
    SERIES,
    ANIME,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::MOVIE, Kind::SERIES, Kind::ANIME];

    pub fn label(self) -> &'static str {
        match self {
            Kind::MOVIE => "Filme",
            Kind::SERIES => "Serien",
            Kind::ANIME => "Anime",
        }
    }

    pub fn single(self) -> &'static str {
        match self {
            Kind::MOVIE => "Film",
            Kind::SERIES => "Serie",
            Kind::ANIME => "Anime",
        }
    }

    pub fn parse(name: &str) -> Kind {
        match name {
            "MOVIE" => Kind::MOVIE,
            "SERIES" => Kind::SERIES,
            "ANIME" => Kind::ANIME,
            _ => Kind::ANIME,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::MOVIE => "MOVIE",
            Kind::SERIES => "SERIES",
            Kind::ANIME => "ANIME",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Kind::MOVIE => 0,
            Kind::SERIES => 1,
            Kind::ANIME => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SourceId {
    #[default]
    ANIWORLD,
    SERIENSTREAM,
    FILMO,
}

impl SourceId {
    pub fn name(self) -> &'static str {
        match self {
            SourceId::ANIWORLD => "ANIWORLD",
            SourceId::SERIENSTREAM => "SERIENSTREAM",
            SourceId::FILMO => "FILMO",
        }
    }

    pub fn parse(name: &str) -> SourceId {
        match name {
            "SERIENSTREAM" => SourceId::SERIENSTREAM,
            "FILMO" => SourceId::FILMO,
            _ => SourceId::ANIWORLD,
        }
    }
}

/// Ein Eintrag einer Listenseite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub poster: Option<String>,
    pub source: SourceId,
    pub kind: Kind,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Genre {
    pub name: String,
    pub slug: String,
}

/// Eine benannte Gruppe der Beliebt-Seite, z. B. "Top Kinofilme".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopularRow {
    pub name: String,
    pub cards: Vec<Card>,
    #[serde(default)]
    pub more_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Season {
    pub label: String,
    pub url: String,
    #[serde(default)]
    pub number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub title: String,
    pub url: String,
    pub source: SourceId,
    pub kind: Kind,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub backdrop: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub rating: Option<String>,
    #[serde(default)]
    pub extra: Option<String>,
    #[serde(default)]
    pub seasons: Vec<Season>,
    #[serde(default)]
    pub single: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub title: String,
    pub url: String,
    pub number: i32,
    #[serde(default)]
    pub season: i32,
    #[serde(default)]
    pub is_movie: bool,
}

/// Eine Tonspur einer Abspiel-Seite, z. B. "Deutsch · Synchron".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub label: String,
    pub id: String,
}

/// Ein Hoster-Link einer Abspiel-Seite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hoster {
    pub name: String,
    pub track_label: String,
    pub url: String,
}

/// Ein aufgelöster, direkt abspielbarer Stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stream {
    pub url: String,
    #[serde(default)]
    pub referer: Option<String>,
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
}

// ---------------------------------------------------------------------------
// Bibliothek, Fortschritt und Sicherungen
// ---------------------------------------------------------------------------

pub const MANUAL_DURATION_MS: i64 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_position_threshold() {
        assert!(is_finished_position(950, 1000));
        assert!(!is_finished_position(940, 1000));
        assert!(!is_finished_position(100, 0));
        assert!(!is_finished_position(0, 1000));
        assert!(!is_finished_position(unfinished_position(950, 1000), 1000));
        assert_eq!(unfinished_position(500, 1000), 500);
        assert_eq!(unfinished_position(950, 0), 950);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEntry {
    pub key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub show_title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub season: i32,
    #[serde(default)]
    pub number: i32,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub updated_at: i64,
}

/// True, wenn die Position weit genug am Ende ist (über 94 %).
pub fn is_finished_position(position_ms: i64, duration_ms: i64) -> bool {
    duration_ms > 0 && (position_ms as f64) > (duration_ms as f64) * 0.94
}

/// Eine Position, die nicht als gesehen zählt: knapp unter der Schwelle.
pub fn unfinished_position(position_ms: i64, duration_ms: i64) -> i64 {
    if is_finished_position(position_ms, duration_ms) {
        (duration_ms as f64 * 0.94).floor() as i64
    } else {
        position_ms
    }
}

impl ProgressEntry {
    pub fn finished(&self) -> bool {
        is_finished_position(self.position_ms, self.duration_ms)
    }

    pub fn percent(&self) -> f32 {
        if self.duration_ms <= 0 {
            0.0
        } else {
            (self.position_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        }
    }

    pub fn display_title(&self) -> &str {
        if self.show_title.trim().is_empty() {
            &self.title
        } else {
            &self.show_title
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchEntry {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub added_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    #[serde(default)]
    pub progress: std::collections::BTreeMap<String, ProgressEntry>,
    #[serde(default)]
    pub watchlist: std::collections::BTreeMap<String, WatchEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    #[serde(default)]
    pub track: Option<String>,
    #[serde(default)]
    pub hoster: Option<String>,
    #[serde(default)]
    pub autoplay_next: Option<bool>,
    #[serde(default)]
    pub autoplay_next_season: Option<bool>,
    #[serde(default)]
    pub hide_watched: Option<bool>,
    #[serde(default)]
    pub subtitle_size: Option<String>,
    #[serde(default)]
    pub subtitle_background: Option<bool>,
    #[serde(default)]
    pub subtitle_outline: Option<bool>,
    #[serde(default)]
    pub subtitle_position: Option<String>,
    #[serde(default)]
    pub night_audio: Option<bool>,
    #[serde(default)]
    pub new_episodes_check: Option<String>,
    #[serde(default)]
    pub new_episodes_hours: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryBackup {
    pub format: i32,
    #[serde(default)]
    pub exported_at: i64,
    #[serde(default)]
    pub progress: Vec<ProgressEntry>,
    #[serde(default)]
    pub watchlist: Vec<WatchEntry>,
    #[serde(default)]
    pub settings: Option<BackupSettings>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NewEpisodeInfo {
    #[serde(default)]
    pub count: i32,
    #[serde(default)]
    pub season: Option<i32>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NewEpisodesFile {
    #[serde(default)]
    pub profiles: std::collections::BTreeMap<String, std::collections::BTreeMap<String, NewEpisodeInfo>>,
    #[serde(default)]
    pub last_check: std::collections::BTreeMap<String, i64>,
}

// ---------------------------------------------------------------------------
// Einstellungen
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "default_track")]
    pub track: String,
    #[serde(default = "default_hoster")]
    pub hoster: String,
    #[serde(default = "default_true")]
    pub autoplay_next: bool,
    #[serde(default = "default_true")]
    pub autoplay_next_season: bool,
    #[serde(default)]
    pub hide_watched: bool,
    #[serde(default = "default_subtitle_size")]
    pub subtitle_size: String,
    #[serde(default = "default_true")]
    pub subtitle_background: bool,
    #[serde(default = "default_true")]
    pub subtitle_outline: bool,
    #[serde(default = "default_subtitle_position")]
    pub subtitle_position: String,
    #[serde(default)]
    pub night_audio: bool,
    /// Eigener Pfad zu mpv (Datei oder Ordner), wenn mpv nicht im PATH liegt.
    #[serde(default)]
    pub mpv_path: String,
    #[serde(default = "default_profile")]
    pub profile: String,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<String>,
    /// Suchverlauf je Bereich: "0" = alle Kategorien, "1".."3" = die Kategorien.
    #[serde(default)]
    pub searches: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default = "default_check_mode")]
    pub new_episodes_check: String,
    #[serde(default = "default_check_hours")]
    pub new_episodes_hours: i32,
}

fn default_track() -> String {
    "Deutsch".into()
}
fn default_hoster() -> String {
    "VOE".into()
}
fn default_true() -> bool {
    true
}
fn default_subtitle_size() -> String {
    "Normal".into()
}
fn default_subtitle_position() -> String {
    "Unten".into()
}
fn default_profile() -> String {
    "standard".into()
}
fn default_profiles() -> Vec<String> {
    vec!["standard".into()]
}
fn default_check_mode() -> String {
    "BACKGROUND".into()
}
fn default_check_hours() -> i32 {
    12
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            track: default_track(),
            hoster: default_hoster(),
            autoplay_next: true,
            autoplay_next_season: true,
            hide_watched: false,
            subtitle_size: default_subtitle_size(),
            subtitle_background: true,
            subtitle_outline: true,
            subtitle_position: default_subtitle_position(),
            night_audio: false,
            mpv_path: String::new(),
            profile: default_profile(),
            profiles: default_profiles(),
            searches: Default::default(),
            new_episodes_check: default_check_mode(),
            new_episodes_hours: default_check_hours(),
        }
    }
}

impl Settings {
    pub const TRACKS: [&'static str; 3] = ["Deutsch", "Untertitel", "Englisch"];
    pub const HOSTERS: [&'static str; 4] = ["VOE", "Filemoon", "Vidmoly", "Doodstream"];

    /// Describes the values that an old or hand-edited file may hold.
    pub fn normalized(mut self) -> Settings {
        self.mpv_path = self.mpv_path.trim().to_string();
        if !Self::TRACKS.contains(&self.track.as_str()) {
            self.track = default_track();
        }
        if !Self::HOSTERS.contains(&self.hoster.as_str()) {
            self.hoster = default_hoster();
        }
        if !SubtitleOptions::SIZES.contains(&self.subtitle_size.as_str()) {
            self.subtitle_size = default_subtitle_size();
        }
        if !SubtitleOptions::POSITIONS.contains(&self.subtitle_position.as_str()) {
            self.subtitle_position = default_subtitle_position();
        }
        self.profiles = crate::data::profiles::decode(Some(self.profiles.as_slice()));
        if !self.profiles.contains(&self.profile) {
            self.profile = crate::data::profiles::DEFAULT.to_string();
        }
        self.new_episodes_check = crate::data::new_episodes::CheckMode::parse(Some(
            &self.new_episodes_check,
        ))
        .name()
        .to_string();
        self.new_episodes_hours =
            crate::data::new_episodes::CheckInterval::clamp(self.new_episodes_hours);
        for list in self.searches.values_mut() {
            *list = crate::data::search_history::decode(list);
        }
        self.searches.retain(|_, list| !list.is_empty());
        self
    }

    pub fn history(&self, scope: i32) -> Vec<String> {
        self.searches
            .get(&scope.to_string())
            .cloned()
            .unwrap_or_default()
    }
}

pub struct SubtitleOptions;

impl SubtitleOptions {
    pub const DEFAULT: &'static str = "Normal";
    pub const DEFAULT_POSITION: &'static str = "Unten";
    pub const SIZES: [&'static str; 5] = ["Sehr klein", "Klein", "Normal", "Groß", "Sehr groß"];
    pub const BACKGROUNDS: [&'static str; 2] = ["An", "Aus"];
    pub const OUTLINES: [&'static str; 2] = ["An", "Aus"];
    pub const POSITIONS: [&'static str; 2] = ["Unten", "Mitte"];

    pub fn size_sp(name: &str) -> f32 {
        match name {
            "Sehr klein" => 14.0,
            "Klein" => 18.0,
            "Normal" => 24.0,
            "Groß" => 30.0,
            "Sehr groß" => 38.0,
            _ => 24.0,
        }
    }

    pub fn bottom_padding(name: &str) -> f32 {
        if name == "Mitte" {
            0.35
        } else {
            0.08
        }
    }
}
