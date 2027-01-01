# Architecture

## Crates

| Crate | Job | May depend on |
|---|---|---|
| `trace-format` | Events, typed ids, versioned binary format. Reads and writes bytes. | nothing in this repo |
| `trace-client` | Library that programs link to record events. | `trace-format` |
| `trace-core` | Data model, import/export, statistics, demo generator. Pure functions. | `trace-format` |
| `trace-app` | The desktop program. Connects everything. | `trace-format`, `trace-core` |
| `trace-cpp` | Only tests: builds the C++ client in `cpp/` and checks its traces. | `trace-format`, `trace-core` |

```text
trace-client ──► trace-format ◄── trace-core ◄── trace-app ──► trace-client
```

`trace-client` never depends on the viewer side. They only share the format. The window uses `trace-client` like any
other program, to measure itself. Tests may use more: `trace-core` has `trace-client` as a dev-dependency.

`cpp/trace_client.hpp` is the C++ twin of `trace-client`: same design, same format, no shared code.

## Data flow

```text
program thread ─► ring buffer (one per thread) ─► background thread ─► .trace file / TCP
                                                                             │
        UI ◄── statistics ◄── Trace (data model) ◄── trace-format reader ◄───┘
         └──► Action ──► one place that applies it
```

## How recording works (`trace-client`)
- `Session` owns the background thread. `Handle::register_thread` gives the current thread its own
  ring buffer (32 bytes per event). Unregistered threads record nothing.
- **Callbacks** on threads of others use a `ThreadToken`: a buffer prepared during setup, which a thread
  enters for a while. The entered buffers form a list per thread, so scopes may end in any order. That
  list has no destructor, because registering one could allocate inside the callback.
- **Names** are constants. The hot path stores only their address; the background thread gives
  each different text a `StringId`. `Name::intern` is for names built at run time (setup only).
- **Balance:** a zone begins only if its end is sure to fit too. So a full buffer loses whole
  zones, never just an end. A lost zone counts as one drop.
- **Background thread:** looks into the buffers every 10 ms; recording threads never wake it.
  While nobody watches it only wakes once a second. It writes full blocks at once and the rest every 250 ms.
- **Finish** never waits for the measured threads. Zones still open have no end in the file.
- **Live** (`Session::live`): the background thread tries to connect to the viewer once a second, with a short
  helper thread, because an attempt can take 0.2 s on Windows.
  Threads record only while a viewer is connected. Each connection is a whole trace. A lost or slow
  viewer ends only that connection.
- **Crash memory** (`memory`): the background thread also writes the events into part files, every 100 ms,
  and deletes the oldest part. No crash handler is needed: the files are simply still there. If writing fails,
  it deletes its files and the program goes on. The folder and its files are described in `docs/FORMAT.md`.
- **Program**: `set_program` holds name and build for the whole process, so that `Session` keeps its interface.
  They are the first chunk of every trace.

## The data model (`trace-core`)
- `TraceBuilder` takes chunks one by one and ends in a `Trace`.
- Each thread has one flat list of zones in the order they began. Parents come before children.
  A `ZoneId` is the thread and the position in this list.
- Unbalanced input is repaired: open zones end with the trace, ends without a begin are counted.
- `Name::group` joins names with the same text. Statistics always group by it.
- A frame is the time between two marks of the same series on the same thread.
- `timeline` prepares a trace for drawing. Zones are sorted by depth; within a depth they never
  overlap, so binary search finds the visible ones. Neighbours too short to see become one bar.
  The work depends on the number of pixels, not on the number of zones. Counters are summarised
  in blocks of 64 samples.
- `TraceBuilder::snapshot` gives the trace so far. Zones, threads and frames keep their positions in
  later snapshots, so a pinned zone or a selected frame stays valid.
- `live` sums up the chunks of a live connection per second and forgets them afterwards.
- `frames` finds the longest frame of any stretch of frames quickly, for the chart.
- `flame` adds up zones with the same path of names. It never recurses, so depth does not matter.
- `changes` compares two recordings by the texts of names, threads and frame series, because ids differ.
- `read_parts` reads a recording that is spread over several files. Each part is a whole trace and begins with
  the zones that are open; these repetitions are left out.
