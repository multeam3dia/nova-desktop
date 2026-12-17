//! Wiedergabe über einen schlanken externen Player.
//!
//! Bevorzugt wird mpv, dann VLC, sonst das Standard-Programm des Systems.
//! Bei mpv schreibt ein kleines Lua-Skript den Fortschritt in eine temporäre
//! Datei. So erkennt die App Position und Ende, ohne IPC und ohne dass ein
//! schwerer Player eingebettet werden muss.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::core::models::{Stream, SubtitleOptions};
use crate::core::net::UA;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Mpv,
    Vlc,
    System,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Backend::Mpv => "mpv",
            Backend::Vlc => "VLC",
            Backend::System => "System",
        }
    }
}

fn env_override() -> Option<Backend> {
    let raw = std::env::var("NOVA_PLAYER").ok()?;
    match raw.trim().to_lowercase().as_str() {
        "mpv" => Some(Backend::Mpv),
        "vlc" => Some(Backend::Vlc),
        "system" => Some(Backend::System),
        _ => None,
    }
}

#[cfg(windows)]
fn path_candidates(name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            out.push(dir.join(format!("{name}.exe")));
            out.push(dir.join(format!("{name}.com")));
        }
    }
    out
}

#[cfg(not(windows))]
fn path_candidates(name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            out.push(dir.join(name));
        }
    }
    out
}

#[cfg(windows)]
fn windows_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    {
        for var in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
        ] {
            if let Some(v) = std::env::var_os(var) {
                roots.push(PathBuf::from(v));
            }
        }
    }
    roots
}

