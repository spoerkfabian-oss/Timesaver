# CLAUDE.md — Rules for this repo

You are building a fast, lean desktop code and frame profiler (inspired by Tracy) in Rust, for
real-time programs such as game engines and DAWs. Windows 10/11 first, Linux too.
The owner does not program; you write all the code.
Read `ARCHITECTURE.md`, `ROADMAP.md` and `NOTES.md` before every session.
`Projekt-Leitfaden.md` (German) is the owner's general guide; this file is the project's version of it.

## Workflow
- Work phase by phase from `ROADMAP.md`. Never start phase N+1 while phase N's acceptance
  criteria are unmet.
- Small, logical commits (Conventional Commits: `feat:`, `fix:`, `refactor:`, `test:`, `docs:`).
  Never commit a half-finished state.
- Before every commit all of these must pass (`scripts/check.sh` runs them):
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
- Look at a screenshot of every visible UI change before committing it:
  `printf 'click "Load demo"\nwait\nscreenshot a.png\n' | cargo run -p trace-app -- --remote-control`
  (send `help` for all commands).
- At the end of each phase: tick the boxes in `ROADMAP.md`, add a short entry to `NOTES.md`
  (what was built, decisions, known issues), push.
- Only ask the owner when a decision is irreversible (file format, licence, public API, final
  name), costs money, or something is truly blocking. Offer 2–4 options, the recommendation
  first. Otherwise decide and record it in `NOTES.md`.
- Agents: `planner` plans non-trivial tasks; always one `code-reviewer` after every change;
  all three reviewers (`team-review` skill) only when the owner asks; `coder-a` + `coder-b`
  (`pair-coding` skill) only for very big and difficult tasks.
- Fix real review findings at once, with a test, as their own `fix:` commit.
- Explain user-visible results in plain language (what to click to test it).

## Git
- Each session works on its own branch. `main` only after the owner's explicit OK.
- Never force-push, never rewrite other people's commits. Merge on conflicts.
- Never commit secrets (`.env`, keys).

## Hard real-time rules for `trace-client`
The profiler runs inside game loops and audio callbacks. Measuring must not slow them down.

The **hot path** is every call that records an event (zone begin/end, frame mark, counter) on a
thread that is already registered. On the hot path:
1. **No heap allocation or deallocation.**
2. **No blocking locks**: no mutex, no condition variable, no waiting or spinning on another thread.
3. **No file or network I/O**, no logging, no other blocking system call. Reading the clock is allowed.
4. **No panic**: no `unwrap`, `expect`, unchecked arithmetic that can overflow, or indexing that can fail.
5. **When the buffer is full, drop the event and count it.** Never wait. Zones stay balanced:
   a dropped begin also drops its end.

Each thread owns one lock-free ring buffer. One background thread drains them all and does the
encoding, compression and sending. Setup (`register_thread`, interning names) may allocate and is
documented as such; real-time threads do it before their loop starts.

A test with a counting allocator proves rule 1. It must run in every `cargo test`.
`unsafe` is allowed only in the ring buffer module, each block with a `SAFETY:` comment.

## Code conventions
- The Rust version is pinned in `rust-toolchain.toml`.
- Crate boundaries as in `ARCHITECTURE.md`; `trace-core` never depends on `trace-app` or `egui`.
- The UI never changes data directly; it emits an `Action` that one central place applies.
- Errors: `thiserror` in libraries, `anyhow` only in `trace-app`. No crashes on bad input: a
  damaged trace gives an error message that tells the user what to do.
- Values stored in files (tags, ids) are only ever appended, never renumbered or reused.
- Public items get doc comments. No dead code, no commented-out code.
- IDs are typed (newtypes), never raw indices across crate boundaries.

## Tests
- Every feature has a test that would fail if the code were wrong.
- No flaky tests: no `sleep`, no real network (loopback `127.0.0.1` on a port the system picks
  is allowed), no wall-clock assertions.
- Performance questions are answered by measuring, in tests marked `#[ignore]`.

## Documentation
- `README.de.md` has the same content as `README.md`, in German. `docs/GUIDE.md` is the manual.
- Keep README / GUIDE / ARCHITECTURE / ROADMAP / NOTES current, in the same commit as the code.
  Every non-code folder has a short `README.md`.
- Documentation and comments in English, short sentences. Answers to the owner in German, in
  plain words ("Klicke auf …, dann siehst du …").
