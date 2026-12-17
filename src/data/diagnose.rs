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
    last_action: Option<String>,
    player_state: Option<String>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            lines: VecDeque::new(),
            crash_file: None,
            last_action: None,
            player_state: None,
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
            let message = panic_message(info);
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unbekannt".to_string());
            let (action, player_state, path) = {
                let guard = match state().lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                (
                    guard.last_action.clone(),
                    guard.player_state.clone(),
                    guard.crash_file.clone(),
                )
            };
            if let Some(path) = path {
                let text = format_crash(
                    &now(),
                    &message,
                    &location,
                    action.as_deref(),
                    player_state.as_deref(),
                );
                let _ = std::fs::write(&path, text);
            }
            previous(info);
        }));
    }
}

fn now() -> String {
    Local::now().format("%d.%m. %H:%M:%S").to_string()
}

/// Die tatsächliche Panik-Meldung, nicht nur Ort und Rahmen.
fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        info.to_string()
    }
}

fn format_crash(
    when: &str,
    message: &str,
    location: &str,
    action: Option<&str>,
    player_state: Option<&str>,
) -> String {
    let action = action.map(scrub).unwrap_or_else(|| "unbekannt".to_string());
    let player_state = player_state
        .map(scrub)
        .unwrap_or_else(|| "unbekannt".to_string());
    format!(
        "{when} Absturz: {}\nOrt: {}\nLetzte Aktion: {action}\nPlayer-Zustand: {player_state}",
        scrub_crash_message(message),
        scrub(location)
    )
}

/// Merkt sich die letzte Bedienaktion für den Absturzbericht.
/// Der Text wird erst beim Schreiben des Berichts bereinigt, damit der
/// Panic-Hook nicht am selben Mutex hängen bleibt.
pub fn set_last_action(action: &str) {
    let mut guard = match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.last_action.as_deref() != Some(action) {
        guard.last_action = Some(action.to_string());
    }
}

/// Merkt sich den aktuellen Player-Zustand für den Absturzbericht.
pub fn set_player_state(player_state: &str) {
    let mut guard = match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.player_state.as_deref() != Some(player_state) {
        guard.player_state = Some(player_state.to_string());
    }
}

#[cfg(test)]
fn crash_context() -> (Option<String>, Option<String>) {
    let guard = match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    (guard.last_action.clone(), guard.player_state.clone())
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
        guard.last_action = None;
        guard.player_state = None;
        if let Some(path) = &guard.crash_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct Scrubs {
    url: Regex,
    www: Regex,
    secret: Regex,
    long_token: Regex,
}

fn scrubs() -> &'static Scrubs {
    static SCRUBS: OnceLock<Scrubs> = OnceLock::new();
    SCRUBS.get_or_init(|| Scrubs {
        url: Regex::new(r"https?://\S+").unwrap(),
        www: Regex::new(r"(?i)\bwww\.\S+").unwrap(),
        secret: Regex::new(
            r"(?i)\b(?:bearer|token|password|passwort|secret|api[_-]?key|code)\s*[=:]?\s*\S+",
        )
        .unwrap(),
        long_token: Regex::new(r"\b[A-Za-z0-9_\-]{24,}\b").unwrap(),
    })
}

fn scrub_with(text: &str, hide_long_tokens: bool) -> String {
    let r = scrubs();
    let mut out = r.url.replace_all(text, "[Link]").to_string();
    out = r.www.replace_all(&out, "[Link]").to_string();
    out = r.secret.replace_all(&out, "[verborgen]").to_string();
    if hide_long_tokens {
        out = r.long_token.replace_all(&out, "[verborgen]").to_string();
    }
    out
}

/// Entfernt Links, übliche geheime Felder und lange token-artige Zeichenketten
/// aus einer Zeile, damit das Protokoll ohne private Daten geteilt werden kann.
pub fn scrub(text: &str) -> String {
    scrub_with(text, true)
}

/// Für die eigentliche Fehlermeldung: Links und Geheimnisse bleiben verborgen,
/// lange Bezeichner aus der Meldung bleiben aber lesbar.
fn scrub_crash_message(text: &str) -> String {
    scrub_with(text, false)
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

    #[test]
    fn crash_text_has_message_location_action_and_player_state() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        clear();
        set_last_action("Mausklick links bei 100,50");
        set_player_state("Status: bereit; Backend: mpv; eingebettet: ja");
        let (action, state) = crash_context();
        let text = format_crash(
            "14.12. 12:00:00",
            "index out of bounds in nova_desktop::ui::player::PlayerState",
            "src/ui/player.rs:123:4",
            action.as_deref(),
            state.as_deref(),
        );
        assert!(text.starts_with("14.12. 12:00:00 Absturz: index out of bounds"));
        assert!(text.contains("nova_desktop::ui::player::PlayerState"));
        assert!(text.contains("Ort: src/ui/player.rs:123:4"));
        assert!(text.contains("Letzte Aktion: Mausklick links bei 100,50"));
        assert!(text.contains("Player-Zustand: Status: bereit; Backend: mpv; eingebettet: ja"));
        clear();
    }

    #[test]
    fn panic_hook_writes_message_action_and_player_state() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        clear();
        let path = std::env::temp_dir().join(format!(
            "nova-crash-test-{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        init_crash_file(path.clone());
        set_last_action("Mausklick links gedrückt");
        set_player_state("Status: bereit; Backend: mpv; eingebettet: ja");
        let result = std::panic::catch_unwind(|| panic!("Testfehler im Player"));
        assert!(result.is_err());
        let text = std::fs::read_to_string(&path).expect("Absturzdatei");
        assert!(text.contains("Absturz: Testfehler im Player"));
        assert!(text.contains("Ort: "));
        assert!(text.contains("Letzte Aktion: Mausklick links gedrückt"));
        assert!(text.contains("Player-Zustand: Status: bereit; Backend: mpv; eingebettet: ja"));
        let _ = std::fs::remove_file(&path);
        clear();
    }

    #[test]
    fn crash_text_scrubs_action_and_marks_missing_parts() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        clear();
        set_last_action("Klick auf https://geheim.example/x");
        let (action, state) = crash_context();
        assert_eq!(action.as_deref(), Some("Klick auf https://geheim.example/x"));
        assert_eq!(state, None);
        let text = format_crash("jetzt", "kaputt", "unbekannt", action.as_deref(), None);
        assert!(text.contains("Letzte Aktion: Klick auf [Link]"));
        assert!(!text.contains("geheim.example"));
        assert!(text.contains("Player-Zustand: unbekannt"));
        clear();
    }
}
