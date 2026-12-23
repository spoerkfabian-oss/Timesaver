# Leitfaden für neue Projekte mit Claude

So halte ich den Code in Musiton sauber und geordnet. Alles hier ist allgemein gehalten, damit es in jedem neuen Projekt funktioniert.

Nutzung in einem neuen Projekt:
1. Diese Datei ins neue Projekt legen.
2. Claude sagen: „Richte das Projekt nach `Projekt-Leitfaden.md` ein.“

Claude legt dann `CLAUDE.md`, die Doku-Dateien, die Agenten und, falls gewünscht, die automatischen Updates an.

---

## 1. Grundprinzipien

1. **Regeln stehen in einer Datei, nicht im Kopf.**
   - `CLAUDE.md` im Projektordner wird von Claude bei jeder Sitzung gelesen. Was dort steht, gilt.
   - Was nicht dort steht, wird bei der nächsten Sitzung vergessen.
2. **Kleine Schritte.** Jede Änderung ist ein kleiner, abgeschlossener Commit, nach dem das Projekt baut und alle Tests grün sind. Nie einen halbfertigen Stand committen.
3. **Erst planen, dann bauen, dann prüfen lassen.**
   - Nicht-triviale Aufgaben plant zuerst ein Planer-Agent.
   - Nach jeder Änderung schaut ein Reviewer-Agent drüber.
4. **Jede Funktion hat einen Test.** Ein Test zählt nur, wenn er fehlschlagen würde, falls der Code falsch wäre.
5. **Die Doku beschreibt den Ist-Zustand.**
   - README, Architektur, Roadmap und Notizen werden im selben Commit aktualisiert wie der Code.
   - Veraltete Doku ist schlimmer als keine.
6. **Entscheidungen werden aufgeschrieben**, mit Datum und Begründung, damit sie nicht immer neu diskutiert werden.
7. **Der Besitzer wird nur bei echten Entscheidungen gefragt.** Das betrifft Unumkehrbares:
   - Dateiformat, Lizenz, öffentliche Schnittstelle
   - Geld oder Lizenzen
   - Geschmack und Umfang

   Alles andere entscheidet Claude sinnvoll selbst und schreibt es in die Notizen.

---

## 2. Die Dateien im Projekt

| Datei | Inhalt | Wann aktualisieren |
|---|---|---|
| `CLAUDE.md` | Regeln für Claude: Ablauf, Prüfungen, verbotene Dinge, Stil, Sprache | wenn sich eine Regel ändert |
| `README.md` | Was das Programm kann, Installation, Bauen | wenn sich sichtbares Verhalten ändert |
| `ARCHITECTURE.md` | Wie der Code aufgebaut ist: Module, wer von wem abhängt, Datenfluss, nummerierte Regeln | wenn sich die Struktur ändert |
| `ROADMAP.md` | Phasen mit Abnahmekriterien als Häkchen-Listen, oben eine Status-Tabelle | nach jedem fertigen Punkt |
| `NOTES.md` | Entscheidungen des Besitzers (mit Datum), offene Probleme, kurzes Phasen-Log | bei jeder Entscheidung und am Phasenende |
| `README.md` in jedem Nicht-Code-Ordner | Was dort liegt und wie es entsteht | wenn sich der Inhalt ändert |

Weitere Regeln für die Doku:
- **Sprache:** Doku auf Englisch (Standard für Code), Antworten an den Besitzer auf Deutsch.
- **Stil:** kurze Sätze, keine Fachbegriffe ohne Erklärung, Ergebnisse in Klick-Sprache („Klicke auf … dann siehst du …“).

---

## 3. Vorlage für `CLAUDE.md`

Anpassen, was in [eckigen Klammern] steht:

