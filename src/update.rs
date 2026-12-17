//! Update-Prüfung und Selbst-Update: fragt die neueste Version bei GitHub ab,
//! lädt die passende Programmdatei herunter und tauscht die laufende aus.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// Dateiname der fertigen Programmdatei im Release. Muss zum Workflow passen.
pub fn asset_name() -> Option<&'static str> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("nova-windows-x86_64.exe")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("nova-linux-x86_64")
    } else {
        None
    }
}

/// Eine Datei eines Releases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
}

/// Hinweis auf eine neuere Version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Neueste Version ohne führendes `v`, z. B. `0.9.16`.
    pub version: String,
    /// Link zur Release-Seite mit den Dateien.
    pub url: String,
    /// Alle Dateien des Releases.
    pub assets: Vec<UpdateAsset>,
}

impl UpdateInfo {
    /// Die passende Programmdatei für dieses System, falls im Release vorhanden.
    pub fn download_asset(&self) -> Option<&UpdateAsset> {
        let name = asset_name()?;
        self.assets.iter().find(|a| a.name == name)
    }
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
    let assets = value
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_string();
                    let url = item.get("browser_download_url")?.as_str()?.to_string();
                    // Nur Dateien direkt von GitHub laden.
                    if !url.starts_with("https://github.com/") {
                        return None;
                    }
                    Some(UpdateAsset { name, url })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(UpdateInfo {
        version: version.to_string(),
        url,
        assets,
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

/// Lädt eine Datei herunter und legt sie unter `dest` ab.
pub fn download_file(url: &str, dest: &Path) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("nova-desktop/", env!("CARGO_PKG_VERSION")))
        .build();
    let resp = agent
        .get(url)
        .set("Accept", "application/octet-stream")
        .call()
        .map_err(|e| format!("Der Download hat nicht geklappt: {e}"))?;
    let expected = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let mut file = fs::File::create(dest)
        .map_err(|e| format!("Die Datei konnte nicht angelegt werden: {e}"))?;
    let written = std::io::copy(&mut reader, &mut file)
        .map_err(|e| format!("Der Download wurde unterbrochen: {e}"))?;
    if let Some(expected) = expected {
        if written != expected {
            let _ = fs::remove_file(dest);
            return Err("Der Download war unvollständig.".to_string());
        }
    }
    Ok(())
}

/// Prüft, ob die Datei wie ein Programm für dieses System aussieht.
fn looks_like_program(path: &Path) -> bool {
    use std::io::Read;
    let mut file = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut head = [0u8; 4];
    if file.read_exact(&mut head).is_err() {
        return false;
    }
    if cfg!(windows) {
        &head[..2] == b"MZ"
    } else if cfg!(target_os = "linux") {
        head == *b"\x7fELF"
    } else {
        true
    }
}

/// Ersetzt die laufende Programmdatei durch die heruntergeladene Datei.
/// Gibt den Pfad zurück, der danach gestartet werden soll.
pub fn apply_downloaded(downloaded: &Path) -> Result<PathBuf, String> {
    if !looks_like_program(downloaded) {
        let _ = fs::remove_file(downloaded);
        return Err("Die heruntergeladene Datei ist kein gültiges Programm.".to_string());
    }
    let exe = std::env::current_exe()
        .map_err(|e| format!("Der Programmort wurde nicht gefunden: {e}"))?;
    replace_file(&exe, downloaded)?;
    Ok(exe)
}

/// Tauscht `exe` gegen `downloaded` aus. Die alte Datei bleibt auf Windows
/// als `.old` liegen und wird beim nächsten Start gelöscht.
fn replace_file(exe: &Path, downloaded: &Path) -> Result<(), String> {
    let dir = exe
        .parent()
        .ok_or_else(|| "Der Programmordner wurde nicht gefunden.".to_string())?;
    let name = exe
        .file_name()
        .ok_or_else(|| "Der Programmname wurde nicht gefunden.".to_string())?
        .to_string_lossy()
        .to_string();

    #[cfg(not(windows))]
    {
        // Erst neben die alte Datei kopieren, dann in einem Schritt tauschen.
        let tmp = dir.join(format!(".{name}.new"));
        let _ = fs::remove_file(&tmp);
        fs::copy(downloaded, &tmp)
            .map_err(|e| format!("Die neue Version konnte nicht gespeichert werden: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)) {
                let _ = fs::remove_file(&tmp);
                return Err(format!("Die Rechte konnten nicht gesetzt werden: {e}"));
            }
        }
        if let Err(e) = fs::rename(&tmp, exe) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Die neue Version konnte nicht eingesetzt werden: {e}"));
        }
        Ok(())
    }

