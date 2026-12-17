# Agents

## Modus-Kürzel

Diese Kürzel gelten in allen Chats dieses Projekts. Ein Kürzel am Anfang einer Nachricht oder allein in einer Nachricht setzt den Modus für den ganzen Chat. Ohne ein neues Kürzel bleibt er gültig; `#normal` beendet ihn.

- `#review`: Codereview-Schleife ohne Release. Autonom arbeiten. Nachfragen nur bei größeren oder riskanten Auswirkungen. Gewünschte Änderungen umsetzen, bauen und testen, Code-Review bis keine blockierenden Findings bleiben, Ergebnis berichten. Keine Version erhöhen, kein Commit, kein Push, kein Release.
- `#review-release`: Codereview-Schleife mit Release. Autonom arbeiten. Nachfragen nur bei größeren oder riskanten Auswirkungen. Wie `#review`; wenn keine blockierenden Findings bleiben, das Release durchführen:
  1. Version in `Cargo.toml` erhöhen (und `Cargo.lock` mitziehen).
  2. `cargo check`, `cargo test` und `cargo build --release` lokal prüfen.
  3. Commit auf `main`, Tag `v<version>` setzen, beides pushen.
  4. CI prüfen (Workflow auf `main` und Tag-Lauf), Release `v<version>` samt Dateien prüfen: `nova-windows-x86_64.zip`, `nova-linux-x86_64.tar.gz`, `nova-windows-x86_64.exe`, `nova-linux-x86_64`.
  5. Endstand mit den tatsächlich gesehenen Prüfungen berichten; Oberfläche und Player nicht als geprüft ausgeben, wenn sie nicht sichtbar getestet wurden.
- `#normal`: Beendet den Modus für den Chat. Es gelten wieder die normalen Regeln: keine automatische Codereview-Schleife und kein automatisches Release; Commit, Push und Release nur auf ausdrückliche Anfrage.

## Hinweise zum Projekt

- Rust-Desktop-Port von Nova (egui/eframe), Wiedergabe über mpv, sonst VLC, sonst das Standard-Programm.
- UI-Texte sind deutsch. Die Oberfläche nennt keine Hoster, Quellen oder Stream-Links.
- Kein automatisches Installieren fremder Programme durch die App; der Update-Knopf tauscht nur Nova selbst aus.
- Token und Zugangsdaten nie in Dateien, Commits oder Antworten schreiben.