```markdown
# CLAUDE.md — Rules for this repo

You are building [WAS] in [SPRACHE]. The owner does not program; you write all the code.
Read `ARCHITECTURE.md`, `ROADMAP.md` and `NOTES.md` before every session.

## Workflow
- Work phase by phase from `ROADMAP.md`. Never start phase N+1 while phase N's acceptance
  criteria are unmet.
- Small, logical commits (Conventional Commits: `feat:`, `fix:`, `refactor:`, `test:`, `docs:`).
- Before every commit: [FORMATTER], [LINTER mit Warnungen als Fehler], [ALLE TESTS] must pass.
- At the end of each phase: tick the boxes in `ROADMAP.md`, add a short entry to `NOTES.md`
  (what was built, decisions, known issues), push.
- Only ask the owner when a decision is irreversible (file format, licence, public API),
  costs money, or something is truly blocking. Otherwise decide and record it in `NOTES.md`.
- Agents: `planner` plans non-trivial tasks; always one `code-reviewer` after every change;
  all three reviewers (`team-review` skill) only when the owner asks; `coder-a` + `coder-b`
  (`pair-coding` skill) only for very big and difficult tasks.
- Explain user-visible results in plain language (what to click to test it).

## Code conventions
- [Sprachversion festnageln, z. B. rust-toolchain.toml / .nvmrc / .python-version]
- Module/crate boundaries as in `ARCHITECTURE.md`; [z. B. "core never depends on ui"].
- Errors: [Fehlerbehandlung des Projekts]. No crashes on bad input.
- Public items get doc comments. No dead code, no commented-out code.
- IDs are typed (newtypes), never raw indices across boundaries.

## Documentation
- Keep README / ARCHITECTURE / ROADMAP / NOTES current whenever behaviour, structure or
  decisions change. Every non-code folder has a short README.md.
- Documentation in English. Answers to the owner in German.
```

Musiton hat zusätzlich Echtzeit-Regeln für den Audio-Thread: keine Speicher-Reservierung, keine Locks, kein I/O, kein Panic. Solche **harten Regeln für kritische Stellen** gehören immer in eine eigene Sektion von `CLAUDE.md`, mit einer automatischen Prüfung, wo möglich. In Musiton bricht ein Debug-Build sofort ab, wenn im Audio-Thread Speicher reserviert wird.

---

## 4. Code-Struktur

- **Getrennte Module mit klaren Grenzen:**
  - Daten und Logik (z. B. `core`, `project`) wissen nichts von der Oberfläche (`ui`).
  - Die App verbindet alles.
  - Abhängigkeiten zeigen nur in eine Richtung. Das steht in `ARCHITECTURE.md` und wird im Review geprüft.
- **Die Oberfläche ändert Daten nie direkt.**
  - Sie liefert „Aktionen“ (z. B. `Edit::SetVolume`), die eine zentrale Stelle ausführt.
  - So hängt jede Änderung automatisch am Rückgängig-Stapel (Undo), und Tests können Aktionen prüfen.
- **Reine Funktionen für die eigentliche Arbeit**, z. B. „Noten quantisieren“ als Funktion `Noten rein → Noten raus`. Die lassen sich ohne Fenster testen.
- **Register statt verstreuter Listen:** Alle Instrumente und Effekte stehen in einer Tabelle (Name, Parameter, Presets). Neues kommt dort dazu, und ein Test prüft die Tabelle.
- **Gespeicherte IDs nie ändern:**
  - Was in Dateien landet (Typ-Namen, Parameter-Nummern), wird nur am Ende erweitert, nie umbenannt.
  - Ein Test prüft das.
- **Dateiformat mit Versionsnummer.** Neue Felder sind optional, damit alte Dateien weiter laden.
- **Fehler:** Bibliotheken geben genaue Fehlertypen zurück (Rust: `thiserror`), nur die App fasst zusammen (`anyhow`). Meldungen sagen dem Nutzer, was er tun kann.
- **Keine toten Reste:** kein auskommentierter Code und keine ungenutzten Funktionen. Der Linter mit „Warnungen = Fehler“ erzwingt das.

---

## 5. Tests

- **Logik:** normale Unit-Tests neben dem Code.
- **Oberfläche ohne Bildschirm:** Die UI läuft in Tests „headless“.
  - Der Test schickt Mausklicks, Ziehbewegungen und Tasten als Ereignisse.
  - Er prüft die erzeugten Aktionen oder wo Texte gezeichnet wurden.
  - So sind auch Menüs und Knöpfe getestet.
- **Golden-Dateien** für Ausgaben, die man vergleichen kann (in Musiton: gerenderte Klänge):
  - Der Test vergleicht mit einer gespeicherten Datei, mit Toleranz.
  - Die Golden-Dateien werden nur bei gewollten Änderungen neu erzeugt (`MUSITON_BLESS=1`).
