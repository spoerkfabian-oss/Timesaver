# Timesaver C++ client

`trace_client.hpp` records zones, frame marks and counters from C++ programs, into a `.trace`
file or live to the viewer (the "Live" button or `trace-app live`). One header, no dependencies, C++17, Windows / Linux / macOS.
It writes the same format as the Rust `trace-client`; a test checks byte for byte that its
encoder matches the Rust writer.

## Switching it on

Everything is compiled only with `ENABLE_TIMESAVER` defined. Without it the macros expand to
nothing and the functions are empty inline stubs, so a normal build has **zero overhead** and the
call sites need no `#ifdef`.

With CMake:

```cmake
add_subdirectory(path/to/timesaver/cpp timesaver)
target_link_libraries(my_program PRIVATE timesaver::client)
```

and configure with `-DTIMESAVER_ENABLE=ON`. Without CMake, define `TIMESAVER_IMPLEMENTATION` in
exactly one `.cpp` file before including the header (or compile `trace_client.cpp`), define
`ENABLE_TIMESAVER` for the whole program and, on Windows with MinGW, link `ws2_32`.

## Use

```cpp
#include "trace_client.hpp"

timesaver::set_program("My game", "1.4"); // optional: name and build, shown by the viewer
timesaver::start_live();                  // or timesaver::start_file("run.trace")
timesaver::register_thread("Main");       // once per thread, before its loop
while (running) {
    TS_ZONE("Update");
    { TS_ZONE_COLOR("Render", 80, 160, 255); render(); }
    TS_COUNTER("Draw calls", drawCalls);
    TS_FRAME();                           // or TS_FRAME_NAMED("Audio block")
}
timesaver::finish();
```

Threads that the program does not start itself, such as the callback of a sound system, have no
place to call `register_thread`. Prepare their buffer during setup, on any thread, and put a
`ThreadScope` at the start of every callback; that never allocates:

```cpp
timesaver::ThreadToken* audio = timesaver::prepare_thread("Audio"); // after start_...
void callback(...) {
    const timesaver::ThreadScope thread(audio); // null does nothing
    TS_ZONE("Audio block");
}
```

After the scope the thread records as before. Only one thread at a time may be in a scope of one token.
Do not call `register_thread` inside a scope: zones that are open there would never end. With MinGW the
first scope on each thread may allocate once.
The buffer is kept until the program ends; a new session needs a new token.

## After a crash
Call `timesaver::enable_crash_memory()` once before `start_live()`. The program then keeps its last 30 to 60 seconds
on disk, also while no viewer is open. If it crashes, click "Recordings" in the window.

- Call `finish()` before the program ends. Otherwise it looks like a crash.
- `timesaver::save_recent()` keeps a copy after an error that is no crash. Any thread may call it.
- Threads record all the time then. The files take at most about 50 MB (3 million events per part, not compressed).
- For a switch in your settings: call `finish()`, then `disable_crash_memory()`, then `start_live()`.
- It uses `<filesystem>`. GCC 8 needs `-lstdc++fs` for that; newer compilers need nothing.

## Rules
A zone lasts until the end of its block, so it needs one: write `if (x) { TS_ZONE("…"); … }`, and braces
under a `case` label too.

Names must be string literals; use `timesaver::intern(text)` with `timesaver::ZoneGuard` for
names made at run time (setup only).

## Real-time rules

`TS_ZONE`, `TS_ZONE_COLOR`, `TS_FRAME`, `TS_FRAME_NAMED`, `TS_COUNTER`, `ThreadScope` and `save_recent` never allocate, lock,
wait, do I/O or throw; a test replaces `operator new` and proves it. A zone costs about 80–90 ns
(most of it reading the clock). On a thread that is not registered they do nothing. When a thread
records faster than the background thread writes (it empties the buffers every 10 ms), events are
dropped and counted; zones always stay balanced. `set_program`, `start_file`, `start_live`, `register_thread`,
`prepare_thread`, `intern`, `enable_crash_memory`, `disable_crash_memory` and `finish` are setup calls: they allocate and may wait.

The arguments of the macros are not evaluated in a build without `ENABLE_TIMESAVER`.

A program that ends without `finish` ends normally. Its trace is cut off but can be opened.

## Live

If nobody listens there and Timesaver is installed, `start_live` starts its measuring in the background, unless the
user has switched that off.

`start_live(port = 47800)` connects to `trace-app live` on 127.0.0.1 only. It never fails because
no viewer is there: the background thread tries once a second (at most 0.2 s each time), and
threads record only while a viewer is connected. A viewer that goes away costs the program
nothing; a new one gets a complete trace from then on. `finish` may wait up to 1 s for a viewer
that stopped taking data. `is_connected()` says whether a viewer is there now.

## Tests

`crates/trace-cpp` compiles test programs with the C++ compiler the `cc` crate finds (warnings as
errors) and runs them from `cargo test`: byte equality with the Rust writer, several threads,
overflow, no allocation, live streaming and reconnecting, and a build without `ENABLE_TIMESAVER`.