fn find_mpv() -> Option<PathBuf> {
    let mut candidates = path_candidates("mpv");
    #[cfg(windows)]
    {
        for root in windows_roots() {
            candidates.push(root.join("mpv").join("mpv.exe"));
            candidates.push(root.join("Programs").join("mpv").join("mpv.exe"));
            candidates.push(root.join("scoop").join("shims").join("mpv.exe"));
            candidates.push(root.join("Microsoft").join("WinGet").join("Links").join("mpv.exe"));
        }
        candidates.push(PathBuf::from(r"C:\mpv\mpv.exe"));
        candidates.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin\mpv.exe"));
    }
    #[cfg(not(windows))]
    {
        for p in [
            "/usr/bin/mpv",
            "/usr/local/bin/mpv",
            "/opt/homebrew/bin/mpv",
            "/snap/bin/mpv",
        ] {
            candidates.push(PathBuf::from(p));
        }
        candidates.push(PathBuf::from("/Applications/mpv.app/Contents/MacOS/mpv"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn find_vlc() -> Option<PathBuf> {
    let mut candidates = path_candidates("vlc");
    #[cfg(windows)]
    {
        for root in windows_roots() {
            candidates.push(
                root.join("VideoLAN")
                    .join("VLC")
                    .join("vlc.exe"),
            );
        }
        candidates.push(PathBuf::from(r"C:\Program Files\VideoLAN\VLC\vlc.exe"));
        candidates.push(PathBuf::from(r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe"));
    }
    #[cfg(not(windows))]
    {
        for p in [
            "/usr/bin/vlc",
            "/usr/local/bin/vlc",
            "/opt/homebrew/bin/vlc",
            "/snap/bin/vlc",
            "/Applications/VLC.app/Contents/MacOS/VLC",
        ] {
            candidates.push(PathBuf::from(p));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Sucht mpv: zuerst am eingestellten Pfad (Datei oder Ordner), dann wie üblich.
pub fn find_mpv_with(custom: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        let chosen = PathBuf::from(raw);
        if chosen.is_file() {
            return Some(chosen);
        }
        if chosen.is_dir() {
            for name in ["mpv.exe", "mpv"] {
                let candidate = chosen.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    find_mpv()
}

/// True, wenn mpv gefunden wurde (auch am eingestellten Pfad).
pub fn mpv_available(custom: Option<&str>) -> bool {
    find_mpv_with(custom).is_some()
}

/// True, wenn `NOVA_PLAYER` den Player fest vorgibt.
pub fn backend_forced() -> bool {
    env_override().is_some()
}

/// Findet den Player: `NOVA_PLAYER` hat Vorrang, sonst mpv (auch am
/// eingestellten Pfad), dann VLC, dann System.
pub fn detect_backend_with(mpv_path: Option<&str>) -> Backend {
    if let Some(forced) = env_override() {
        return forced;
    }
    if find_mpv_with(mpv_path).is_some() {
        Backend::Mpv
    } else if find_vlc().is_some() {
        Backend::Vlc
    } else {
        Backend::System
    }
}

pub fn detect_backend() -> Backend {
    detect_backend_with(None)
}

/// Kurzer Infotext für die Einstellungen.
pub fn backend_info_with(mpv_path: Option<&str>) -> String {
    if let Some(path) = find_mpv_with(mpv_path) {
        format!("mpv gefunden: {}", path.display())
    } else if let Some(path) = find_vlc() {
        format!("VLC gefunden: {}", path.display())
    } else {
        "Kein mpv oder VLC gefunden – Streams öffnen im Standard-Programm.".to_string()
    }
}

pub fn backend_info() -> String {
    backend_info_with(None)
}

/// Offizielle Seite mit Anleitung und Downloads für mpv.
pub const MPV_DOWNLOAD_URL: &str = "https://mpv.io/installation/";

/// Öffnet eine Web-Adresse im Standard-Programm (ohne Shell).
pub fn open_url(url: &str) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = spawn_process(OsStr::new(program), &[url.to_string()]);
}

pub struct PlayerRequest<'a> {
    pub title: &'a str,
    pub show_title: &'a str,
    pub stream: &'a Stream,
    pub start_ms: i64,
    pub subtitle_size: &'a str,
    pub subtitle_background: bool,
    pub subtitle_outline: bool,
    pub subtitle_position: &'a str,
    pub night_audio: bool,
}

pub struct PlayerHandle {
    backend: Backend,
    child: Child,
    status: Option<ExitStatus>,
    progress_file: Option<PathBuf>,
    end_file: Option<PathBuf>,
    temp_dir: Option<PathBuf>,
}

impl PlayerHandle {
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// True, solange der Player-Prozess läuft. Der Exit-Status wird gemerkt.
    pub fn is_running(&mut self) -> bool {
        if self.status.is_some() {
            return false;
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.status = Some(status);
                false
            }
            Ok(None) => true,
            Err(_) => false,
        }
    }

    /// Letzter Fortschritt aus der mpv-Datei als (position_ms, duration_ms).
    pub fn read_progress(&self) -> Option<(i64, i64)> {
        let path = self.progress_file.as_ref()?;
        let text = fs::read_to_string(path).ok()?;
        parse_progress(&text)
    }

    /// True, wenn mpv das Ende der Datei gemeldet hat (auch wenn das
    /// eingebettete Fenster noch offen ist).
    pub fn ended(&self) -> bool {
        self.end_file.as_ref().map(|p| p.exists()).unwrap_or(false)
    }

    /// Beendet den Player, falls er noch läuft.
    pub fn kill(&mut self) {
        if self.status.is_none() {
            let _ = self.child.kill();
            self.status = self.child.wait().ok();
        }
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        self.kill();
        if let Some(dir) = self.temp_dir.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Startet den Player. Fehler kommen als kurzer deutscher Text ohne Link.
/// Mit `wid` läuft mpv eingebettet in diesem Fenster; VLC und das
/// Standard-Programm öffnen immer ein eigenes Fenster.
pub fn launch(
    req: &PlayerRequest,
    wid: Option<u64>,
    mpv_path: Option<&str>,
) -> Result<PlayerHandle, String> {
    let backend = detect_backend_with(mpv_path);
    match backend {
        Backend::Mpv => launch_mpv_in(req, wid, mpv_path),
        Backend::Vlc => launch_vlc(req),
        Backend::System => launch_system(req),
    }
}

fn start_error() -> String {
    "Der Player konnte nicht gestartet werden.".to_string()
}

/// Startet mpv. Mit `wid` (Fenster-Handle) läuft das Bild eingebettet in
/// diesem Fenster, ohne `wid` in einem eigenen Fenster.
fn launch_mpv_in(
    req: &PlayerRequest,
    wid: Option<u64>,
    mpv_path: Option<&str>,
) -> Result<PlayerHandle, String> {
    let program = find_mpv_with(mpv_path).ok_or_else(start_error)?;
    let temp_dir = make_temp_dir().map_err(|_| start_error())?;
    let script_path = temp_dir.join("progress.lua");
    let progress_path = temp_dir.join("progress.txt");
    let end_path = temp_dir.join("ended.txt");

    let written = fs::write(&script_path, lua_script()).is_ok();
    if !written {
        let _ = fs::remove_dir_all(&temp_dir);
        return Err(start_error());
    }

    let args = build_mpv_args(req, &script_path, &progress_path, &end_path, wid);
    match spawn_process(program.as_os_str(), &args) {
        Ok(child) => Ok(PlayerHandle {
            backend: Backend::Mpv,
            child,
            status: None,
            progress_file: Some(progress_path),
            end_file: Some(end_path),
            temp_dir: Some(temp_dir),
        }),
        Err(_) => {
            let _ = fs::remove_dir_all(&temp_dir);
            Err(start_error())
        }
    }
}

fn launch_vlc(req: &PlayerRequest) -> Result<PlayerHandle, String> {
    let program = find_vlc().ok_or_else(start_error)?;
    let args = build_vlc_args(req);
    match spawn_process(program.as_os_str(), &args) {
        Ok(child) => Ok(PlayerHandle {
            backend: Backend::Vlc,
            child,
            status: None,
            progress_file: None,
            end_file: None,
            temp_dir: None,
        }),
        Err(_) => Err(start_error()),
    }
}

fn launch_system(req: &PlayerRequest) -> Result<PlayerHandle, String> {
    let url = &req.stream.url;
    let (program, args): (&str, Vec<String>) = {
        #[cfg(windows)]
        {
            // explorer öffnet die URL im Standard-Programm, ohne Shell.
            ("explorer", vec![url.clone()])
        }
        #[cfg(target_os = "macos")]
        {
            ("open", vec![url.clone()])
        }
        #[cfg(all(not(windows), not(target_os = "macos")))]
        {
            ("xdg-open", vec![url.clone()])
        }
    };
    match spawn_process(OsStr::new(program), &args) {
        Ok(child) => Ok(PlayerHandle {
            backend: Backend::System,
            child,
            status: None,
            progress_file: None,
            end_file: None,
            temp_dir: None,
        }),
        Err(_) => Err(start_error()),
    }
}

fn spawn_process(program: &OsStr, args: &[String]) -> std::io::Result<Child> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
}

fn make_temp_dir() -> std::io::Result<PathBuf> {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nova-player-{}-{}", std::process::id(), n));
    // Ein Rest eines früheren Laufs mit derselben Prozessnummer darf kein
    // altes ended.txt behalten.
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn parse_progress(text: &str) -> Option<(i64, i64)> {
    let mut parts = text.split_whitespace();
    let position: i64 = parts.next()?.parse().ok()?;
    let duration: i64 = parts.next()?.parse().ok()?;
    if position < 0 || duration < 0 {
        return None;
    }
    Some((position, duration))
}

/// Größe der Untertitel in mpv-Punkten. Android nutzt sp; mpv erwartet größere Werte.
fn map_sub_font_size(size: &str) -> i32 {
    (SubtitleOptions::size_sp(size) * 1.7).round() as i32
}

fn sub_pos(position: &str) -> i32 {
    if position == "Mitte" {
        62
    } else {
        100
    }
}

fn title_of(req: &PlayerRequest) -> String {
    let title = req.title.trim();
    if !title.is_empty() {
        title.to_string()
    } else {
        req.show_title.trim().to_string()
    }
}

fn build_mpv_args(
    req: &PlayerRequest,
    script_path: &Path,
    progress_path: &Path,
    end_path: &Path,
    wid: Option<u64>,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    match wid {
        Some(handle) => {
            args.push(format!("--wid={handle}"));
            args.push("--force-window=no".to_string());
            // Das eingebettete Bild liegt über dem Nova-Fenster. Deshalb
            // braucht mpv seine eigene Steuerung und seine Tastenbelegung:
            // Maus für die Leiste, Leertaste Pause, Pfeile spulen, q beendet.
            args.push("--osc=yes".to_string());
            args.push("--input-default-bindings=yes".to_string());
            args.push("--input-cursor=yes".to_string());
            args.push("--input-vo-keyboard=yes".to_string());
        }
        None => {
            args.push("--force-window=yes".to_string());
        }
    }
    args.push("--keep-open=no".to_string());
    args.push(format!("--title={}", title_of(req)));
    args.push(format!("--user-agent={UA}"));

    if let Some(referer) = req
        .stream
        .referer
        .as_deref()
        .filter(|r| !r.trim().is_empty())
    {
        args.push(format!("--referrer={referer}"));
    }
    if !req.stream.headers.is_empty() {
        let fields = req
            .stream
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join(",");
        args.push(format!("--http-header-fields={fields}"));
    }
    if req.start_ms > 5000 {
        args.push(format!("--start={:.3}", req.start_ms as f64 / 1000.0));
    }

    args.push(format!("--script={}", script_path.display()));
    args.push(format!(
        "--script-opts=nova_out={},nova_end={},nova_embed={}",
        progress_path.display(),
        end_path.display(),
        if wid.is_some() { 1 } else { 0 }
    ));

    args.push(format!("--sub-font-size={}", map_sub_font_size(req.subtitle_size)));
    args.push(format!(
        "--sub-back-color={}",
        if req.subtitle_background {
            "0.0/0.0/0.0/0.588"
        } else {
            "0.0/0.0/0.0/0.0"
        }
    ));
    args.push(format!(
        "--sub-border-size={}",
        if req.subtitle_outline { "3" } else { "0" }
    ));
    args.push(format!(
        "--sub-border-color={}",
        if req.subtitle_outline {
            "0.0/0.0/0.0/1.0"
        } else {
            "0.0/0.0/0.0/0.0"
        }
    ));
    args.push(format!("--sub-pos={}", sub_pos(req.subtitle_position)));

    if req.night_audio {
        args.push("--af=dynaudnorm".to_string());
    }

    args.push(req.stream.url.clone());
    args
}

fn build_vlc_args(req: &PlayerRequest) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--no-one-instance".to_string(),
        "--play-and-exit".to_string(),
        "--no-video-title-show".to_string(),
        format!("--meta-title={}", title_of(req)),
        format!("--http-user-agent={UA}"),
    ];
    if let Some(referer) = req
        .stream
        .referer
        .as_deref()
        .filter(|r| !r.trim().is_empty())
    {
        args.push(format!("--http-referrer={referer}"));
    }
    if req.start_ms > 5000 {
        args.push(format!("--start-time={:.3}", req.start_ms as f64 / 1000.0));
    }
    args.push(req.stream.url.clone());
    args
}

/// Lua-Skript für mpv: schreibt periodisch `position_ms duration_ms`.
fn lua_script() -> &'static str {
    r#"-- Nova: schreibt den Fortschritt in eine Datei.
local out = mp.get_opt("nova_out")
local ended = mp.get_opt("nova_end")
local function mark_end()
  if not ended then return end
  local f = io.open(ended, "w")
  if f then
    f:write("1")
    f:close()
  end
end
local function write()
  if not out then return end
  local pos = mp.get_property_number("time-pos")
  local dur = mp.get_property_number("duration")
  if pos and dur and dur > 0 and pos >= 0 then
    local f = io.open(out, "w")
    if f then
      f:write(string.format("%.0f %.0f", pos * 1000, dur * 1000))
      f:close()
    end
  end
end
mp.register_event("file-loaded", write)
mp.register_event("end-file", function(ev)
  -- Nur ein natuerliches Ende zaehlt. Beenden mit q/Esc ist kein Ende.
  if ev and ev.reason == "eof" then
    write()
    mark_end()
  end
end)
mp.add_periodic_timer(0.25, write)
-- Esc beendet den eingebetteten Player, damit man das Vollbild schliessen kann.
if mp.get_opt("nova_embed") == "1" then
  mp.add_forced_key_binding("ESC", "nova-quit", function()
    mp.command("quit")
  end)
end
"#
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn stream() -> Stream {
        Stream {
            url: "https://example.test/video.m3u8".to_string(),
            referer: Some("https://example.test/page".to_string()),
            headers: BTreeMap::new(),
        }
    }

    fn req<'a>(stream: &'a Stream, start_ms: i64) -> PlayerRequest<'a> {
        PlayerRequest {
            title: "Folge 1",
            show_title: "Serie",
            stream,
            start_ms,
            subtitle_size: "Normal",
            subtitle_background: true,
            subtitle_outline: true,
            subtitle_position: "Unten",
            night_audio: false,
        }
    }

    #[test]
    fn start_only_after_five_seconds() {
        let s = stream();
        let script = Path::new("/tmp/x/progress.lua");
        let progress = Path::new("/tmp/x/progress.txt");
        let early = build_mpv_args(&req(&s, 5000), script, progress, Path::new("/tmp/x/ended.txt"), None);
        assert!(early.iter().all(|a| !a.starts_with("--start=")));
        let later = build_mpv_args(&req(&s, 9500), script, progress, Path::new("/tmp/x/ended.txt"), None);
        assert!(later.iter().any(|a| a == "--start=9.500"));
        let vlc_early = build_vlc_args(&req(&s, 5000));
        assert!(vlc_early.iter().all(|a| !a.starts_with("--start-time=")));
        let vlc_later = build_vlc_args(&req(&s, 9500));
        assert!(vlc_later.iter().any(|a| a == "--start-time=9.500"));
    }

    #[test]
    fn referer_and_headers_are_passed() {
        let mut s = stream();
        s.headers
            .insert("X-Test".to_string(), "wert".to_string());
        let r = req(&s, 0);
        let args = build_mpv_args(&r, Path::new("s"), Path::new("p"), Path::new("e"), None);
        assert!(args.iter().any(|a| a == "--referrer=https://example.test/page"));
        assert!(args.iter().any(|a| a == "--http-header-fields=X-Test: wert"));
        assert!(args.iter().any(|a| *a == format!("--user-agent={UA}")));
        assert_eq!(args.last().map(String::as_str), Some("https://example.test/video.m3u8"));

        let mut no_ref = stream();
        no_ref.referer = None;
        let args = build_mpv_args(&req(&no_ref, 0), Path::new("s"), Path::new("p"), Path::new("e"), None);
        assert!(args.iter().all(|a| !a.starts_with("--referrer=")));
        assert!(args.iter().all(|a| !a.starts_with("--http-header-fields=")));
    }

    #[test]
    fn subtitle_options_are_mapped() {
        assert_eq!(map_sub_font_size("Sehr klein"), 24);
        assert_eq!(map_sub_font_size("Normal"), 41);
        assert_eq!(map_sub_font_size("Sehr groß"), 65);
        assert_eq!(sub_pos("Unten"), 100);
        assert_eq!(sub_pos("Mitte"), 62);

        let s = stream();
        let mut r = req(&s, 0);
        r.subtitle_background = false;
        r.subtitle_outline = false;
        r.subtitle_position = "Mitte";
        let args = build_mpv_args(&r, Path::new("s"), Path::new("p"), Path::new("e"), None);
        assert!(args.iter().any(|a| a == "--sub-back-color=0.0/0.0/0.0/0.0"));
        assert!(args.iter().any(|a| a == "--sub-border-size=0"));
        assert!(args.iter().any(|a| a == "--sub-border-color=0.0/0.0/0.0/0.0"));
        assert!(args.iter().any(|a| a == "--sub-pos=62"));
        assert!(args.iter().any(|a| a == "--sub-font-size=41"));
    }

    #[test]
    fn night_audio_adds_filter() {
        let s = stream();
        let mut r = req(&s, 0);
        let plain = build_mpv_args(&r, Path::new("s"), Path::new("p"), Path::new("e"), None);
        assert!(plain.iter().all(|a| !a.starts_with("--af=")));
        r.night_audio = true;
        let loud = build_mpv_args(&r, Path::new("s"), Path::new("p"), Path::new("e"), None);
        assert!(loud.iter().any(|a| a == "--af=dynaudnorm"));
    }

    #[test]
    fn script_and_progress_paths_are_passed() {
        let s = stream();
        let r = req(&s, 0);
        let args = build_mpv_args(
            &r,
            Path::new("/tmp/nova/progress.lua"),
            Path::new("/tmp/nova/progress.txt"),
            Path::new("/tmp/nova/ended.txt"),
            None,
        );
        assert!(args
            .iter()
            .any(|a| a == "--script=/tmp/nova/progress.lua"));
        assert!(args
            .iter()
            .any(|a| a == "--script-opts=nova_out=/tmp/nova/progress.txt,nova_end=/tmp/nova/ended.txt,nova_embed=0"));
        let lua = lua_script();
        assert!(lua.contains("nova_out"));
        assert!(lua.contains("nova_end"));
        assert!(lua.contains("nova_embed"));
        assert!(lua.contains("add_periodic_timer(0.25"));
        // Nur ein natuerliches Ende zaehlt als gesehen, nicht q/Esc.
        assert!(lua.contains("ev.reason == \"eof\""));
        assert!(lua.contains("if ev and ev.reason"));
    }

    #[test]
    fn embedded_mpv_uses_window_handle() {
        let s = stream();
        let r = req(&s,0);
        let embedded = build_mpv_args(&r, Path::new("s"), Path::new("p"), Path::new("e"), Some(12345));
        assert!(embedded.iter().any(|a| a == "--wid=12345"));
        assert!(embedded.iter().any(|a| a == "--force-window=no"));
        assert!(embedded.iter().any(|a| a == "--osc=yes"));
        assert!(embedded.iter().any(|a| a == "--input-default-bindings=yes"));
        assert!(embedded.iter().all(|a| a != "--input-default-bindings=no"));
        assert!(embedded.iter().any(|a| a == "--input-cursor=yes"));
        assert!(embedded.iter().any(|a| a == "--input-vo-keyboard=yes"));
        assert!(embedded
            .iter()
            .any(|a| a.starts_with("--script-opts=") && a.ends_with("nova_embed=1")));
        let lua = lua_script();
        assert!(lua.contains("if mp.get_opt(\"nova_embed\") == \"1\" then"));
        let own = build_mpv_args(&r, Path::new("s"), Path::new("p"), Path::new("e"), None);
        assert!(own.iter().any(|a| a == "--force-window=yes"));
        assert!(own.iter().all(|a| !a.starts_with("--wid=")));
    }

    #[test]
    fn custom_mpv_path_is_found() {
        let dir = std::env::temp_dir().join(format!("nova-mpv-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let fake = dir.join("mpv");
        let _ = fs::write(&fake, "");
        assert_eq!(
            find_mpv_with(Some(fake.to_str().unwrap())),
            Some(fake.clone())
        );
        assert_eq!(
            find_mpv_with(Some(dir.to_str().unwrap())),
            Some(fake.clone())
        );
        assert!(mpv_available(Some(fake.to_str().unwrap())));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_text_is_parsed_tolerantly() {
        assert_eq!(parse_progress("12345 67890"), Some((12345, 67890)));
        assert_eq!(parse_progress("  100 200 \n"), Some((100, 200)));
        assert_eq!(parse_progress(""), None);
        assert_eq!(parse_progress("abc def"), None);
        assert_eq!(parse_progress("-5 100"), None);
        assert_eq!(parse_progress("-5 -100"), None);
        assert_eq!(parse_progress("12345"), None);
    }
}
