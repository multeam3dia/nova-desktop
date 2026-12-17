//! Fehler und ihre kurzen Texte für die Oberfläche. Der Text nennt nie eine
//! Quelle, einen Hoster oder einen Link.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    Http { code: u16, url: String },
    NoNet,
    Timeout,
    Connect,
    Ssl,
    Other(String),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn msg(text: impl Into<String>) -> AppError {
        AppError::Other(text.into())
    }

    /// Kurzer Text für den Nutzer.
    pub fn user_message(&self) -> String {
        match self {
            AppError::Http { code, .. } => match *code {
                401 | 403 => "Die Seite ist gerade gesperrt.".into(),
                404 => "Die Seite wurde nicht gefunden.".into(),
                408 | 504 => "Die Antwort dauert zu lange.".into(),
                429 => "Zu viele Anfragen. Bitte kurz warten.".into(),
                500..=599 => "Die Seite hat gerade ein Problem.".into(),
                c => format!("Die Seite antwortet mit Fehler {c}."),
            },
            AppError::NoNet => "Kein Netz. Bitte die Verbindung prüfen.".into(),
            AppError::Timeout => "Die Antwort dauert zu lange.".into(),
            AppError::Connect => "Keine Verbindung zur Seite.".into(),
            AppError::Ssl => "Die Verbindung ist nicht sicher.".into(),
            AppError::Other(raw) => {
                let text = raw.trim();
                if !text.is_empty() && safe(text) {
                    text.to_string()
                } else {
                    "Etwas hat nicht geklappt. Bitte nochmal versuchen.".into()
                }
            }
        }
    }
}

/// True, wenn ein Text kurz ist und keinen Link, Pfad oder Quellennamen zeigt.
fn safe(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("http") || lower.contains("www.") || lower.contains("://") {
        return false;
    }
    if lower.contains('/') || lower.contains('\\') {
        return false;
    }
    let hidden = [
        "filmo",
        "aniworld",
        "serienstream",
        "voe",
        "filemoon",
        "vidmoly",
        "doodstream",
        "hoster",
        "anbieter",
        "quelle",
        "url",
    ];
    !hidden.iter().any(|word| lower.contains(word))
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.user_message())
    }
}

impl std::error::Error for AppError {}
