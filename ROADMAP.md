# Roadmap

| Phase | Content | Status |
|---|---|---|
| 0 | Project setup | done |
| 1 | Foundation, format and demo generator | done |
| 2 | Interactive timeline viewer | done |
| 3 | Analysis and flame graph | done |
| 4 | Live connection and C++ header | done |
| 5 | Installers and automatic updates | done |
| 6 | Finding and comparing | open |

A phase starts only when every box of the phase before it is ticked.

## Phase 0 – Project setup
- [x] Pinned Rust version, Cargo workspace, project docs, agents and skills
- [x] CI runs formatter, linter and tests on Windows and Linux on every push

## Phase 1 – Foundation, format and demo generator
- [x] `trace-format`: typed ids, events, versioned header; write and read give the same data back
- [x] Damaged, cut-off or too-new files give a clear error, never a crash
- [x] A stored sample file is read by a test, so later versions keep loading old traces
- [x] `trace-client`: zones, frame marks and counters go through one lock-free ring buffer per thread
- [x] A test proves that the hot path does not allocate
- [x] A full buffer drops and counts events; it never waits
- [x] A background thread compresses the events and writes the `.trace` file
- [x] `trace-core`: loads a trace into threads, nested zones, frames and counters
- [x] Frame statistics (min, max, average, p50/p95/p99), top time consumers, comparison of two frames
- [x] Demo generator: render, physics and audio threads with deliberate spikes; same seed, same data
- [x] A command creates a demo trace and prints its statistics, so the owner can try it

## Phase 2 – Interactive timeline viewer
- [x] Window with a "Load demo" button that shows data at once; open a `.trace` file
- [x] Timeline with all threads; zoom and pan at 60 FPS with 100,000 zones (measured)
- [x] Coloured bars; tooltip with name, duration in µs/ms and share of the frame
- [x] Click pins a zone and shows its details
- [x] All UI changes go through the `Action` enum; headless UI tests cover them
- [x] `--remote-control` mode with screenshots, usable without a screen

## Phase 3 – Analysis and flame graph
- [x] Frame-time bar chart at the top, spikes in red; a click jumps to the frame
- [x] Flame graph for the selected frame or the whole trace
- [x] "Top 10 time consumers" for the selected frame or the whole trace
- [x] Compare two frames side by side

## Phase 4 – Live connection and C++ header
- [x] Live view on the command line (`trace-app live`) of a running program over `127.0.0.1`
- [x] Live view in the window ("Live" button)
- [x] Losing the connection never disturbs the measured program or the viewer
- [x] `trace_client.hpp`: single C++ header with the same real-time rules, plus a small example
- [x] A test proves that C++ and Rust produce the same format

## Phase 5 – Installers and automatic updates
As in `Projekt-Leitfaden.md`, section 7.
- [x] Workflow "Installers": Windows setup (cargo-packager) and portable; Linux `.deb`, `.rpm`, `.tar.gz`
- [x] Running build number (`build-<n>`), five newest releases are kept
- [x] Self-updater with SHA-256 check and safe work folder
- [x] Failed updates are reported once at the next start
- [x] Update played through once in a container with a fake `pkexec`

## Phase 6 – Finding and comparing
Chosen by the owner on 2026-12-24. Each point is a pull request of its own.
- [x] Search: highlight all zones with a name and jump from one to the next
- [x] Compare two recordings: what became faster or slower
- [x] Measure a stretch of time chosen with the mouse, also in "Top 10" and "Flame graph"
- [x] Live view: a limit for frames, with a clickable list of all that were too long

## Phase 7 – Every program, always
Chosen by the owner on 2026-12-24. Each point is a pull request of its own.
- [x] Several programs at once, each recorded by itself, with name and build, and a list to choose from
- [x] Crash memory: a program keeps its last 30 seconds and saves them after a crash or on demand, also without
      the viewer. Measure memory and time first (Rust)
- [x] The same for C++, for Ungine

## Phase 8 – Wishes
Chosen by the owner on 2026-12-26.
- [x] Markers: name places in a recording, see them on the timeline and in a list, keep the list as a file
- [x] Window buttons like in Musiton
- [x] A page to learn from, built like a small book, with everything important
- [x] A window with settings that are kept: size of everything, time in the live view, height of the pages, updates at
      the start, limits for frames
- [x] The height of the bars in the timeline is a setting
- [x] A light look, or on Windows the same as the system
- [x] Measuring in the background, with a short text to evaluate
- [x] Short recordings of the worst stutters; the window starts the measuring
- [x] Timesaver measures itself, if switched on
- [x] Programs that are opened directly are measured too
- [x] Reports about stutters and crashes, on this computer and in a private repository
- [x] A report after a crash says what the program was doing, and Timesaver records its own slow work
- [x] "Live" never gets full, and the measuring in the background goes on beside it
- [x] A selected frame says why it took so long
- [x] The window and its book also in German ("Settings", "Language")