    #[cfg(windows)]
    {
        // Die laufende Datei lässt sich umbenennen, aber nicht überschreiben.
        let old = dir.join(format!("{name}.old"));
        let _ = fs::remove_file(&old);
        if let Err(e) = fs::rename(exe, &old) {
            return Err(format!(
                "Die alte Version konnte nicht beiseitegelegt werden: {e}"
            ));
        }
        if let Err(e) = fs::copy(downloaded, exe) {
            let _ = fs::rename(&old, exe);
            return Err(format!("Die neue Version konnte nicht eingesetzt werden: {e}"));
        }
        Ok(())
    }
}

/// Startet die neue Programmdatei.
pub fn launch(exe: &Path) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Die neue Version konnte nicht gestartet werden: {e}"))
}

/// Entfernt die alte Programmdatei nach einem Update. Auf Windows ist sie
/// noch gesperrt, solange der alte Prozess läuft; deshalb ein paar Versuche.
pub fn cleanup_old() {
    #[cfg(windows)]
    {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(name) = exe.file_name().map(|n| n.to_string_lossy().to_string()) else {
            return;
        };
        let old = exe.with_file_name(format!("{name}.old"));
        if !old.exists() {
            return;
        }
        std::thread::spawn(move || {
            for _ in 0..30 {
                if fs::remove_file(&old).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "tag_name": "v0.10.0",
        "html_url": "https://github.com/multeam3dia/nova-desktop/releases/tag/v0.10.0",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "nova-windows-x86_64.zip",
                "browser_download_url": "https://github.com/multeam3dia/nova-desktop/releases/download/v0.10.0/nova-windows-x86_64.zip"
            },
            {
                "name": "nova-windows-x86_64.exe",
                "browser_download_url": "https://github.com/multeam3dia/nova-desktop/releases/download/v0.10.0/nova-windows-x86_64.exe"
            },
            {
                "name": "nova-linux-x86_64",
                "browser_download_url": "https://github.com/multeam3dia/nova-desktop/releases/download/v0.10.0/nova-linux-x86_64"
            },
            {
                "name": "boese-datei",
                "browser_download_url": "http://example.test/boese"
            }
        ]
    }"#;

    #[test]
    fn parses_tag_and_link() {
        let info = parse_latest(SAMPLE).expect("Release erkannt");
        assert_eq!(info.version, "0.10.0");
        assert_eq!(
            info.url,
            "https://github.com/multeam3dia/nova-desktop/releases/tag/v0.10.0"
        );
        assert_eq!(info.assets.len(), 3);
        assert!(info.assets.iter().all(|a| a.url.starts_with("https://github.com/")));
    }

    #[test]
    fn uses_fallback_link_and_rejects_garbage() {
        let info = parse_latest(r#"{"tag_name":"0.9.16"}"#).expect("Release erkannt");
        assert_eq!(info.version, "0.9.16");
        assert_eq!(info.url, DOWNLOAD_URL);
        assert!(info.assets.is_empty());
        assert!(parse_latest("kein json").is_none());
        assert!(parse_latest(r#"{"tag_name":"v"}"#).is_none());
        assert!(parse_latest(r#"{"tag_name":"nightly"}"#).is_none());
    }

    #[test]
    fn selects_program_for_this_system() {
        let info = parse_latest(SAMPLE).expect("Release erkannt");
        if let Some(name) = asset_name() {
            let asset = info.download_asset().expect("Programm gefunden");
            assert_eq!(asset.name, name);
        }
        let mut empty = info.clone();
        empty.assets.retain(|a| Some(a.name.as_str()) != asset_name());
        assert!(empty.download_asset().is_none());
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

    #[test]
    fn replaces_old_file_and_keeps_permissions() {
        let dir = std::env::temp_dir().join(format!("nova-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("Tempordner");
        let exe = dir.join("nova");
        let new = dir.join("download.bin");
        fs::write(&exe, b"alt").expect("alte Datei");
        fs::write(&new, b"neu").expect("neue Datei");

        replace_file(&exe, &new).expect("Austausch");
        assert_eq!(fs::read(&exe).expect("lesen"), b"neu");
        assert!(!dir.join(".nova.new").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&exe).expect("Rechte").permissions().mode();
            assert!(mode & 0o111 != 0, "muss ausführbar sein");
        }

        // Fehlt die neue Datei, bleibt die alte unverändert.
        assert!(replace_file(&exe, &dir.join("fehlt")).is_err());
        assert_eq!(fs::read(&exe).expect("lesen"), b"neu");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_files_without_program_header() {
        let dir = std::env::temp_dir().join(format!("nova-update-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("Tempordner");
        let fake = dir.join("fake.bin");
        fs::write(&fake, b"<html>kein Programm</html>").expect("Datei");
        assert!(!looks_like_program(&fake));
        let err = apply_downloaded(&fake).expect_err("muss abgelehnt werden");
        assert!(err.contains("kein gültiges Programm"));
        assert!(!fake.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
