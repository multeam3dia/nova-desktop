//! Update-Prüfung: fragt die neueste Version bei GitHub ab und meldet,
//! wenn sie neuer als die laufende ist.

use std::time::Duration;

/// GitHub-Repository, aus dem die Releases kommen.
pub const REPO: &str = "multeam3dia/nova-desktop";
/// Neustes Release als JSON.
pub const LATEST_API: &str =
    "https://api.github.com/repos/multeam3dia/nova-desktop/releases/latest";
/// Download-Seite, falls die Antwort keine eigene Adresse enthält.
pub const DOWNLOAD_URL: &str =
    "https://github.com/multeam3dia/nova-desktop/releases/latest";
/// Laufende Version der App.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Hinweis auf eine neuere Version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Neueste Version ohne führendes `v`, z. B. `0.9.16`.
    pub version: String,
    /// Link zur Release-Seite mit den Dateien.
    pub url: String,
}

/// Liest die neueste Version aus der JSON-Antwort von GitHub.
pub fn parse_latest(json: &str) -> Option<UpdateInfo> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = value.get("tag_name")?.as_str()?.trim();
    let version = tag.trim_start_matches(['v', 'V']).trim();
    if !version.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("https://"))
        .unwrap_or(DOWNLOAD_URL)
        .to_string();
    Some(UpdateInfo {
        version: version.to_string(),
        url,
    })
}

/// Zerlegt eine Version in Zahlen (`0.9.16` → `[0, 9, 16]`). Ein Anhang wie
/// `-beta` fällt weg.
fn parts(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| {
            let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse().unwrap_or(0)
        })
        .collect()
}

/// True, wenn `latest` neuer als `current` ist. Vergleicht Zahl für Zahl.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let a = parts(latest);
    let b = parts(current);
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// Prüft die Antwort gegen die laufende Version. `fetch` liefert den JSON-Text
/// oder `None` bei einem Fehler.
pub fn check_with(fetch: &dyn Fn() -> Option<String>, current: &str) -> Option<UpdateInfo> {
    let info = parse_latest(&fetch()?)?;
    if is_newer(&info.version, current) {
        Some(info)
    } else {
        None
    }
}

/// Fragt die neueste Version bei GitHub ab. Fehler und Timeouts werden
/// verschwiegen: Die Prüfung soll die App nie stören.
pub fn check_latest() -> Option<UpdateInfo> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent(concat!("nova-desktop/", env!("CARGO_PKG_VERSION")))
        .build();
    let fetch = || -> Option<String> {
        let resp = agent
            .get(LATEST_API)
            .set("Accept", "application/vnd.github+json")
            .call()
            .ok()?;
        resp.into_string().ok()
    };
    check_with(&fetch, CURRENT_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "tag_name": "v0.10.0",
        "html_url": "https://github.com/multeam3dia/nova-desktop/releases/tag/v0.10.0",
        "draft": false,
        "prerelease": false
    }"#;

    #[test]
    fn parses_tag_and_link() {
        let info = parse_latest(SAMPLE).expect("Release erkannt");
        assert_eq!(info.version, "0.10.0");
        assert_eq!(
            info.url,
            "https://github.com/multeam3dia/nova-desktop/releases/tag/v0.10.0"
        );
    }

    #[test]
    fn uses_fallback_link_and_rejects_garbage() {
        let info = parse_latest(r#"{"tag_name":"0.9.16"}"#).expect("Release erkannt");
        assert_eq!(info.version, "0.9.16");
        assert_eq!(info.url, DOWNLOAD_URL);
        assert!(parse_latest("kein json").is_none());
        assert!(parse_latest(r#"{"tag_name":"v"}"#).is_none());
        assert!(parse_latest(r#"{"tag_name":"nightly"}"#).is_none());
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.10.0", "0.9.15"));
        assert!(is_newer("0.9.16", "0.9.15"));
        assert!(is_newer("v1.0", "0.9.15"));
        assert!(is_newer("0.9.15.1", "0.9.15"));
        assert!(!is_newer("0.9.15", "0.9.15"));
        assert!(!is_newer("0.9.14", "0.9.15"));
        assert!(!is_newer("0.9.15-beta", "0.9.15"));
        assert!(!is_newer("", "0.9.15"));
    }

    #[test]
    fn reports_only_newer_releases() {
        let fetch = || Some(SAMPLE.to_string());
        let info = check_with(&fetch, "0.9.15").expect("Update gemeldet");
        assert_eq!(info.version, "0.10.0");
        assert!(check_with(&fetch, "0.10.0").is_none());
        assert!(check_with(&fetch, "1.0.0").is_none());
        let offline = || None;
        assert!(check_with(&offline, "0.9.15").is_none());
    }
}
