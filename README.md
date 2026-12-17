# Nova Desktop

Nova für den Desktop-PC: Filme, Serien und Anime in einer schlanken, schnellen
App. Geschrieben in Rust mit egui/eframe. Die Wiedergabe läuft in einem
externen Player (mpv, sonst VLC, sonst das Standard-Programm des Systems).

## Funktionen

- Drei Kataloge: Filme, Serien und Anime
- Beliebt, A–Z, Genre und Suche (mit Verlauf)
- Detailseite mit Staffeln, Folgen, Gesehen-Markierungen und Favoriten
- Meine Liste: Weiterschauen, Favoritenliste, neue Folgen
- Profile mit eigenem Fortschritt und eigener Favoritenliste
- Einstellungen für Tonspur, Untertitel, Anbieter, Autoplay, Nachtmodus
- Sicherung als JSON-Datei (kompatibel zur Android-App), auch per Drag & Drop
- Prüfung der Favoritenliste auf neue Folgen
- Update-Check beim Start; ein Knopf lädt die neue Version und tauscht sie
  automatisch gegen die laufende aus

## Download

Fertige Programme für Windows und Linux gibt es unter
[Releases](https://github.com/multeam3dia/nova-desktop/releases/latest):

- `nova-windows-x86_64.zip` (Windows, enthält `nova.exe`)
- `nova-linux-x86_64.tar.gz` (Linux)
- `nova-windows-x86_64.exe` und `nova-linux-x86_64` (nur die Programmdatei,
  für das automatische Update in der App)

Die Dateien baut GitHub Actions bei jedem Tag `v*` automatisch. Ein Lauf von
Hand startet den Workflow ohne Release.

## Bauen

Voraussetzung: Rust (stable) mit Cargo.

```
cargo build --release
```

Das Programm liegt danach unter `target/release/nova` (Linux/macOS) bzw.
`target\release\nova.exe` (Windows).

## Starten

```
cargo run --release
```

Für die Wiedergabe sollte `mpv` oder `vlc` installiert sein. Mit der
Umgebungsvariable `NOVA_PLAYER` (`mpv`, `vlc` oder `system`) lässt sich der
Player festlegen. Fehlt `mpv` beim Abspielen, fragt Nova nach dem Pfad zur
Programmdatei und bietet die offizielle Seite
<https://mpv.io/installation/> für den Download an.

## Daten

Einstellungen, Bibliothek, Cache und neue Folgen liegen als JSON im
Benutzerordner:

- Windows: `%APPDATA%\Nova`
- Linux: `~/.config/Nova`
- macOS: `~/Library/Application Support/Nova`

Sicherungen landen im Unterordner `backups`.

## Lizenz

MIT, siehe [LICENSE](LICENSE).
