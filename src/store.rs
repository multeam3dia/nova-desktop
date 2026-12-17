//! Dateien im Benutzerordner: Einstellungen, Bibliothek, Cache und neue Folgen.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::core::models::{LibrarySnapshot, Settings};
use crate::data::cache::ContentCache;
use crate::data::new_episodes::NewEpisodesStore;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
}

impl Paths {
    pub fn new() -> Paths {
        let dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Nova");
        let _ = fs::create_dir_all(&dir);
        Paths { dir }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn backups_dir(&self) -> PathBuf {
        let dir = self.dir.join("backups");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(name)).ok()
    }

    pub fn write(&self, name: &str, text: &str) {
        let _ = fs::create_dir_all(&self.dir);
        let target = self.dir.join(name);
        let tmp = self.dir.join(format!(".{name}.tmp"));
        if fs::write(&tmp, text).is_ok() {
            if fs::rename(&tmp, &target).is_ok() {
                return;
            }
            let _ = fs::remove_file(&tmp);
        }
        let _ = fs::write(&target, text);
    }
}

/// Alle Profile mit Fortschritt und Favoritenliste.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFile {
    #[serde(default)]
    pub profiles: BTreeMap<String, LibrarySnapshot>,
}

impl LibraryFile {
    pub fn ensure_profiles(&mut self, profiles: &[String]) {
        for p in profiles {
            self.profiles.entry(p.clone()).or_default();
        }
    }
}

pub fn load_settings(paths: &Paths) -> Settings {
    paths
        .read("settings.json")
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .map(|s| s.normalized())
        .unwrap_or_default()
}

pub fn save_settings(paths: &Paths, settings: &Settings) {
    if let Ok(text) = serde_json::to_string_pretty(settings) {
        paths.write("settings.json", &text);
    }
}

pub fn load_library(paths: &Paths, profiles: &[String]) -> LibraryFile {
    let mut file: Option<LibraryFile> = paths
        .read("library.json")
        .and_then(|text| serde_json::from_str::<LibraryFile>(&text).ok());
    if file.is_none() {
        // Ganz alte Datei: nur ein Profil "standard" mit zwei Listen.
        let legacy = paths
            .read("library.json")
            .and_then(|text| serde_json::from_str::<LibrarySnapshot>(&text).ok());
        if let Some(snapshot) = legacy {
            let mut map = BTreeMap::new();
            map.insert("standard".to_string(), snapshot);
            file = Some(LibraryFile { profiles: map });
        }
    }
    let mut file = file.unwrap_or_default();
    file.ensure_profiles(profiles);
    file
}

pub fn save_library(paths: &Paths, file: &LibraryFile) {
    if let Ok(text) = serde_json::to_string(file) {
        paths.write("library.json", &text);
    }
}

pub fn make_cache(paths: &Paths) -> Arc<ContentCache> {
    let p_read = paths.clone();
    let p_write = paths.clone();
    Arc::new(ContentCache::new(
        Box::new(move || p_read.read("content_cache.json")),
        Box::new(move |text| p_write.write("content_cache.json", text)),
        Box::new(now_ms),
    ))
}

pub fn make_new_episodes(paths: &Paths) -> Arc<NewEpisodesStore> {
    let p_read = paths.clone();
    let p_write = paths.clone();
    Arc::new(NewEpisodesStore::new(
        Box::new(move || p_read.read("new_episodes.json")),
        Box::new(move |text| p_write.write("new_episodes.json", text)),
        Box::new(now_ms),
    ))
}