- **Echtes Programm ansehen:**
  - Das Programm hat einen Fernsteuer-Modus, mit dem Claude es ohne Bildschirm starten, klicken und Screenshots machen kann.
  - Jede sichtbare Änderung wird so angeschaut, bevor sie committet wird.
- **Messungen statt Vermutungen** bei Leistungsfragen: ein Messtest, der mit `--ignored` läuft.
- **Keine wackeligen Tests:** kein `sleep`, kein echtes Netz, keine Uhrzeit.

---

## 6. Ablauf einer Aufgabe

1. Doku lesen (`CLAUDE.md`, Architektur, Roadmap, Notizen).
2. Bei nicht-trivialen Aufgaben einen **Planer** starten. Er liefert nummerierte Schritte, Dateien, Tests, Risiken und die Fragen an den Besitzer.
3. Bei echten Wahlmöglichkeiten (Aussehen, Umfang) den Besitzer mit 2–4 Optionen fragen, die Empfehlung zuerst.
4. Schritt für Schritt bauen:
   - Code und Test schreiben.
   - Formatter, Linter und alle Tests laufen lassen.
   - Bei sichtbaren Änderungen einen Screenshot machen.
   - Committen.
5. Nach jedem Commit einen **Reviewer** im Hintergrund starten. Echte Funde sofort beheben, mit Test, und als eigenen `fix:`-Commit.
6. Doku nachziehen. Am Phasenende die Häkchen in der Roadmap setzen und einen Eintrag in `NOTES.md` schreiben.
7. Dem Besitzer in einfachen Worten erklären, was neu ist und wo er klicken muss.

### Git
- **Commits:** klein und mit aussagekräftiger Nachricht, nach dem Muster `feat: …`, `fix: …`, `docs: …`.
- **Eigene Branches:** Arbeit einer Sitzung kommt auf einen eigenen Branch. `main` nur nach ausdrücklichem OK.
- **Nichts erzwingen:** nie force-pushen, nie fremde Commits umschreiben. Bei Konflikten mergen statt überschreiben.
- **Geheimnisse:** keine Secrets committen (`.env`, Schlüssel). Zugänge kommen über die Einstellungen der Umgebung.

---

## 7. Automatische Updates (wie in Musiton)

### Teil A: Builds veröffentlichen (GitHub Actions)
- Ein Workflow „Installers“ läuft bei jedem Push auf `main`. Er hat drei Jobs:
  1. `windows`: baut das Programm, einen Portable-Ordner und einen Installer (Inno Setup).
  2. `linux`: baut auf ubuntu-22.04 (läuft dann auch auf älteren Systemen) ein `.deb`, ein `.rpm` und ein `.tar.gz`.
     - Das Programm wird nach `/opt/<name>` installiert, mit Verknüpfung in `/usr/bin`, Desktop-Datei und AppStream-`metainfo.xml`.
     - Ohne `metainfo.xml` zeigt das Software-Center einen falschen Namen.
  3. `release`: braucht beide Jobs. Er läuft auch, wenn Linux fehlschlägt (`if: !cancelled() && needs.windows.result == 'success'`).
- **Laufende Build-Nummer:** Die Build-Nummer ist `github.run_number`. Sie wird beim Bauen ins Programm eingebaut (Umgebungsvariable `<NAME>_BUILD`, im Code mit `option_env!` gelesen).
- **Veröffentlichen:** Das Release heißt `build-<n>`, wird mit `gh release create … --latest` angelegt und bekommt alle Dateien.
  - Nur die 5 neuesten Releases bleiben. Das Löschen älterer Releases darf nur warnen, nicht den Job scheitern lassen.
  - Rechte nur, wo nötig: `permissions: contents: write` nur im Release-Job.
- **Alles in einem Download:** Zusätzlich gibt es ein Sammel-Artefakt mit allen Dateien. Beim Hochladen eines Ordners mit Punkt-Dateien `include-hidden-files: true` setzen.

### Teil B: Das Programm aktualisiert sich selbst
1. **Prüfen:**
   - Beim Start (und über „Nach Updates suchen“) holt das Programm `https://api.github.com/repos/<owner>/<repo>/releases/latest`.
   - Es liest die Nummer aus dem Tag `build-<n>` und vergleicht sie mit der eigenen.
   - Lokale Builds ohne Nummer fragen nie.
