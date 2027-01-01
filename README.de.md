# Timesaver
[English](README.md) · Deutsch

Ein schneller, schlanker Profiler für Code und Frames: Er zeigt, was jeder Thread eines Programms getan hat, wie lange
es gedauert hat und welche Frames geruckelt haben. Er ist für alle, die Echtzeit-Programme wie Spiele und
Musiksoftware in Rust oder C++ machen, und läuft unter Windows 10/11 und Linux.

![Die Zeitleiste eines Rucklers: ein langer roter Balken im Render-Thread, darunter die zehn größten Zeitfresser](docs/images/timeline.png)

## Download
Am einfachsten geht es mit dem [Creative Hub](https://github.com/spoerkfabian-oss/Creative-Hub): Er installiert und
aktualisiert alle Apps der Suite. Oder nimm die neueste Datei von der
[Release-Seite](https://github.com/spoerkfabian-oss/Timesaver/releases/latest):

| System | Datei |
|---|---|
| Windows 10/11 | `Timesaver-setup.exe`, oder `Timesaver-portable.zip` zum Entpacken an einem beliebigen Ort |
| Ubuntu 22.04 oder neuer, Zorin, Mint | `Timesaver-linux-amd64.deb` |
| Fedora | `Timesaver-linux-x86_64.rpm` |
| Andere Linux-Systeme | `Timesaver-linux-x86_64.tar.gz` (aktualisiert sich nicht selbst) |

> Die Windows-Dateien sind nicht signiert, deshalb warnt Windows vielleicht: „Weitere Informationen“, dann „Trotzdem
> ausführen“. Mach das nur mit Dateien von der Release-Seite dieses Repositorys. GitHub Actions baut sie aus dem
> Quellcode hier; wenn du sichergehen willst, vergleiche die SHA-256 auf der Release-Seite.

## Highlights
- **Ruckler sofort finden.** Rote Säulen sind Frames, die zu lange gedauert haben. Klicke auf eine, und eine Zeile
  sagt, was länger dauerte als sonst.

  ![Ein langer Frame im Vergleich mit einem üblichen: Das Laden einer Textur dauerte 31 ms](docs/images/compare.png)
- **Programme live beobachten.** Auch mehrere gleichzeitig, jedes getrennt aufgezeichnet. Von einer sehr langen Aufnahme
  bleibt der neueste Teil.

  ![Zwei Programme, die live beobachtet werden, mit einer Liste ihrer Frame-Zeiten](docs/images/live.png)
- **Vorher und nachher.** Vergleiche zwei Aufnahmen und sieh, was deine Änderung schneller oder langsamer gemacht hat.

  ![Eine Tabelle mit den Zeiten vor und nach einer Änderung](docs/images/before-after.png)
- **Misst, während du arbeitest.** Im Hintergrund hebt Timesaver die schlimmsten Ruckler auf. Ein Programm kann auch
  seine letzten Sekunden vor einem Absturz aufheben.

  ![Die Liste der Aufnahmen mit einem abgestürzten Programm](docs/images/recordings.png)
- **Bremst kaum, was es misst.** Das Aufzeichnen belegt keinen neuen Speicher und wartet nie, es darf also auch in
  Audio-Callbacks laufen.

Es gibt auch ein helles Aussehen und einen Flame Graph, der zeigt, wo die Zeit bleibt:

![Der Flame Graph eines Rucklers im hellen Aussehen](docs/images/light.png)

## Benutzen
Das Fenster spricht Deutsch, wenn dein Computer auf Deutsch eingestellt ist. Ändern kannst du das in „Einstellungen“.

1. Starte Timesaver und klicke auf „Demo laden“. Jeder Balken ist ein Stück Arbeit.
2. Drehe das Mausrad zum Zoomen, ziehe zum Verschieben und klicke auf einen Balken für Details.
3. Klicke oben auf eine rote Säule: Das ist ein Ruckler. Die Zeile unten sagt, woran es lag.
   „Top 10“, „Flammenbild“ und „Vergleichen“ zeigen mehr.
4. Klicke auf „Live“ und starte ein Programm mit eingebautem Timesaver, um es beim Laufen zu beobachten.

Mit F1 öffnet sich ein kurzes Buch mit Zeichnungen, das alles Schritt für Schritt erklärt. Alle
Funktionen stehen in der [Anleitung](docs/GUIDE.md) (auf Englisch).

![Das erste Kapitel des Buchs im Fenster](docs/images/book.png)

## Aus dem Quellcode bauen
Installiere Rust von <https://rustup.rs>. Die richtige Version wird automatisch gewählt. Die Tests brauchen auch einen
C++-Compiler: unter Windows die Visual Studio Build Tools, unter Debian und Ubuntu das Paket `g++`. Unter Linux braucht
das Fenster `libxkbcommon-x11` (Paket `libxkbcommon-x11-0` unter Debian und Ubuntu) und einen OpenGL-Treiber.

```bash
cargo run --release -p trace-app
```

Alle Prüfungen starten (Formatierung, Linter, Tests):

```bash
scripts/check.sh
```

Die Dokumente für Entwickler sind auf Englisch:
- [ARCHITECTURE.md](ARCHITECTURE.md): wie der Code aufgeteilt ist
- [docs/FORMAT.md](docs/FORMAT.md): das Dateiformat `.trace`
- [docs/MEASUREMENTS.md](docs/MEASUREMENTS.md): die Dateien der Messung im Hintergrund
- [ROADMAP.md](ROADMAP.md) und [NOTES.md](NOTES.md): Plan, Entscheidungen und offene Fragen
- [CLAUDE.md](CLAUDE.md): Regeln für die Arbeit an diesem Repository

## Timesaver
Timesaver lässt sich in jedes Programm einbauen, damit es zeigt, was darin passiert:

### Ein eigenes Rust-Programm messen
Füge die Crate `trace-client` hinzu, starte eine Session und benenne, was du sehen willst. Alle Schritte stehen in der
[Anleitung](docs/GUIDE.md#measure-your-own-rust-program).

```rust
let session = trace_client::Session::live()?;
session.handle().register_thread("Main");
trace_client::zone!("Physics"); // gemessen bis zum Ende des Blocks
trace_client::frame_mark!();
```

### Ein eigenes C++-Programm messen
Nimm die eine Header-Datei `cpp/trace_client.hpp` (C++17). Siehe [cpp/README.md](cpp/README.md).

## Die Suite
| App | Was sie ist | Systeme |
|---|---|---|
| [Creative Hub](https://github.com/spoerkfabian-oss/Creative-Hub) | Installiert, aktualisiert und startet die Suite | Windows, Linux |
| [Ungine](https://github.com/spoerkfabian-oss/Ungine) | Spiele-Engine mit Editor | Windows, Linux |
| [Musiton](https://github.com/spoerkfabian-oss/Musiton) | Digitales Tonstudio (DAW) | Windows, Linux |
| [Soundify](https://github.com/spoerkfabian-oss/Soundify) | Wavetable-Synthesizer, App und Plugin | Windows, Linux |
| [Ambiton](https://github.com/spoerkfabian-oss/Ambiton) | Synthesizer für Geräusche und Soundeffekte | Windows, Linux |
| [Timesaver](https://github.com/spoerkfabian-oss/Timesaver) | Profiler für Code und Frames | Windows, Linux |
| [Knowlify](https://github.com/spoerkfabian-oss/Knowlify) | Notizen und Canvas | Windows, Linux |
| [SysMon](https://github.com/spoerkfabian-oss/SysMon) | Systemmonitor | Linux |
| [Vaultiton](https://github.com/spoerkfabian-oss/Vaultiton) | Archiv für Presets und Assets | Windows, Linux |

## Lizenz
Eine von beiden, wie du möchtest: [Apache License, Version 2.0](LICENSE-APACHE) oder [MIT-Lizenz](LICENSE-MIT).
Beiträge werden unter denselben zwei Lizenzen angenommen, ohne weitere Bedingungen.

Timesaver ist von [Tracy](https://github.com/wolfpld/tracy) inspiriert. Das Fenster benutzt die Schrift
[Inter](https://github.com/rsms/inter) unter der [SIL Open Font License](crates/trace-app/assets/fonts/OFL.txt).
