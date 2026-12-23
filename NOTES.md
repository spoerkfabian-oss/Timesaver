# Notes

## Owner decisions
| Date | Decision |
|---|---|
| 2026-12-23 | Rust desktop profiler inspired by Tracy, for real-time programs (Ungine in C++, Musiton in Rust). |
| 2026-12-23 | Target systems: Windows 10/11 first, Linux too. |
| 2026-12-23 | File format: own versioned binary format, extension `.trace`; new fields are optional. |
| 2026-12-23 | Crates: `trace-format`, `trace-client`, `trace-core`, `trace-app` (`eframe`/`egui`). |

## Waiting for the owner
- **Final name.** Working title is "Timesaver", the name of the repository. Needed before phase 5,
  because installers and update folders use it.
- **Licence.** None chosen, so all rights are reserved. All crates have `publish = false`. Needed
  before anyone else gets the code or the C++ header.

## Technical decisions
- 2026-12-23: Rust is pinned to 1.97.0. It is new enough for current `eframe` (needs 1.95).
- 2026-12-23: CI runs on Windows and Linux, because Windows is the first target.
- 2026-12-23: File format 1 is described in `docs/FORMAT.md` and frozen by `v1.trace`. Own simple
  layout instead of a serialisation library, so that a C++ header can write it. Each chunk is
  compressed on its own, so a crash loses little.
- 2026-12-23: The colour belongs to the name, not to each zone. That costs nothing while recording.
- 2026-12-23: `allocation-counter` (test only) counts allocations per thread, so `unsafe` stays
  limited to the ring buffer module.
- 2026-12-23: There is no global recorder. Programs keep the `Session` and pass its `Handle` on.
- 2026-12-23: Measured in the cloud container (release build): about 70 ns per recorded zone; a
  trace with 1.8 million zones loads in 0.1 s. Repeat with the `speed` tests.
- 2026-12-23: Traces above 50 million events are refused, to protect the memory of the computer.

## Known issues
- If the measured program crashes, up to the last 0.25 seconds are missing in the trace.
- A trace with millions of different frame series (only possible in a made-up file) loads slowly.

## Phase log
- **Phase 0** (2026-12-23): project setup, rules, agents, CI.
- **Phase 1** (2026-12-23): file format, recording library, data model, statistics, demo generator
  and the commands `demo` and `stats`. Every part was reviewed and the findings fixed. The ring
  buffer also passed Miri (checks for memory errors) by hand. No window yet.