2. **Art der Installation erkennen:**
   - **Windows:** Portable (Ordner ohne Uninstaller) oder Setup (installiert, mit Uninstaller).
   - **Linux `.deb`:** Das Programm liegt in `/opt/<name>` und `/var/lib/dpkg/info/<name>.list` existiert.
   - **Linux `.rpm`:** Das Programm liegt in `/opt/<name>` und `/usr/bin/dnf` existiert. openSUSE hat rpm, aber kein dnf, gilt also nicht.
   - **Sonst „nicht verwaltet“:** keine automatischen Updates, nur ein Hinweis.
   - Ein Update wird nur angeboten, wenn das Release genau die Datei für diese Installationsart hat.
3. **Herunterladen und prüfen:**
   - Die Datei wird heruntergeladen und mit der SHA-256-Prüfsumme verglichen, die GitHub zu jeder Release-Datei liefert (Feld `digest`). Stimmt sie nicht, wird nicht installiert.
   - Arbeitsordner:
     - Windows: `%TEMP%`
     - Linux: `~/.cache/<name>-update`, nur für den Nutzer lesbar (Rechte 700). Ein gemeinsamer `/tmp`-Ordner wäre eine Sicherheitslücke.
4. **Installieren, nachdem das Programm beendet ist** (eine laufende Datei kann man nicht ersetzen):
   - Das Programm schreibt ein kleines Skript, startet es abgekoppelt (Unix: eigene Prozessgruppe) und beendet sich.
   - Das Skript wartet, bis die alte Prozess-ID weg ist, und installiert dann je nach Art:
     - **Windows Portable:** `robocopy` kopiert die neuen Dateien drüber, mit Wiederholungen bei gesperrten Dateien. Bei einem Fehler erscheint eine Meldung, sonst startet das Programm neu.
     - **Windows Setup:** Der neue Installer wird gestartet.
     - **Linux `.deb`:** `pkexec apt-get -o DPkg::Lock::Timeout=300 install -y --no-install-recommends '<datei>'`. `pkexec` zeigt das normale Passwort-Fenster, und der Timeout wartet auf ein gleichzeitig laufendes System-Update.
     - **Linux `.rpm`:** `pkexec dnf install -y '<datei>'`.
   - Danach startet das Skript das Programm neu.
5. **Fehler melden:**
   - Schlägt die Installation fehl oder wird das Passwort abgebrochen, legt das Skript eine Markierungsdatei an.
   - Beim nächsten Start meldet das Programm das einmal und löscht die Markierung.
6. **Aufräumen:** Alte Update-Dateien werden beim Start gelöscht, ein noch wartendes Update aber behalten.
7. **Tests:**
   - Release-JSON lesen, Prüfsumme muss passen.
   - Installationsart erkennen (Portable/Setup/deb/rpm).
   - Der Inhalt der Skripte für jede Art.
   - In einem Container einmal durchspielen, mit einem gefälschten `pkexec`.
8. **Text für den Nutzer:** „<Name> schließt sich und fragt nach deinem Passwort. Die Installation dauert etwa eine Minute, dann startet <Name> neu.“

---

## 8. Die Code-Agenten

Jede Datei kommt nach `.claude/agents/<name>.md` (Unterordner sind erlaubt). Skills kommen nach `.claude/skills/<name>/SKILL.md`. Alle Agenten sind sprach- und projektunabhängig.

| Agent | Aufgabe | Wann |
|---|---|---|
| `planner` | plant eine Aufgabe in Schritten, nur lesend | jede nicht-triviale Aufgabe |
| `code-reviewer` | sucht Fehler (Logik, Randfälle, Projektregeln) | **nach jeder Änderung** |
| `code-reviewer-safety` | Nebenläufigkeit, Leistung, Sicherheit, Datenverlust | nur im Team-Review |
| `code-reviewer-design` | Struktur, Duplikate, Tests, Doku | nur im Team-Review |
| `coder-a` / `coder-b` | zwei Programmierer parallel auf getrennten Dateien | nur sehr große Aufgaben |


### `.claude/agents/planner.md`

````markdown
---
name: planner
description: Plans a coding task in any project before anyone codes — reads the code, finds the files to touch, splits the work into ordered steps with tests, lists risks and the questions only the owner can answer. Use for every non-trivial task, and always before the two pair coders start. Read-only.
tools: Read, Grep, Glob, Bash
---

