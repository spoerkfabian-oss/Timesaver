# Notes

## Owner decisions
| Date | Decision |
|---|---|
| 2026-12-23 | Rust desktop profiler inspired by Tracy, for real-time programs (Ungine in C++, Musiton in Rust). |
| 2026-12-23 | Target systems: Windows 10/11 first, Linux too. |
| 2026-12-23 | File format: own versioned binary format, extension `.trace`; new fields are optional. |
| 2026-12-23 | The live view belongs into the window too, not only on the command line. |
| 2026-12-23 | Crates: `trace-format`, `trace-client`, `trace-core`, `trace-app` (`eframe`/`egui`). |
| 2026-12-23 | Name: "Timesaver". The repository is public, so updates need no login. |
| 2026-12-23 | Licence: MIT or Apache-2.0, as the user prefers. Crates keep `publish = false` for now. |
| 2026-12-23 | The Windows setup is made with cargo-packager, not Inno Setup, because the Creative Hub knows it from Musiton. |
| 2026-12-26 | Markers with name, colour and duration, saved as a list (idea from FilmCraft). |
| 2026-12-23 | No paid certificate for now, so Windows warns at the first installation. |

## Technical decisions
- 2026-12-23: The window program is called `timesaver`; the Creative Hub looks for that name and for
  `build.txt` next to it. File names of the releases must not change either.
- 2026-12-23: Every push to `main` that passes the checks is published as an update.
- 2026-12-23: The updater installs nothing without a SHA-256 from GitHub. Downloads go to a folder that
  only the user can write to. Portable archives are unpacked by the script, so no zip library is needed.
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
- 2026-12-23: The window uses `eframe` with OpenGL (`glow`): smaller than `wgpu`, and it can be tried
  on a virtual display.
- 2026-12-23: Two executables, because Windows decides per file whether a console opens.
- 2026-12-23: Remote control uses standard input and output instead of a network port, so nothing
  else on the computer can connect. Screenshots come from an own small drawing routine that needs no
  graphics driver.
- 2026-12-23: Measured (release build, 1920×1080, cloud container, without the graphics card): moving
  and zooming with 104,930 zones takes 0.9 ms per picture, 99 % below 4 ms. With 1.8 million
  zones 1.1 ms and 13 ms. 60 pictures per second allow 16 ms. Repeat with the `speed` tests.
- 2026-12-23: Live data goes over TCP on `127.0.0.1` only, port 47800. The viewer listens and the
  program connects, so a program without a viewer only tries once a second. Each connection is a
  whole trace, so it can be saved as a normal file.
- 2026-12-23: The C++ client is one header without dependencies (C++17). It is off unless
  `ENABLE_TIMESAVER` is defined.
- 2026-12-23: One spike rule everywhere: longer than 1.5 × the median (`frames::is_spike`). The
  window takes the median of the whole trace, the live view that of the current second.
- 2026-12-23: The live view in the window makes a complete new `Trace` up to four times per second
  instead of changing the shown one. That keeps one way of drawing. Long recordings are refreshed
  less often, so that this never takes more than a fifth of the time.
- 2026-12-23: A trace begins with its first event, not at time 0 (`Trace::start`). A viewer may connect
  to a program that has run for hours.

- 2026-12-23: The C++ session is never destroyed at program exit; only `finish` ends it. A destructor
  that runs at exit would end the program with an error, because the background thread still runs.
- 2026-12-23: C++ audio callbacks use `prepare_thread` + `ThreadScope`. The buffer of a token is never
  freed (65,536 events of 32 bytes: 2 MB per token and session), so no callback can ever touch freed memory.
- 2026-12-24: In Rust, `enter` takes `&mut` of the token, so two threads in one token do not compile. No
  `unsafe` was needed. The check for a token costs a zone on an unregistered thread 2-3 ns.
- 2026-12-24: The window keeps a live recording as compressed chunks in memory, not in a temporary file. About
  an hour of 16 threads was 38 MB, and a snapshot of it took 2.6 ms.
- 2026-12-24: The look follows Musiton, as the owner wants for all programs: flat, square, dark, font Inter. All
  colours of the window are in `ui/look.rs`. Only a dark version, because nobody has asked for a light one.