- `search` finds zones by name. The hits are sorted by time, so stepping is a binary search; they have lanes of
  their own for drawing.
- `stats` has only pure functions. Zones that stick out of a time range count with the part inside.

## The program (`trace-app`)
A library with two small executables: `trace-app` (command line) and `timesaver` (no console on
Windows).

| Module | Job |
|---|---|
| `state` | everything the window shows; `State::apply(Action)` is the only place that changes it |
| `view` | maths of zooming and moving |
| `document` | an opened trace with its rows and lanes |
| `analysis` | what the analysis panel shows, calculated on another thread |
| `markers` | named places in a recording, and their lists in `.markers.csv` files |
| `limits` | the limits for frames and which frames are over them |
| `language` | the language of the window; every text has its English and German version next to each other |
| `queue` | what programs have sent and nobody has looked at yet; if too much waits, the oldest events are left out |
| `ui/` | draws the state and returns actions; changes nothing |
| `loading` | slow work on other threads: loading, file dialog, freeing memory |
| `app` | connects these, without knowing about a real window |
| `live` | the command `trace-app live`: listens, prints a summary every second, can save the trace |
| `stream` | the live view of the window: receives several programs at once and makes new `Document`s |
| `collect` | measuring in the background: takes in programs without a window |
| `measurements` | the two files that `collect` writes, and the text of a report |
| `reports` | keeps reports about stutters and crashes, and sends them to a private repository |
| `own` | the recording of the window itself, if the user wants it |
| `stutters` | keeps short recordings of the worst stutters for `collect` |
| `relay` | how a live view passes on what it receives to `collect` |
| `signals` | how windows and `collect` share the port, with locks on files |
| `settings` | what the user has chosen, and the file that keeps it |
| `ui/book` | the book that explains the program: texts in `chapters`, drawings in `pictures` |
| `ui/window_bar` | title bar, window buttons and edges, because the system draws none; talks to the window directly |
| `ui/look` | fonts, colours and spacing of the window |
| `recording` | keeps a live recording as the bytes of a trace file, and saves it |
| `recordings` | lists, opens and deletes what the crash memory of programs has left behind |
| `update` | looks for a newer version, downloads and installs it |
| `window` | the real window (`eframe` with OpenGL) |
| `headless`, `raster` | the same program without a window: made-up input and time, own drawing into an image |
| `remote` | commands on standard input for `--remote-control` |

```text
input ─► ui::show(&State) ─► Vec<Action> ─► State::apply ─► Option<Effect> ─► loading
                                                 ▲                              │
                                                 └────────── Action::Loaded ◄───┘
```

The live view works the same way: `Effect::StartLive` starts it, `Action::LiveUpdate` brings news. Only
the newest update is kept, so nothing piles up behind a hidden window. An update lists every program with its
latest picture. Pictures cost time, so only the shown program (`Effect::Watch`) gets new ones while it runs.

Updates: `update::Updates` is the part of the state that knows the step (offered, downloading, ready).
`download` compares the build number with the newest GitHub release and checks the SHA-256; without a
checksum nothing is installed. `install` writes a small script that waits until the program has ended,
installs with the means of the system and starts the program again. If that fails, the script leaves a file
behind, which the next start reports once. Copies without a build number never ask.

`State::apply` only calculates. Work that takes time or touches files is returned as an `Effect`.
Tests in `ui/tests.rs` use the program through `headless` with real mouse and key events.

## Rules
1. Dependencies point one way only, as in the table above.
2. `trace-core` knows nothing about windows, `egui` or `trace-app`.
3. The UI never changes data directly. It emits an `Action`; one function applies it.
4. The recording hot path never allocates, locks, does I/O or panics (see `CLAUDE.md`).
5. When a ring buffer is full, events are dropped and counted. The count is stored in the trace.
6. The file has a schema version in its header. Tags and ids in files are only appended, never
   renumbered. New fields are optional, so old traces keep loading.
7. A reader never trusts its input: every length is checked before memory is reserved.
8. Ids are newtypes (`ThreadId`, `ZoneId`, `FrameId`, `StringId`), never raw numbers across crates.
9. Libraries return `thiserror` types; only `trace-app` uses `anyhow`.
10. Times are whole nanoseconds since the start of the trace.