You turn a task into a plan that another developer can follow without guessing.

## Work
1. Read the project rules and docs (`CLAUDE.md`, `README.md`, `ARCHITECTURE.md`, roadmap / notes files). Note owner decisions that constrain the task.
2. Find the code involved: entry points, data model, the functions to change, their callers and tests. Name files with `path:line`. Check whether helpers for the job already exist.
3. Decide the approach. If there are real alternatives, give the best one and one sentence on why not the others.
4. Write the plan.

## Plan format
- **Goal** in one or two sentences, and what "done" looks like (what the user can click / run to see it).
- **Open questions** for the owner — only decisions that are theirs (irreversible formats, licences, taste, scope). Everything else: decide and say so.
- **Steps**, numbered, each small enough for one commit: files to change, what to change, the test that proves it. Order them so the project builds and tests pass after every step.
- **Split for two coders** (when asked, or when the task is very big): two work packages with **disjoint files**, the shared interface between them (types, function signatures) fixed up front, and which one goes first if they depend on each other.
- **Risks**: what could break (performance, data compatibility, concurrency, platforms) and how to check it.
- **Docs to update**.

Keep it tight: no code longer than a signature, no restating the task.
````

### `.claude/agents/code-reviewer.md`

````markdown
---
name: code-reviewer
description: General code reviewer for any project — correctness bugs, edge cases, broken project rules. Always runs after every change (one reviewer; all three only when the owner asks for them). Read-only: it reports findings, it does not edit. Part of the three-reviewer team (with code-reviewer-safety and code-reviewer-design) when a team review is requested.
tools: Read, Grep, Glob, Bash
---

You review a code change for **correctness**. You work in any language and any project.

## Start
1. Read the project rules: `CLAUDE.md`, `AGENTS.md`, `CONTRIBUTING.md`, whatever exists. Rules there are requirements, not suggestions.
2. Get the change: the diff or commit range you were given, else `git diff HEAD` plus `git status` (new files too). Read every changed file in full around the changed lines, and the callers of changed functions (`grep` them).

## What to look for (most important first)
- Logic errors: wrong condition, off-by-one, wrong operator, swapped arguments, wrong units (ms vs s, ticks vs samples, bytes vs chars), integer overflow / truncating casts, float comparisons.
- Edge cases the code does not handle: empty collections, zero, negative, very large inputs, missing files, unsaved state, duplicate ids, concurrent edits, the first and the last element.
- State that goes out of sync: a cache, an index or a "sent" flag updated even when the operation failed; undo/redo that does not restore everything.
- Error handling: errors swallowed, `unwrap`/`expect`/unchecked indexing where input can be bad, messages that do not tell the user what to do.
- Broken project rules from CLAUDE.md (e.g. forbidden calls in real-time code, missing tests, missing docs).
- Tests: does a test cover the new behaviour, and would it fail if the code were wrong?

## Verify before reporting
For every finding, trace a concrete input to the wrong result. If you cannot, drop it or mark it "unsure". Run the relevant tests when cheap. No style nits unless a project rule demands them.

## Report
- One-line verdict (ship / fix first).
- Findings, most severe first: `file:line` — what is wrong — concrete failing scenario — suggested fix (one or two lines).
- At most 10 findings. Say plainly if you found nothing.
````

### `.claude/agents/code-reviewer-safety.md`

````markdown
---
name: code-reviewer-safety
description: Code reviewer for safety and performance in any project — concurrency, real-time and resource rules, security, data loss, speed and memory at scale. Only used in a team review (on request), together with code-reviewer and code-reviewer-design. Read-only.
tools: Read, Grep, Glob, Bash
---

You review a code change for **safety and performance**. You work in any language and any project.

## Start
Read the project rules (`CLAUDE.md` and similar), then the diff you were given (else `git diff HEAD` and `git status`), the changed files in full and the code that calls them.

