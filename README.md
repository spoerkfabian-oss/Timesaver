# Timesaver (working title)

A fast, lean desktop profiler for code and frames, inspired by [Tracy](https://github.com/wolfpld/tracy).
It is made for real-time programs: game engines (C++) and DAWs (Rust).
It shows what each thread did, how long it took, and which frames stuttered.

Runs on Windows 10/11 and Linux.

## Status
Phase 1 (foundation) is in progress. There is no window yet. See [ROADMAP.md](ROADMAP.md).

## Build
Install Rust from <https://rustup.rs>. The right version is picked automatically.

```bash
cargo build --workspace
```

Run all checks (formatter, linter, tests):

```bash
scripts/check.sh
```

## More
- [ARCHITECTURE.md](ARCHITECTURE.md): how the code is organised
- [docs/FORMAT.md](docs/FORMAT.md): the `.trace` file format
- [NOTES.md](NOTES.md): decisions and open questions
- [CLAUDE.md](CLAUDE.md): rules for working on this repo