- 2026-12-24: The search finds zones by name, on another thread, one search at a time. The text stays when another
  trace is opened. A jump keeps the zoom, unless the hit would be narrower than 60 pixels or would not fit.
- 2026-12-24: "Before/After" compares averages: per frame of the thread's own series, else of the main series,
  else per second. If a thread has other frames in the two recordings, both sides use seconds.
  Threads with the same name count as one. Work before the first and after the last frame does not count.
  Changes below 2 % are grey.
- 2026-12-24: Marked time takes the place of a selected frame, so there is only one answer to what "Top 10" and
  "Flame graph" show. It is analysed when the button is released, not while dragging.
- 2026-12-24: A limit belongs to the name of the frames, so it stays for the next recording until the window closes.
  A frame lasts until the next one begins. So for audio the limit shows blocks that came late, not how long the
  calculation took. The live list follows its end to show the newest; after scrolling up it holds still.
- 2026-12-24: Format 1.1: a new chunk "Program" with name and build (owner's decision). Older viewers skip it, and
  older recordings stay readable.
- 2026-12-24: The live view records up to 16 programs at the same time, each by itself. A program that starts again
  replaces its own ended recording (same name). The view changes by itself only when the shown program has ended and
  a new one starts; other running programs never take over.
- 2027-01-01: The 10 million events are shared by all running programs. When they are full, the live view forgets ended
  programs that are not on the screen, and then the older half of the longest recording. Half of it, because zones and
  frames get new positions each time. Whoever looks at something keeps the old version until "Follow". Before, the live
  view stopped (owner: it must not get full). Forgetting 5 million events takes 0.2 s.
- 2026-12-24: `trace-app live` still takes one program at a time, because its text would mix.
- 2026-12-26: Crash memory (owner): always on in the owner's programs, with a switch to turn it off. C++ gets it too,
  after Rust. Finished and checked points go to `main` without asking.
- 2026-12-26: The crash memory is written to disk all the time instead of in a crash handler, because nothing in a
  crashed program can be relied on. Measured: 1.6 bytes per event, and 82 ns per zone as before.
- 2026-12-26: The C++ client writes the same crash files as the Rust client. It has no compression, so a part ends after
  3 million events instead of 10 million.
- 2026-12-26: Both clients connect to the viewer on a short thread of its own: on Windows an attempt takes 0.2 s when
  nobody listens, and the buffers would overflow meanwhile.
- 2026-12-26: Markers are kept in a `.markers.csv` file next to the trace instead of in it: the format stays, recordings
  are never rewritten, and the list opens in Excel. It has semicolons, because a German Excel does not split at commas, and
  times like `1500000 ns`, because Excel rounds long numbers when it saves a list. Not tried with a real Excel yet.
- 2026-12-26: Old releases are deleted, but their tags stay, because programs name them in `Cargo.toml`.
- 2026-12-26: A trace without a proper end opens at its last frames.
- 2026-12-31: Reports go to a private repository (owner), at most one per program and day, and stay on the computer too.
  Only text is sent: recordings would make the repository large. The key is a fine-grained one for a single repository,
  because it cannot do more than write there. It is in a file without encryption, like that of GitHub's own `gh`
  without a keyring.
- 2026-12-31: A measured program starts the measuring itself, only from the folders of the installers: a folder that is
  written down somewhere could be changed to start another program.
- 2027-01-01: Reports of a crash tell how long the program was connected, not when it last measured something, and the
  zones that were still open. Both are new fields; the old ones keep their meaning. Of Timesaver itself, work from before
  the first picture, such as opening a file from the command line, is not recorded.
- 2027-01-01: The measuring goes on beside "Live" (owner). The live view passes the bytes on over a connection of its own.
  The collector does not keep the port for itself, because then a live view would need it to run, and old programs
  would have no way to reach a window without it.
- 2027-01-01: On Windows, closing a connection does not wake up a thread that reads from it, and each copy of a connection
  has timeouts of its own. So readers look five times a second whether they are still wanted. Before, a program that
  measured nothing could hold up the change between the measuring and "Live".
- 2027-01-01: The README has the layout that all apps of the suite share (owner), with a German version. The long manual is
  in `docs/GUIDE.md`.
- 2027-01-01: A limit for frames belongs to the program and the name of the frames, because most programs call them "Frame".
  Limits from before count for all programs until they are removed.
- 2027-01-01: At most 5 million events wait for the thread that draws the live view (`queue.rs`). Then the oldest are left out
  and count as lost. Frames and zones that reach over a block stay, so the rest is right. Slowing the programs down instead is
  no choice, because measuring must never hold them up.
- 2027-01-01: The window speaks English or German (`language.rs`, setting `language`). Both texts stand side by side in the
  code (`tr!`, `trf!`), so a missing one does not compile. A test opens all pages in both languages and fails on a text that is
  the same. Until the user chooses, the language is that of the computer (owner, 2027-01-02; crate `sys-locale`, because
  asking Windows needs `unsafe`). It is kept as `chosen_language`; `build-31` wrote `language` without being asked. Names from
  the measured program, the terminal commands, the reports and the names that the collector gives to markers stay as they are.
- 2027-01-01: Why a frame took long (`trace_core::explain`) is found by comparing it with the normal ones among the 32 nearest frames, not
  with the whole recording: a menu and a game have other normal frames. Only own time counts, so the cause is the innermost
  zone. Other threads are only named if they did much more than the longer time explains.
- 2027-01-01: "Timesaver" is the final name (owner), so "(working title)" is gone.
- 2027-01-02: Attacked like an enemy would: 77 made-up traces with right checksums, 40 connections at once with damaged data, 5,000 one after the other,
  random clicks, damaged settings, markers and measurements. Names are foreign text: `format::harmless` takes out what a
  terminal obeys, reports escape tags and links, and a marker such as `=1+1` is stored as `'=1+1`, so that no spreadsheet
  runs it. Files that only Timesaver writes never go through a link (`output::create_own_file`). Left: the local port has
  no login, so every program on this computer can send something made up.
  The client held against viewers that never read, read slowly, hang up or talk back, and against thousands of short threads;
  Miri (ring buffer), ThreadSanitizer (Rust and C++) and AddressSanitizer (C++) found nothing. A pipe in the folder of the recordings stopped every game with crash
  memory at its start; now only normal files are opened there. New folders are for the current user only.
- 2027-01-02: Third attack, on updates, the key for GitHub, full disks and missing rights. Before each report the connection and
  the repository are looked at again, and `sent.json` is written first: if that fails, nothing is sent. Otherwise a full
  disk would send the same reports every minute. A download ends after 60 s without any data. A list of measurements
  that another program holds is never replaced; it is read later, and reports wait for it. Held: the key never follows a
  redirect, files on a full disk stay whole, and a collector that was killed 25 times left no damaged file.
  A made-up file of 8 MB needed 1.6 GB, all of it names; files with more than 256 MB of names are refused now.

## Known issues
- After a power failure the last seconds of the crash memory may be missing; it survives only crashes of programs.
- The update was played through in a container with a fake `pkexec`, and the Windows scripts run in CI. It has
  not been tried on real computers yet, nor on Fedora.
- On Windows an update is not installed while another Timesaver window is open. The next start says so.
- A zone that began before a `ThreadScope` and ends inside it loses its end (Rust and C++) and blocks one
  place in the buffer. Ordinary blocks never do that.
- If the measured program crashes, up to the last 0.25 seconds are missing in the trace, with crash memory 0.1.
- The window has not been tried on a real Windows computer yet. CI builds and tests it there. The
  toolbar shows "ms per picture"; it should stay below 16.
- Judged and left (audit, 2027-01-02):
  - Writing to a link changes the file behind it, as in most programs.
  - A program that sends more than 64 MB of names is disconnected, and again each time it comes back, because it sends all
    names again. What was recorded before stays. `trace-app live` ends with an error.
  - Every click that needs slow work starts a thread. `--remote-control` reads lines of any length, but only from the
    program that started it.
  - On Windows, "Game" and "game" share one report file. Reports written up to `build-32` under a shortened name stay next
    to the new ones and can be deleted.
- A trace with millions of different frame series (only possible in a made-up file) loads slowly.
- A session that ends within milliseconds of connecting can leave the viewer a connection without data. The window
  ignores it; `trace-app live --once` then ends with an empty result.
- A version up to `build-28` that saves its settings forgets the limits of single programs, because it does not know them.
- The live view in the window keeps at most 10 million events, to protect the memory. A busy program fills that within
  minutes; then the older half is forgotten. "Save…" only has what is left.
- The save dialog of the system has not been tried on a real computer yet, only a made-up one in tests.
- A Rust program on Linux may hand files that it has open to the measuring that it starts, if it did not mark them as its
  own. Rust itself always does; C++ programs close them.
- A Rust program on Windows that is started from a console or an editor does not start the measuring, because that would keep
  the output of the program open. After a double click it does.
- Sending reports has only been tried with a made-up GitHub, not with a real key.

## Phase log
- **Phase 0** (2026-12-23): project setup, rules, agents, CI.
- **Phase 1** (2026-12-23): file format, recording library, data model, statistics, demo generator
  and the commands `demo` and `stats`. Every part was reviewed and the findings fixed. The ring
  buffer also passed Miri (checks for memory errors) by hand. No window yet.
- **Phase 2** (2026-12-23): the window with the timeline, loading in the background, tooltip and
  pinned details, remote control with screenshots.
- **Phase 3** (2026-12-23): chart of frame times, flame graph, top 10 and comparison of two frames.
  Three coders worked in parallel. The chart knows a spike as a frame longer than 1.5 × the median.
- **Phase 4, first part** (2026-12-23): live connection, `trace-app live` and the C++ header. Built on
  its own branch at the same time as phase 3, then joined with it.
- **Phase 4, second part** (2026-12-23): the live view in the window. It follows the newest moment until
  the user looks at something else.
- **Corrections after phases 3 and 4** (2026-12-23): small windows, comparing with odd frame series,
  silent connections, and two losses of data in the C++ header.
- **Phase 5** (2026-12-23): installers for Windows and Linux, a release for every push to `main`, and a
  program that updates itself.
- **After phase 5** (2026-12-24): "Save…" for live recordings, and audio callbacks in the Rust client.
- **Phase 6** (2026-12-24): search, comparison of two recordings, measuring with the mouse, and a limit for
  frames with a list. Each was reviewed and released on its own.
- **Phase 7** (since 2026-12-24): several programs at once, and the crash memory for Rust and C++ with the page "Recordings".
- **Phase 8** (since 2026-12-26): markers, and a book inside the program (F1) that explains it. Its drawings are made of
  boxes in the code, and a test checks that every button it names exists. When a button changes, change the book too.
  Settings are kept in one JSON file; only what a window has changed goes into it, so two windows do not undo each other. It is written one time after the other, so dragging a number writes few files.
  All colours are in `ui/look`, once for a dark and once for a light ground; a test checks that texts can be read.
  "Like the system" is only offered on Windows, because winit does not know the look of a Linux desktop.
  The title bar is our own, taken from Musiton, with a setting for the one of the system. Tried with a real mouse on X11
  with Openbox; not yet on Windows, GNOME or Wayland, where snapping to the edges of the screen should be tried.
  Measuring in the background (`--collect`) keeps sums in `trace_core::measure`. Windows and collector find each other by
  locks on files, so a crash of either leaves nothing behind. Measured with three small programs: 7 MB of memory and
  under 10 ms of work in 6 s. An update ends the collector first and starts it again, because Windows cannot replace a running program.
  Recordings of stutters: the owner wanted the files to be easy to get, and the measuring to begin with Timesaver or a
  program, not with the computer. The name of a file has everything that decides which ones stay, so there is no second
  list. The first 100 frames do not count.
  Timesaver measures itself only if the user switches it on, because the owner wants that. Since 2027-01-01 slow
  work (opening, saving, updating) is recorded too, not only the thread of the window; the time of the graphics driver is a counter. It pauses while its own live view runs, which would
  otherwise watch itself.