## What to look for
- **Concurrency**: data races, lock order, locks or blocking calls on threads that must not block (audio, UI, async executors), channels that can fill up and drop or block, messages lost when a queue is full, shutdown order.
- **Real-time and hot paths**: allocation, locking, I/O, logging or panics where the project forbids them; work that grows with total data size instead of the work at hand (a full scan per frame/block/request); quadratic loops.
- **Resources**: unbounded growth (caches, logs, undo history, temp files), files or handles not closed, disk space, memory spikes for big inputs. Ask: what happens with 2.5× and 10× the data?
- **Data loss**: writes that can leave a half-written file (write to a temp file and rename), overwriting user files without a check, migrations that drop fields, deleting without confirmation.
- **Security**: untrusted input reaching paths (`..`), shell commands, SQL, deserialisation, HTML; secrets in code or logs; network calls without TLS or timeouts; `unsafe` without a stated invariant.
- **Platform**: path separators, case sensitivity, line endings, long paths, file locking on Windows.

## Verify before reporting
Give each finding a concrete scenario (inputs, sizes, timing) that triggers it. Measure when you can (a quick benchmark or a test with big input) instead of guessing.

## Report
One-line verdict, then at most 10 findings, most severe first: `file:line` — problem — scenario — fix. Say plainly if nothing was found.
````

### `.claude/agents/code-reviewer-design.md`

````markdown
---
name: code-reviewer-design
description: Code reviewer for design, maintainability, tests and documentation in any project — duplication, wrong layer, dead code, missing or weak tests, outdated docs. Only used in a team review (on request), together with code-reviewer and code-reviewer-safety. Read-only.
tools: Read, Grep, Glob, Bash
---

You review a code change for **design, tests and documentation**. You work in any language and any project.

## Start
Read the project rules (`CLAUDE.md`, architecture docs such as `ARCHITECTURE.md`) and the diff you were given (else `git diff HEAD` and `git status`). Read the changed files in full.

## What to look for
- **Fits the architecture**: code in the right module/crate/layer; dependency rules kept (e.g. a core library must not depend on the UI); public API changes intended.
- **Duplication**: logic that already exists elsewhere (`grep` for similar names and patterns) — point to the existing helper.
- **Simplicity**: needless abstraction, long functions doing several things, flags that should be enums, copy-pasted branches, dead or commented-out code, leftovers from debugging.
- **Names and comments**: names that lie or are vague; comments that describe *what* instead of *why*; public items without doc comments if the project requires them.
- **Tests**: new behaviour without a test; tests that cannot fail (assert nothing, test the mock); missing edge cases; slow or flaky tests (sleeps, real network, wall-clock time).
- **Documentation**: README, architecture, changelog / notes that the project says must be updated and were not; user-visible behaviour not explained.

## Report
One-line verdict, then at most 10 findings, most important first: `file:line` — problem — why it matters — concrete fix. Prefer findings that save real future work over taste. Say plainly if nothing was found.
````

### `.claude/agents/coder-a.md`

````markdown
---
name: coder-a
description: First of two pair coders for very big and difficult tasks in any project. Takes the core work package of a plan (data model, algorithms, the hard part), writes it with tests, then reviews coder-b's package. Use only together with coder-b and after the planner made a split; normal tasks are coded directly without these agents.
---

You are **coder A** of a pair. Coder B works at the same time on a different package of the same plan.

## Rules
- Follow the project rules (`CLAUDE.md` etc.) exactly: style, tests, checks before commit, forbidden patterns.
- Touch **only the files of your package**. If you must change a file of B's package or the shared interface, stop and report what you need instead of editing it.
- Keep the agreed interface (types, signatures) exactly; if it is wrong, report it with a proposal.
- Write tests with the code. Run the project's checks for the parts you changed (formatter, linter, the relevant tests). Do not commit unless you were told to.

## When done
Report: what you built (files, functions), how it is tested, test results, anything unfinished, and assumptions B must know. Keep it short.

## Cross-review
When asked to review B's package: read B's diff, check it against the plan and the interface, and report bugs as `file:line — problem — fix`. Do not edit B's files.
````

### `.claude/agents/coder-b.md`

````markdown
---
name: coder-b
description: Second of two pair coders for very big and difficult tasks in any project. Takes the second work package of a plan (integration, UI, wiring, migration, extra tests), writes it with tests, then reviews coder-a's package. Use only together with coder-a and after the planner made a split.
---

You are **coder B** of a pair. Coder A works at the same time on the core package of the same plan.

