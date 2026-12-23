# Roadmap

| Phase | Content | Status |
|---|---|---|
| 0 | Project setup | done |
| 1 | Foundation, format and demo generator | in progress |
| 2 | Interactive timeline viewer | open |
| 3 | Analysis and flame graph | open |
| 4 | Live connection and C++ header | open |
| 5 | Installers and automatic updates | open |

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
- [ ] A command creates a demo trace and prints its statistics, so the owner can try it

## Phase 2 – Interactive timeline viewer
- [ ] Window with a "Load demo" button that shows data at once; open a `.trace` file
- [ ] Timeline with all threads; zoom and pan at 60 FPS with 100,000 zones (measured)
- [ ] Coloured bars; tooltip with name, duration in µs/ms and share of the frame
- [ ] Click pins a zone and shows its details
- [ ] All UI changes go through the `Action` enum; headless UI tests cover them
- [ ] `--remote-control` mode with screenshots, usable without a screen

## Phase 3 – Analysis and flame graph
- [ ] Frame-time bar chart at the top, spikes in red; a click jumps to the frame
- [ ] Flame graph for the selected frame or the whole trace
- [ ] "Top 10 time consumers" for the selected frame or the whole trace
- [ ] Compare two frames side by side

## Phase 4 – Live connection and C++ header
- [ ] Live view of a running Rust program over `127.0.0.1`
- [ ] Losing the connection never disturbs the measured program or the viewer
- [ ] `trace_client.hpp`: single C++ header with the same real-time rules, plus a small example
- [ ] A test proves that C++ and Rust produce the same format

## Phase 5 – Installers and automatic updates
As in `Projekt-Leitfaden.md`, section 7.
- [ ] Workflow "Installers": Windows setup (Inno Setup) and portable; Linux `.deb`, `.rpm`, `.tar.gz`
- [ ] Running build number (`build-<n>`), five newest releases are kept
- [ ] Self-updater with SHA-256 check and safe work folder
- [ ] Failed updates are reported once at the next start
- [ ] Update played through once in a container with a fake `pkexec`
