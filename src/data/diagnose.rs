//! Ein kleines Fehlerprotokoll in der App. Es hält die letzten Zeilen im
//! Speicher, speichert einen Absturz in einer Datei und verbirgt Links und
//! Zugangsdaten, bevor es etwas ablegt.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use chrono::Local;
use regex::Regex;

const MAX_LINES: usize = 200;

struct State {
    lines: VecDeque<String>,
    crash_file: Option<PathBuf>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            lines: VecDeque::new(),
            crash_file: None,
        })
    })
}

/// Legt fest, in welcher Datei der letzte Absturz liegt, und richtet den
/// Panic-Hook ein, der sie schreibt.
pub fn init_crash_file(path: PathBuf) {
    if let Ok(mut guard) = state().lock() {
        guard.crash_file = Some(path);
    }
    static HOOK: OnceLock<()> = OnceLock::new();
    if HOOK.set(()).is_ok() {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = format!("{} Absturz: {}", now(), scrub(&info.to_string()));
            let path = state()
                .lock()
                .ok()
                .and_then(|guard| guard.crash_file.clone());
            if let Some(path) = path {
                let _ = std::fs::write(&path, message);
            }
            previous(info);
        }));
    }
}

fn now() -> String {
    Local::now().format("%d.%m. %H:%M:%S").to_string()
}

fn log_raw(line: String) {
    if let Ok(mut guard) = state().lock() {
        guard.lines.push_back(line);
        while guard.lines.len() > MAX_LINES {
            guard.lines.pop_front();
        }
    }
}

fn record_raw(tag: &str, message: &str) {
    log_raw(format!("{} {}: {}", now(), tag, scrub(message)));
}

/// Sperrt im Test die globale Protokollliste, damit parallele Tests die
/// Reihenfolge nicht stören.
#[cfg(test)]
static TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn log(tag: &str, message: &str) {
    #[cfg(test)]
    let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    record_raw(tag, message);
}

pub fn record(tag: &str, message: &str) {
    log(tag, message);
}

/// Alle behaltenen Zeilen, mit dem letzten Absturz oben, wenn es einen gibt.
pub fn dump() -> String {
    let (crash, entries) = {
        let guard = match state().lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let crash = guard
            .crash_file
            .as_ref()
            .filter(|path| path.exists())
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| text.trim().to_string())
            .unwrap_or_default();
        let entries: Vec<String> = guard.lines.iter().cloned().collect();
        (crash, entries)
    };
    let body = entries.join("\n");
    [crash, body]
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn has_crash() -> bool {
    let guard = match state().lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .crash_file
        .as_ref()
        .map(|path| path.exists())
        .unwrap_or(false)
}

pub fn clear() {
    if let Ok(mut guard) = state().lock() {
        guard.lines.clear();
        if let Some(path) = &guard.crash_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Entfernt Links, übliche geheime Felder und lange token-artige Zeichenketten
/// aus einer Zeile, damit das Protokoll ohne private Daten geteilt werden kann.
pub fn scrub(text: &str) -> String {
    let url = Regex::new(r"https?://\S+").unwrap();
    let mut out = url.replace_all(text, "[Link]").to_string();
    let www = Regex::new(r"(?i)\bwww\.\S+").unwrap();
    out = www.replace_all(&out, "[Link]").to_string();
    let secret = Regex::new(
        r"(?i)\b(?:bearer|token|password|passwort|secret|api[_-]?key|code)\s*[=:]?\s*\S+",
    )
    .unwrap();
    out = secret.replace_all(&out, "[verborgen]").to_string();
    let long_token = Regex::new(r"\b[A-Za-z0-9_\-]{24,}\b").unwrap();
    out = long_token.replace_all(&out, "[verborgen]").to_string();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_hides_links_tokens_and_long_secrets() {
        let long = "a".repeat(40);
        let text = format!(
            "Fehler bei https://example.org/path?x=1 und www.seite.de/a token=supergeheim {long}"
        );
        let clean = scrub(&text);
        assert!(!clean.contains("example.org"));
        assert!(!clean.contains("www.seite.de"));
        assert!(!clean.contains("supergeheim"));
        assert!(!clean.contains(&long));
        assert!(clean.contains("[Link]"));
        assert!(clean.contains("[verborgen]"));
    }

    #[test]
    fn scrub_keeps_normal_text() {
        assert_eq!(scrub("Kein Netz"), "Kein Netz");
        assert_eq!(
            scrub("Seite antwortet mit Fehler 503."),
            "Seite antwortet mit Fehler 503."
        );
    }

    // Ein Test für Log, Dump und Clear zusammen, weil das Protokoll global ist
    // und Tests parallel laufen.
    #[test]
    fn log_keeps_only_the_last_lines_and_record_scrubs() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        clear();
        for i in 1..=230 {
            record_raw("Test", &format!("Zeile {i}"));
        }
        let text = dump();
        let kept: Vec<&str> = text.lines().filter(|l| l.contains("Zeile ")).collect();
        assert_eq!(kept.len(), 200);
        assert!(text.contains("Zeile 230"));
        assert!(!text.contains("Zeile 30"));

        clear();
        assert_eq!(dump(), "");

        record_raw("Test", "Abruf https://geheim.example/x fehlgeschlagen");
        let text = dump();
        assert!(text.contains("Test:"));
        assert!(!text.contains("geheim.example"));
        assert!(text.contains("[Link]"));
        clear();
    }
}
