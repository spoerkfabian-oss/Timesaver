# Timesaver (working title)

A fast, lean desktop profiler for code and frames, inspired by [Tracy](https://github.com/wolfpld/tracy).
It is made for real-time programs: game engines (C++) and DAWs (Rust).
It shows what each thread did, how long it took, and which frames stuttered.

Runs on Windows 10/11 and Linux.

## Status
The window shows a trace as a timeline. Above it you see how long each frame took, below it a flame
graph, the top 10 time consumers and a comparison of two frames. Running programs can be watched live.
See [ROADMAP.md](ROADMAP.md).

## Install
Get the newest files from the [releases](https://github.com/spoerkfabian-oss/Timesaver/releases):

| System | File |
|---|---|
| Windows 10/11 | `Timesaver-setup.exe`, or `Timesaver-portable.zip` to unpack anywhere |
| Ubuntu 22.04 or newer, Zorin, Mint | `Timesaver-linux-amd64.deb` |
| Fedora | `Timesaver-linux-x86_64.rpm` |
| Other Linux systems | `Timesaver-linux-x86_64.tar.gz` (does not update itself) |

The Windows files are not signed. If Windows says "Windows protected your PC", click "More info", then
"Run anyway".

Timesaver looks for a newer version when it starts, by asking GitHub. It installs nothing until you click
"Download update" and "Restart and update". "Help", "Check for updates" asks at any time.

## Build
Install Rust from <https://rustup.rs>. The right version is picked automatically.
A C++ compiler is needed too, for the tests of the C++ client (on Windows the Visual Studio Build Tools,
which Rust asks for anyway; on Debian and Ubuntu the package `g++`).

```bash
cargo build --workspace
```

## Try it
Open the window:

```bash
cargo run --release -p trace-app
```

Click "Load demo". Each bar is a stretch of work; red bars are deliberate stutters.

| Do this | To |
|---|---|
| Turn the mouse wheel | zoom around the pointer |
| Drag, or Shift + wheel | move; dragging up and down scrolls the threads |
| Point at a bar | see its name, duration and share of the frame |
| Click a bar | pin it and see its details below; Esc unpins |
| Drag on the ruler, or anywhere with the right mouse button | measure a stretch of time; "Top 10" and "Flame graph" then show only that. A click on the ruler or Esc removes it |
| Double-click a bar | zoom to it (dimmed bars are several short ones) |
| Click a column in the chart at the top | jump to that frame and select it; spikes are red, or with a limit what is over it |
| Shift + click a column | compare that frame with the selected one |
| "Flame graph", "Top 10", "Compare" | analyse the selected frame, or the whole trace |
| "Before/After" | see what became faster or slower since an earlier recording, see below |
| "Limit" | set how long a frame or audio block may take; all that took longer are listed, also live. Click one to see it |
| Press M, or "Markers" and "Add marker" | mark a place and give it a name, see below |
| Type a name into "Search" (Ctrl + F) | highlight all bars with that name; Enter and Shift + Enter jump from one to the next |
| Home, arrow keys, + and - | show everything, move, zoom |
| "Live" | watch one or more programs while they run, see below |
| "Open…", or drop a file on the window | open a `.trace` file |
| "Recordings" | see the last seconds of programs that crashed, see below |
| "Help" | see the build number, look for a newer version |

There are two programs: `timesaver` only opens the window, without a console (for
double-clicking). `trace-app` also has the commands below.

On Linux the window needs `libxkbcommon-x11` (package `libxkbcommon-x11-0` on Debian and Ubuntu) and
an OpenGL driver.

### Learn it step by step
Click "Help", then "Learn Timesaver", or press F1. A short book opens in the window: eleven chapters with
drawings, from the first steps to all keys. The arrow keys turn the pages, Esc closes it.

### Settings
Click "Settings". A small window opens beside the timeline, so you see every change at once: the size of
everything, a dark or a light look, how much time the live view shows, the height of the bars and
of the pages at the bottom, the title bar of the system, and whether to look for a new version at the start. Limits for frames are kept as well. Drag its title to move it. The file is
`%APPDATA%\Timesaver\settings.json` on Windows and `~/.config/timesaver/settings.json` on Linux.

### The window
Drag the row at the top to move the window. A double click on it fills the screen, and another one goes back. The
buttons on the right hide, enlarge and close the window. Pull at an edge to change its size. If that does not work
well on your computer, switch on "Use the one of the system" in the settings.

### Measure in the background
All programs with Timesaver built in are measured, also while its window is closed. The first program that starts also
starts the measuring, if Timesaver is installed. Nothing starts with the computer.
- **Stutters**: the seconds around the five worst ones of each program are kept. Click "Recordings" and then a row with
  "Stuttered"; a marker shows the place. "Compare", "Top 10" and the rest work as always.
- **Numbers**: `summary.md` in the folder of the recordings is a short text to paste into a chat.
- **Reports**: after a stutter or a crash, a text about the program is in the folder `reports` next to them. After a crash it also
  says what the program was doing, for example "Work was doing: Install > Download".
- **Off**: "Settings", "Measuring in the background".
- **Timesaver itself**: is only measured if you switch it on there, and not while "Live" runs.

"Live" works beside it: nothing is missed meanwhile. `timesaver --collect` starts it by hand and `--collect-stop` ends
it. See `docs/MEASUREMENTS.md`.

### Send reports
Timesaver can put these reports into a private repository on GitHub, at most one per program and day:
1. Click "Settings", then "Create a key". GitHub opens in the browser.
2. Choose "Only select repositories" and your repository, then "Generate token", and copy the key.
3. Back in Timesaver, type the repository as `owner/name`, paste the key and click "Connect".

A public repository is refused. Reports have names of zones, frames, threads and programs, and times; no files. They are in the folder
`Reports` of the repository. The key is kept in `reports.json` next to the settings, readable for your user
only, but not encrypted. It lasts a year. "Stop sending" deletes it here; delete it on GitHub too if you do not need it any more.

### Mark places
Move the mouse to a place and press M, then type a name and press Enter. If you have measured a stretch of time,
clicked a bar or selected a frame, all of that is marked. While the view follows a running program, M marks "now"; name it later in the list.

"Markers" lists them all. There you can rename them, click the coloured box for another colour, go to one with
"Show" and delete it. The markers of `game.trace` are kept in `game.markers.csv` next to it, at once and without a
click. Give both files to somebody who shall see them. For a live or crash recording, "Save…" writes both.
"Save list…" makes a copy of the list; Excel and other spreadsheets can open it.
If you change a list in Excel, save it as "CSV UTF-8"; columns of your own do not stay.

### Compare two recordings
Did a change make your program faster? Click "Before/After", then either

- "Open earlier recording…" and choose its file, or
- "Keep to compare", then open or record the newer one. This also works with "Live".

Times are averages per frame (or audio block, or second), so the recordings need not be equally long.
Differences below 2 % are grey, because they are normal from run to run. A click on a row highlights the name.

### On the command line
Create a demo trace with deliberate stutters, then look at its numbers:

```bash
cargo run -p trace-app -- demo demo.trace
```

```bash
cargo run -p trace-app -- stats demo.trace
```

## Measure your own Rust program
Add `trace-client` to the `Cargo.toml` of your program. As an optional dependency it is only built
with `--features profiling`:

```toml
[features]
profiling = ["dep:trace-client"]

[dependencies]
trace-client = { git = "https://github.com/spoerkfabian-oss/Timesaver", tag = "build-13", optional = true }
```

The tag is a [release](https://github.com/spoerkfabian-oss/Timesaver/releases). Take the newest number; to
update, change it. Any viewer can read recordings of older builds.

A small module keeps the rest of your code free of `#[cfg]`. Without the feature nothing is left of it:

```rust
// profiling.rs, included with `#[macro_use] mod profiling;` before the other modules
macro_rules! profile_zone {
    ($($name:tt)*) => {
        #[cfg(feature = "profiling")]
        trace_client::zone!($($name)*);
    };
}
macro_rules! profile_frame {
    ($($name:tt)*) => {
        #[cfg(feature = "profiling")]
        trace_client::frame_mark!($($name)*);
    };
}
```

Start a session once, register each thread before its loop, then record. This is the direct way,
without the module. The documentation of the crate has a full example:

```rust
trace_client::set_program("My game", "1.4"); // optional: name and build, shown by the viewer
let session = trace_client::Session::start("my.trace")?;
session.handle().register_thread("Main");
{
    trace_client::zone!("Physics");
    // ... work ...
}
trace_client::frame_mark!();
session.finish()?;
```

Audio callbacks run on a thread you do not start yourself. Prepare a token during setup and enter it at the
start of every callback; that never allocates or waits:

```rust
let mut audio = session.handle().prepare_thread("Audio"); // move it into the callback

let _scope = audio.enter(); // first line of the callback
trace_client::zone!("Audio block");
```

Do not drop the token on the audio thread, because that can free memory. A new session needs a new token.

### Watch it live
Open the window and click "Live". Then start a pretend game in a second console:

```bash
cargo run --release -p trace-client --example live_demo
```

The view follows the newest moment. Move, pin a bar or select a frame to look at something in peace;
"Follow" goes back to the newest moment. If your program starts again meanwhile, what you look at stays
until you click "Show new recording". "Live" never gets full: after 10 million events (a minute or two of a very busy
game, hours of a small program) it forgets the older half and goes on. What you are looking at stays until
"Follow", or "Show the end" once the program has ended. Your own program streams with `Session::live()` instead of
`Session::start("my.trace")`.

Several programs at once are recorded separately. Click "Programs" to see all of them with the frame times of
the last second; a click on a row shows that program. Programs that have ended stay in the list until they start
again. To try it, start the pretend game twice with different names (30 seconds each):

```bash
cargo run --release -p trace-client --example live_demo -- 30 "Second game"
```

"Save…" keeps the recording that is shown in a file, while it runs or afterwards. "Open…" shows it again.

### After a crash
A program can keep its last 30 to 60 seconds on disk, also while no window is open. Switch that on once, before
the session starts:

```rust
trace_client::enable_crash_memory(); // before Session::live()
let session = trace_client::Session::live()?;
```

If the program crashes or hangs, click "Recordings" and then its row. You see its last moments; "Save…" keeps
them in a file. The newest 20 crashes stay, and 20 that
programs kept themselves. To try it, let the pretend game crash after 5 seconds:

```bash
cargo run --release -p trace-client --example live_demo -- 5 "Pretend game" --crash
```

- Finish the session before the program ends. Otherwise it looks like a crash.
- `trace_client::save_recent()` keeps a copy after an error that is no crash. Any thread may call it.
- The program records all the time then: about 2 bytes on disk per event, up to about 50 MB.
- Give your users a switch. For "off", do not call `enable_crash_memory`; to switch it off later, finish the session,
  call `disable_crash_memory()` and start a new one.

Without the window, this prints a summary every second. `--save` keeps the trace, to open it later:

```bash
cargo run --release -p trace-app -- live --save my.trace
```

## Measure your own C++ program
Use the single header `cpp/trace_client.hpp`. See [cpp/README.md](cpp/README.md).

## Checks
Run all checks (formatter, linter, tests):

```bash
scripts/check.sh
```

## More
- [ARCHITECTURE.md](ARCHITECTURE.md): how the code is organised
- [docs/FORMAT.md](docs/FORMAT.md): the `.trace` file format
- [NOTES.md](NOTES.md): decisions and open questions
- [CLAUDE.md](CLAUDE.md): rules for working on this repo

## Licence
Either of these, as you prefer:
- [Apache License, Version 2.0](LICENSE-APACHE)
- [MIT licence](LICENSE-MIT)

Contributions are accepted under the same two licences, without further conditions.

The window uses the font [Inter](https://github.com/rsms/inter) under the
[SIL Open Font License](crates/trace-app/assets/fonts/OFL.txt).
