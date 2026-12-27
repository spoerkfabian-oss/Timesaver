# Measuring in the background

`timesaver --collect` runs without a window and measures every program that has Timesaver built in. It listens on
`127.0.0.1:47800`, like the live view. One runs per user; a second one ends at once with exit code 0.
`timesaver --collect-stop` ends it and waits until the files are written. It ends with 0, also if none was running.
End it before you replace the program: on Windows a running program cannot be replaced.

While a Timesaver window shows "Live" (or `trace-app live` runs), the collector lets go of the port. Programs connect
to the live view by themselves with the next thing they measure, and go back afterwards.

## Files
They are in the folder of the recordings: `%LOCALAPPDATA%\TimesaverRecordings` on Windows,
`$XDG_STATE_HOME/timesaver/recordings` on Linux (`~/.local/state/...` if not set).

- `measurements.jsonl`: one line of JSON per run, oldest first. At most 500 runs and 1 MB; the oldest go first.
- `summary.md`: the newest build of every program, to paste into a chat.
- `measurements.unread.jsonl`: an older list that could not be read, kept so that nothing is lost.
- `collect.lock`, `port.lock`, `live.lock`, `collect.stop`: how the collector and the windows find each other. Leave them alone.

Both files are replaced as a whole when a program starts or ends, and at most once a minute while programs run.
They contain the names that programs give to their zones, frames and threads, and nothing else of the user's work.

## A line of `measurements.jsonl`
Fields may be added, but never change their meaning. Times ending in `_ms` are milliseconds.

| Field | Meaning |
|---|---|
| `program`, `build` | what the program calls itself; empty if it does not tell |
| `started` | when it connected, UTC. A program that comes back from the live view begins a new line |
| `seconds` | from the first to the last event |
| `end` | `running`, `clean`, `sudden` (crash or killed), `damaged`, `live_view` (a live view took over), `measuring_stopped`, `unknown` (the collector itself was killed) |
| `lost_events` | events lost because a buffer of the program was full |
| `frames` | per thread and series: `thread`, `series`, `count`, `time_ms`, `work_ms`, `worst` |
| `frames[].time_ms` | `average`, `p95`, `p99`, `longest` from one frame mark to the next, with waiting |
| `frames[].work_ms` | the same for the part spent in zones of that thread; `null` without zones |
| `frames[].worst` | the five frames with the most work: `at_seconds` after the first event, `time_ms`, `work_ms`, `zones` |
| `zones` | the ten names with the most own time: `name`, `own_ms` (without the zones inside), `total_ms`, `count`, `longest_ms` |

`p95` and `p99` are up to 3 % too high, because durations are counted in steps. The rest is exact.

For a program that draws only when something changes, `time_ms` includes the breaks. Look at `work_ms` there, and for
audio blocks too: they always come at the same distance.
