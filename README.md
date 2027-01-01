# Timesaver
English · [Deutsch](README.de.md)

A fast, lean profiler for code and frames: it shows what each thread of a program did, how long it took and which
frames stuttered. It is for people who make real-time programs such as games and music software, in Rust or C++, and
runs on Windows 10/11 and Linux.

![The timeline of a stutter: one long red bar in the render thread, and the top 10 time consumers below](docs/images/timeline.png)

## Download
The easiest way is the [Creative Hub](https://github.com/spoerkfabian-oss/Creative-Hub): it installs and updates the
whole suite. Or take the newest file from the [releases](https://github.com/spoerkfabian-oss/Timesaver/releases/latest):

| System | File |
|---|---|
| Windows 10/11 | `Timesaver-setup.exe`, or `Timesaver-portable.zip` to unpack anywhere |
| Ubuntu 22.04 or newer, Zorin, Mint | `Timesaver-linux-amd64.deb` |
| Fedora | `Timesaver-linux-x86_64.rpm` |
| Other Linux systems | `Timesaver-linux-x86_64.tar.gz` (does not update itself) |

> The Windows files are not signed, so Windows may warn you: "More info", then "Run anyway". Only do this with files
> from this repository's Releases page. GitHub Actions builds them from the source code here; compare the SHA-256 on
> the release page if you want to be sure.

## Highlights
- **Find a stutter at once.** Red columns are frames that took too long. Click one, and a line says what took
  longer than usual.

  ![A long frame compared with a typical one: loading a texture took 31 ms](docs/images/compare.png)
- **Watch programs live.** Several at once, each recorded separately. A very long recording keeps the newest part.

  ![Two programs that are watched live, with a list of their frame times](docs/images/live.png)
- **Before and after.** Compare two recordings and see what your change made faster or slower.

  ![A table with the times before and after a change](docs/images/before-after.png)
- **It measures while you work.** In the background it keeps the worst stutters. A program can also keep its last
  seconds before a crash.

  ![The list of recordings, with a program that crashed](docs/images/recordings.png)
- **It hardly slows down what it measures.** Recording never allocates memory or waits, so it may run in audio
  callbacks too.

There is a light look as well, and a flame graph that shows where the time goes:

![The flame graph of a stutter in the light look](docs/images/light.png)

## Use
The window speaks the language of your computer if that is English or German. "Settings" changes it.

1. Start Timesaver and click "Load demo". Each bar is a stretch of work.
2. Turn the mouse wheel to zoom, drag to move, and click a bar for its details.
3. Click a red column at the top: that is a stutter. "Top 10", "Flame graph" and "Compare" explain it.
4. Click "Live" and start a program that has Timesaver built in, to watch it while it runs.

Press F1 for a short book with drawings that explains everything step by step. All functions are in the
[guide](docs/GUIDE.md).

![The first chapter of the book in the window](docs/images/book.png)

## Build from source
Install Rust from <https://rustup.rs>. The right version is picked automatically. The tests need a C++ compiler too: on
Windows the Visual Studio Build Tools, on Debian and Ubuntu the package `g++`. On Linux the window needs
`libxkbcommon-x11` (package `libxkbcommon-x11-0` on Debian and Ubuntu) and an OpenGL driver.

```bash
cargo run --release -p trace-app
```

Run all checks (formatter, linter, tests):

```bash
scripts/check.sh
```

- [ARCHITECTURE.md](ARCHITECTURE.md): how the code is organised
- [docs/FORMAT.md](docs/FORMAT.md): the `.trace` file format
- [docs/MEASUREMENTS.md](docs/MEASUREMENTS.md): the files of the measuring in the background
- [ROADMAP.md](ROADMAP.md) and [NOTES.md](NOTES.md): plan, decisions and open questions
- [CLAUDE.md](CLAUDE.md): rules for working on this repo

## Timesaver
Timesaver can be built into any program, so that it shows what happens inside:

### Measure your own Rust program
Add the crate `trace-client`, start a session and name what you want to see. The [guide](docs/GUIDE.md#measure-your-own-rust-program)
has all steps.

```rust
let session = trace_client::Session::live()?;
session.handle().register_thread("Main");
trace_client::zone!("Physics"); // measured until the end of the block
trace_client::frame_mark!();
```

### Measure your own C++ program
Use the single header `cpp/trace_client.hpp` (C++17). See [cpp/README.md](cpp/README.md).

## The suite
| App | What it is | Systems |
|---|---|---|
| [Creative Hub](https://github.com/spoerkfabian-oss/Creative-Hub) | Installs, updates and starts the suite | Windows, Linux |
| [Ungine](https://github.com/spoerkfabian-oss/Ungine) | Game engine with editor | Windows, Linux |
| [Musiton](https://github.com/spoerkfabian-oss/Musiton) | Digital audio workstation | Windows, Linux |
| [Soundify](https://github.com/spoerkfabian-oss/Soundify) | Wavetable synthesizer, app and plugin | Windows, Linux |
| [Ambiton](https://github.com/spoerkfabian-oss/Ambiton) | Foley and sound-effect synthesizer | Windows, Linux |
| [Timesaver](https://github.com/spoerkfabian-oss/Timesaver) | Profiler for code and frames | Windows, Linux |
| [Knowlify](https://github.com/spoerkfabian-oss/Knowlify) | Notes and canvas | Windows, Linux |
| [SysMon](https://github.com/spoerkfabian-oss/SysMon) | System monitor | Linux |
| [Vaultiton](https://github.com/spoerkfabian-oss/Vaultiton) | Archive for presets and assets | Windows, Linux |

## Licence
Either of these, as you prefer: [Apache License, Version 2.0](LICENSE-APACHE) or [MIT licence](LICENSE-MIT).
Contributions are accepted under the same two licences, without further conditions.

Timesaver is inspired by [Tracy](https://github.com/wolfpld/tracy). The window uses the font
[Inter](https://github.com/rsms/inter) under the [SIL Open Font License](crates/trace-app/assets/fonts/OFL.txt).
