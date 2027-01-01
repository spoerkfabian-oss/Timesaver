//! The German texts of the book. A test compares them with the English ones.

use super::chapters::Block::{Code, Picture as Show, Points, Steps, Table, Text, Title};
use super::chapters::{Block, Chapter, Try};
use super::pictures;

pub(super) const CHAPTERS: &[Chapter] = &[
    Chapter {
        title: "Erste Schritte",
        blocks: &[
            Text(
                "Timesaver zeigt, was ein Programm mit seiner Zeit macht. Ein Spiel hat etwa 16 \
                 Millisekunden für jedes Bild. Dauert etwas länger, siehst du einen Ruckler. Hier \
                 findest du heraus, was es war.",
            ),
            Show(&pictures::TIMELINE),
            Points(&[
                "Die Zeit läuft von links nach rechts. Das Lineal oben zeigt sie an.",
                "Jeder Balken ist ein Stück Arbeit. Ein breiter dauerte lang, ein schmaler kurz.",
                "Ein Balken unter einem anderen ist ein Teil davon: Shadows gehört zu Render.",
                "Jeder Thread hat eigene Zeilen. Threads arbeiten gleichzeitig.",
            ]),
            Title("Probier es aus"),
            Steps(&[
                "Klicke auf \"Demo laden\". Du siehst ein ausgedachtes Spiel mit ein paar Rucklern.",
                "Fahre mit der Maus über einen Balken. Du siehst seinen Namen und seine Dauer.",
                "Drehe das Mausrad zum Zoomen und ziehe, um dich zu bewegen.",
                "Klicke auf einen Balken, dann bleibt unten stehen, was über ihn bekannt ist. Esc \
                 lässt ihn los.",
            ]),
            Block::Try(Try::Demo),
        ],
    },
    Chapter {
        title: "Umsehen",
        blocks: &[
            Table(&[
                ("Mausrad", "Zoomt um die Maus herum"),
                (
                    "Ziehen",
                    "Bewegt; hoch und runter blättert durch die Threads",
                ),
                ("Umschalt + Mausrad", "Bewegt zur Seite"),
                ("Doppelklick auf einen Balken", "Zoomt zu ihm"),
                ("Taste Pos1", "Zeigt alles, wie \"Alles zeigen\""),
            ]),
            Text(
                "Ein blasser Balken steht für mehrere kurze, die zu schmal zum Sehen wären. Zoome \
                 heran, dann trennen sie sich.",
            ),
            Title("Etwas am Namen finden"),
            Steps(&[
                "Klicke auf \"Suchen\" oder drücke Strg + F.",
                "Tippe einen Teil des Namens. Alles andere verblasst.",
                "Enter springt zum nächsten Treffer, Umschalt + Enter zum vorigen.",
                "\"Leeren\" beendet die Suche, oder Esc beim Tippen.",
            ]),
            Title("Mach es passend für dich"),
            Text(
                "In \"Einstellungen\" änderst du die Sprache, die Größe von allem, wie viel Zeit \
                 die Live-Ansicht zeigt, und mehr. Strg und + oder − ändert die Größe auch.",
            ),
        ],
    },
    Chapter {
        title: "Einen Ruckler finden",
        blocks: &[
            Text(
                "Das Diagramm oben hat eine Säule für jedes Bild des Spiels. Alle sollten etwa \
                 gleich hoch sein. Eine rote dauerte viel länger als sonst: ein Ruckler.",
            ),
            Show(&pictures::STUTTER),
            Steps(&[
                "Klicke auf eine rote Säule. Der Zeitverlauf springt zu diesem Bild.",
                "Lies die Zeile unten. Sie sagt, was länger dauerte als in den Bildern davor und \
                 danach.",
                "Klicke auf \"Ursache zeigen\", um diesen Balken zu sehen.",
                "Klicke auf \"Top 10\". Du siehst, was in diesem Bild am meisten Zeit brauchte.",
                "Halte Umschalt und klicke auf eine normale Säule. Dann zeigt \"Vergleichen\", was \
                 anders war.",
            ]),
            Title("Setze deine eigene Grenze"),
            Text(
                "\"Grenze\" listet jedes Bild auf, das länger dauerte, als du erlaubst, auch \
                 während das Programm läuft. Ein Spiel mit 60 Bildern pro Sekunde braucht 16,7 ms, \
                 eines mit 144 braucht 6,9 ms. Klicke auf eine Zeile, um das Bild zu sehen.",
            ),
        ],
    },
    Chapter {
        title: "Wohin die Zeit geht",
        blocks: &[
            Text(
                "Diese Seiten handeln vom gewählten Bild oder von der Zeit, die du gemessen hast. \
                 Ist nichts gewählt, handeln sie von der ganzen Aufnahme.",
            ),
            Title("Flammenbild"),
            Show(&pictures::FLAME),
            Text(
                "\"Flammenbild\" zählt alle Arbeit mit demselben Namen an derselben Stelle \
                 zusammen. Sieh dir die breitesten Balken zuerst an. Ein Klick vergrößert einen; \
                 \"Alles anzeigen\" führt zurück.",
            ),
            Title("Top 10"),
            Text(
                "\"Top 10\" listet die zehn Namen auf, die selbst am meisten Zeit brauchen. Zeit \
                 in den Balken darunter zählt nicht mit. Hier lohnt sich also die Arbeit am \
                 Programm.",
            ),
        ],
    },
    Chapter {
        title: "Messen und markieren",
        blocks: &[
            Show(&pictures::MARKER),
            Title("Messen"),
            Text(
                "Ziehe auf dem Lineal, oder irgendwo mit der rechten Maustaste. Du siehst, wie \
                 lang diese Zeit ist. Ein Klick auf das Lineal oder Esc entfernt sie.",
            ),
            Title("Eine Stelle markieren"),
            Steps(&[
                "Fahre mit der Maus zu der Stelle und drücke M.",
                "Tippe einen Namen und drücke Enter.",
                "Die Seite \"Marken\" listet alle auf. \"Zeigen\" springt zu einer.",
            ]),
            Text(
                "Hast du vorher eine Zeit gemessen oder einen Balken angeklickt, markiert M alles \
                 davon. Ein Klick auf das farbige Kästchen wechselt die Farbe.",
            ),
            Text(
                "Die Marken einer Datei werden von selbst behalten, in einer kleinen Liste \
                 daneben. Gib beide Dateien weiter, wenn jemand sie sehen soll. \"Liste \
                 speichern…\" macht eine Kopie für Excel.",
            ),
        ],
    },
    Chapter {
        title: "Vorher und nachher",
        blocks: &[
            Text(
                "Hat eine Änderung das Programm schneller gemacht? Vergleiche zwei Aufnahmen davon.",
            ),
            Show(&pictures::COMPARE),
            Steps(&[
                "Öffne die neuere Aufnahme und klicke auf \"Vorher/Nachher\".",
                "Klicke auf \"Frühere Aufnahme öffnen…\" und wähle die ältere.",
                "Grün wurde schneller, rot wurde langsamer. Grau ist zu wenig, um wichtig zu sein.",
            ]),
            Text(
                "Es geht auch andersherum: \"Zum Vergleichen merken\" merkt sich, was du jetzt \
                 siehst. Öffne dann die neuere oder nimm sie auf.",
            ),
            Points(&[
                "Mache in beiden Aufnahmen dasselbe, geh zum Beispiel denselben Weg.",
                "Sie müssen nicht gleich lang sein, denn die Zeiten sind Durchschnitte.",
            ]),
        ],
    },
    Chapter {
        title: "Einem Programm live zusehen",
        blocks: &[
            Text(
                "Manche Programme können zeigen, was sie tun, während sie laufen. Das Programm \
                 muss dafür gebaut sein, siehe das Kapitel „Dein Programm messen“.",
            ),
            Show(&pictures::LIVE),
            Steps(&[
                "Klicke auf \"Live\". Timesaver wartet.",
                "Starte dein Programm. Es erscheint von selbst.",
                "Klicke oder ziehe, um etwas anzusehen. Das Programm läuft weiter.",
                "\"Folgen\" führt zurück zum Neuesten.",
                "\"Speichern…\" behält die Aufnahme in einer Datei, \"Live beenden\" beendet sie.",
            ]),
            Text(
                "Laufen mehrere Programme? Dann listet \"Programme\" sie auf, und ein Klick zeigt \
                 ein anderes. Alles bleibt auf diesem Computer.",
            ),
            Block::Try(Try::Live),
        ],
    },
    Chapter {
        title: "Nach einem Absturz",
        blocks: &[
            Text(
                "Ein Programm kann immer seine letzten 30 bis 60 Sekunden auf dem Datenträger \
                 behalten, auch wenn Timesaver zu ist. Stürzt es ab, siehst du, was es zuletzt tat.",
            ),
            Show(&pictures::CRASH),
            Steps(&[
                "Klicke auf \"Aufnahmen\". Du siehst, welches Programm abgestürzt ist, und wann.",
                "Klicke auf eine Zeile. Der Moment vor dem Absturz ist am rechten Rand; zoome dort \
                 heran.",
                "\"Speichern…\" behält sie für immer. \"Löschen…\" entfernt sie.",
            ]),
            Text(
                "Die neuesten 20 Abstürze bleiben, ältere verschwinden von selbst. Ist die Liste \
                 leer? Dann ist nichts abgestürzt, oder das Programm hat dieses Gedächtnis nicht \
                 eingeschaltet.",
            ),
            Block::Try(Try::Recordings),
        ],
    },
    Chapter {
        title: "Dein Programm messen",
        blocks: &[
            Text(
                "Dieses Kapitel ist für alle, die das Programm schreiben. Es muss sagen, was es \
                 tut: wo ein Stück Arbeit beginnt und wo es endet. Eine solche Notiz kostet \
                 weniger als eine zehntausendstel Millisekunde.",
            ),
            Title("Rust"),
            Code(
                "trace_client::set_program(\"Mein Spiel\", \"1.4\");\n\
                 trace_client::enable_crash_memory();\n\
                 let session = trace_client::Session::live()?;\n\
                 session.handle().register_thread(\"Main\");\n\
                 // in der Schleife:\n\
                 { trace_client::zone!(\"Physics\"); /* Arbeit */ }\n\
                 trace_client::frame_mark!();\n\
                 // am Ende:\n\
                 session.finish()?;",
            ),
            Title("C++"),
            Code(
                "timesaver::set_program(\"Mein Spiel\", \"1.4\");\n\
                 timesaver::enable_crash_memory();\n\
                 timesaver::start_live();\n\
                 timesaver::register_thread(\"Main\");\n\
                 // in der Schleife:\n\
                 { TS_ZONE(\"Physics\"); /* Arbeit */ }\n\
                 TS_FRAME();\n\
                 // am Ende:\n\
                 timesaver::finish();",
            ),
            Points(&[
                "Beende die Aufnahme immer am Ende. Sonst sieht es nach einem Absturz aus.",
                "C++ nimmt nur auf, wenn ENABLE_TIMESAVER gesetzt ist, siehe cpp/README.md.",
                "Melde jeden Thread einmal an, vor seiner Schleife.",
                "Gib deinen Nutzern einen Schalter für das Absturz-Gedächtnis.",
            ]),
            Text(
                "Die ganze Anleitung steht auf Englisch in den Dateien docs/GUIDE.md und \
                 cpp/README.md auf github.com/spoerkfabian-oss/Timesaver.",
            ),
        ],
    },
    Chapter {
        title: "Wörter",
        blocks: &[Table(&[
            (
                "Bild (Frame)",
                "Ein Bild eines Spiels. 60 pro Sekunde sehen flüssig aus.",
            ),
            (
                "Audioblock",
                "Ein kurzes Stück Ton. Kommt es zu spät, hörst du ein Knacken.",
            ),
            (
                "Zone",
                "Ein Stück Arbeit mit einem Namen. Das ist ein Balken.",
            ),
            (
                "Thread",
                "Ein Arbeiter im Programm. Mehrere arbeiten gleichzeitig.",
            ),
            (
                "Zähler",
                "Eine Zahl, die sich ändert, zum Beispiel der benutzte Speicher.",
            ),
            (
                "Eigene Zeit",
                "Die Zeit eines Balkens ohne die Balken darunter.",
            ),
            (
                "Typisch",
                "Die Hälfte aller Bilder ist schneller, die Hälfte langsamer.",
            ),
            (
                "Trace",
                "Eine Aufnahme in einer Datei. Ihr Name endet mit .trace.",
            ),
            ("ms", "Millisekunde. Eine Sekunde hat 1000 davon."),
            ("µs", "Mikrosekunde. Eine Millisekunde hat 1000 davon."),
            ("ns", "Nanosekunde. Eine Mikrosekunde hat 1000 davon."),
        ])],
    },
    Chapter {
        title: "Alle Tasten",
        blocks: &[Table(&[
            ("F1", "Dieses Buch"),
            ("Pos1", "Alles zeigen"),
            ("+ und −", "Zoomen"),
            ("Pfeiltasten", "Bewegen; hier: blättern"),
            ("M", "Eine Stelle markieren"),
            ("Strg + F", "Suchen"),
            (
                "Enter, Umschalt + Enter",
                "Nächster und voriger Treffer der Suche",
            ),
            (
                "Esc",
                "Den Balken loslassen, dann die gemessene Zeit; dieses Buch schließen",
            ),
            (
                "Umschalt + Klick auf eine Säule",
                "Dieses Bild mit dem gewählten vergleichen",
            ),
        ])],
    },
];
