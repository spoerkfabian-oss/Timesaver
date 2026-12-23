# Timesaver (working title)

A fast, lean desktop profiler for code and frames, inspired by [Tracy](https://github.com/wolfpld/tracy).
It is made for real-time programs: game engines (C++) and DAWs (Rust).
It shows what each thread did, how long it took, and which frames stuttered.

Runs on Windows 10/11 and Linux.

## Status
The window shows a trace as a timeline. Above it you see how long each frame took, below it a flame
graph, the top 10 time consumers and a comparison of two frames. Running programs can be watched live
on the command line; the live view in the window is still missing. See [ROADMAP.md](ROADMAP.md).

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
| Double-click a bar | zoom to it (dimmed bars are several short ones) |
| Click a column in the chart at the top | jump to that frame and select it; spikes are red |
| Shift + click a column | compare that frame with the selected one |
| "Flame graph", "Top 10", "Compare" | analyse the selected frame, or the whole trace |
| Home, arrow keys, + and - | show everything, move, zoom |
| "Open…", or drop a file on the window | open a `.trace` file |

There are two programs: `trace-viewer` only opens the window, without a console (for
double-clicking). `trace-app` also has the commands below.

On Linux the window needs `libxkbcommon-x11` (package `libxkbcommon-x11-0` on Debian and Ubuntu) and
an OpenGL driver.

### On the command line
Create a demo trace with deliberate stutters, then look at its numbers:

```bash
cargo run -p trace-app -- demo demo.trace
```

```bash
cargo run -p trace-app -- stats demo.trace
```

## Measure your own Rust program
Add `trace-client` to the `Cargo.toml` of your program, with the path to this folder:

```toml
[dependencies]
trace-client = { path = "../Timesaver/crates/trace-client" }
```

Then record like this. The documentation of the crate has a full example:

```rust
let session = trace_client::Session::start("my.trace")?;
session.handle().register_thread("Main");
{
    trace_client::zone!("Physics");
    // ... work ...
}
trace_client::frame_mark!();
session.finish()?;
```

### Watch it live
Start the viewer first. It prints a summary every second; Ctrl+C stops it:

```bash
cargo run --release -p trace-app -- live
```

Then start a pretend game in a second console:

```bash
cargo run --release -p trace-client --example live_demo
```

Your own program streams with `Session::live()` instead of `Session::start("my.trace")`. Add
`--save my.trace` to the viewer to keep the trace and open it in the window later.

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
