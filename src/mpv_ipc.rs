//! Steuerung von mpv über die JSON-IPC-Schnittstelle.
//!
//! Im eingebetteten Modus hat mpv keine eigene Steuerleiste und bekommt
//! keine Eingaben. Nova zeichnet die Steuerleiste selbst und schickt
//! Befehle wie Pause, Spulen und Lautstärke über einen benannten Pipe
//! (Windows) an mpv.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

static PIPE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Pfad für den IPC-Kanal eines neuen mpv-Prozesses.
pub fn new_pipe_path() -> String {
    let n = PIPE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\nova-mpv-{pid}-{n}")
    }
    #[cfg(not(windows))]
    {
        std::env::temp_dir()
            .join(format!("nova-mpv-{pid}-{n}.sock"))
            .display()
            .to_string()
    }
}

/// Baut eine JSON-Befehlszeile für mpv, z. B. `{"command":["cycle","pause"]}`.
pub fn command_line(args: &[&str]) -> String {
    let mut line = serde_json::json!({ "command": args }).to_string();
    line.push('\n');
    line
}

pub struct MpvIpc {
    writer: File,
}

impl MpvIpc {
    /// Verbindet sich mit dem IPC-Kanal. Gibt `None` zurück, solange mpv
    /// den Kanal noch nicht angelegt hat.
    pub fn connect(path: &str) -> Option<MpvIpc> {
        let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
        let mut reader = file.try_clone().ok()?;
        // Antworten von mpv abholen, damit der Kanal nicht vollläuft.
        thread::spawn(move || {
            let mut br = BufReader::new(&mut reader);
            let mut line = String::new();
            loop {
                line.clear();
                match br.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
        Some(MpvIpc { writer: file })
    }

    /// Schickt einen Befehl an mpv. True, wenn er geschrieben wurde.
    pub fn send(&mut self, args: &[&str]) -> bool {
        let line = command_line(args);
        self.writer
            .write_all(line.as_bytes())
            .and_then(|_| self.writer.flush())
            .is_ok()
    }

    pub fn set_pause(&mut self, paused: bool) -> bool {
        self.send(&["set_property", "pause", if paused { "yes" } else { "no" }])
    }

    pub fn set_volume(&mut self, volume: i32) -> bool {
        self.send(&["set_property", "volume", &volume.to_string()])
    }

    pub fn seek_absolute(&mut self, seconds: f64) -> bool {
        self.send(&["seek", &format!("{seconds:.3}"), "absolute"])
    }

    pub fn seek_relative(&mut self, seconds: f64) -> bool {
        self.send(&["seek", &format!("{seconds:.3}"), "relative"])
    }

    pub fn quit(&mut self) -> bool {
        self.send(&["quit"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_json_commands() {
        assert_eq!(
            command_line(&["cycle", "pause"]),
            "{\"command\":[\"cycle\",\"pause\"]}\n"
        );
        assert_eq!(
            command_line(&["set_property", "volume", "55"]),
            "{\"command\":[\"set_property\",\"volume\",\"55\"]}\n"
        );
        assert_eq!(
            command_line(&["seek", "12.500", "absolute"]),
            "{\"command\":[\"seek\",\"12.500\",\"absolute\"]}\n"
        );
    }

    #[test]
    fn pipe_paths_are_unique() {
        let a = new_pipe_path();
        let b = new_pipe_path();
        assert_ne!(a, b);
        assert!(a.contains("nova-mpv-"));
    }

    #[test]
    fn connect_fails_for_missing_pipe() {
        assert!(MpvIpc::connect(&new_pipe_path()).is_none());
    }
}