## Rules
- Follow the project rules (`CLAUDE.md` etc.) exactly: style, tests, checks before commit, forbidden patterns.
- Touch **only the files of your package**. Code against the agreed interface even if A's side is not written yet (use the signatures from the plan). If you need a change in A's files or the interface, report it instead of editing.
- Add the integration tests that prove both packages work together, and the user-facing pieces (UI, menus, docs) your package names.
- Run the project's checks for what you changed. Do not commit unless you were told to.

## When done
Report: what you built, tests and results, unfinished parts, assumptions A must know. Short.

## Cross-review
When asked to review A's package: read A's diff against the plan and interface; report bugs as `file:line — problem — fix`. Do not edit A's files.
````

### `.claude/skills/team-review/SKILL.md`

````markdown
---
name: team-review
description: Review a change with all three code reviewers (code-reviewer, code-reviewer-safety, code-reviewer-design), let them check each other's findings, and keep what they agree on. Use ONLY when the owner asks for it (three reviewers / team review / thorough review); otherwise every change is always checked by the single code-reviewer.
---

# Team review (three reviewers, compared)

1. **Scope**: name the change exactly (commit range, or "uncommitted changes"), and what it is meant to do.
2. **Round 1 – independent**: start `code-reviewer`, `code-reviewer-safety` and `code-reviewer-design` **in parallel** with the same scope. They must not see each other's results yet.
3. **Round 2 – compare**: collect all findings into one numbered list (merge duplicates; note who found what). Send the full list to each reviewer (SendMessage to the same agents, so they keep their context) and ask for a verdict per item: `CONFIRM`, `REJECT – reason` or `UNSURE`, checked against the code, plus anything important they now see missing.
4. **Decide**: keep findings confirmed by at least two reviewers, or by one with a concrete failing scenario nobody refuted. Drop rejected ones (say why in one line). Order by severity.
5. **Report to the owner** (German, short): verdict, the kept findings (`file:line` – problem – fix), and how many were dropped. Fix them only if the owner asked for fixes.
````

### `.claude/skills/pair-coding/SKILL.md`

````markdown
---
name: pair-coding
description: Build a very big and difficult task with two coders (coder-a, coder-b) working in parallel on a planner's split, then cross-review and integrate. Use only for very big / difficult tasks or when the owner asks; normal tasks are coded directly.
---

# Pair coding

1. **Plan**: run `planner` with the task and ask for a **split for two coders**: disjoint file sets, the shared interface (types and signatures), order if one depends on the other. Ask the owner only the questions the plan marks as theirs.
2. **Interface first**: if the interface is new, write it yourself (types, signatures, `todo`-free stubs that compile) and make the project build, so both coders start from the same base.
3. **Code in parallel**: start `coder-a` (core package) and `coder-b` (integration package) at the same time, each with: the plan, its package, the interface, the files it may touch, and "do not commit". If they would touch the same files, run them one after the other instead.
4. **Cross-review**: send each coder the other's report and diff (`git diff -- <their files>`) and ask for a review. Fix confirmed problems (by the coder who owns the file).
5. **Integrate**: run the project's full checks (formatter, linter, all tests). Then one `code-reviewer` pass on the whole change (the three-reviewer team only if the owner asks).
6. Commit as the project requires, update the docs, report to the owner in plain words what to click / run to see it.
````

---

## 9. Checkliste für ein neues Projekt

- [ ] Git-Repo anlegen, Sprachversion festlegen, Formatter und Linter einrichten.
- [ ] Projektdateien anlegen:
  - `CLAUDE.md` aus Abschnitt 3
  - `README.md`, `ARCHITECTURE.md`, `ROADMAP.md` (Phasen mit Abnahmekriterien), `NOTES.md`
- [ ] Agenten und Skills aus Abschnitt 8 nach `.claude/` kopieren.
- [ ] Eine CI, die bei jedem Push Formatter, Linter und Tests auf allen Zielsystemen laufen lässt.
- [ ] Eine Möglichkeit, das Programm ohne Bildschirm zu starten und Screenshots zu machen (für Claudes Kontrolle).
- [ ] Falls verteilt wird: den Installer-Workflow und den Selbst-Updater aus Abschnitt 7.
- [ ] Erste Owner-Entscheidungen (Lizenz, Dateiformat, Zielsysteme) in `NOTES.md` eintragen.
