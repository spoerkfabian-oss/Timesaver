# Timesaver (working title)

A fast, lean desktop profiler for code and frames, inspired by [Tracy](https://github.com/wolfpld/tracy).
It is made for real-time programs: game engines (C++) and DAWs (Rust).
It shows what each thread did, how long it took, and which frames stuttered.

Runs on Windows 10/11 and Linux.

## Status
There is no window yet; it comes in phase 2. The program works on the command line. See [ROADMAP.md](ROADMAP.md).

## Build
Install Rust from <https://rustup.rs>. The right version is picked automatically.

```bash
cargo build --workspace
```

## Try it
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
