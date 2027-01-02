# Measuring in the background

`timesaver --collect` runs without a window and measures every program that has Timesaver built in. It listens on
`127.0.0.1:47800`, like the live view. One runs per user; a second one ends at once with exit code 0.
`timesaver --collect-stop` ends it and waits until the files are written. It ends with 0, also if none was running.
It is started by the Timesaver window, by Creative Hub when it starts a program, and by a measured program itself, if
nobody listens on the usual port when it begins its live session. A program looks for `%LOCALAPPDATA%\Timesaver\timesaver.exe`
or `/opt/timesaver/timesaver`, and does it once per session. It does not start with the computer.
End it before you replace the program: on Windows a running program cannot be replaced.

While a Timesaver window shows "Live" (or `trace-app live` runs), that has the port, and programs connect again by
themselves. It passes everything on to the collector, which writes in `collect.port` where it listens. So a run is
split into several lines, but only the moments of changing over are missing. Programs that connected to "Live" before the
collector was started are only measured from their next connection on.

## Files
They are in the folder of the recordings: `%LOCALAPPDATA%\TimesaverRecordings` on Windows,
`$XDG_STATE_HOME/timesaver/recordings` on Linux (`~/.local/state/...` if not set).

- `measurements.jsonl`: one line of JSON per run, oldest first. At most 500 runs and 1 MB; the oldest go first.
- `summary.md`: the newest build of every program, to paste into a chat.
- `NAME-stutter-DATE_TIME-UTC-85ms-5.2x.trace`: a short recording of one of the worst stutters, see below. The
  `.markers.csv` next to it marks the place.
- `reports/Program-NAME.md`: a report about the newest build of a program, written after each new stutter or sudden end. A sudden
  end names the steps that were still going on. If the name of the program has other signs than letters, digits, `-` and `_`, or is
  very long, a short checksum follows, so that similar names do not share a file.
- `reports/sent.json`: what was sent when, and the last error.
- `collect.off`: while this file exists, nothing is measured. The switches in Timesaver ("Settings") and Creative Hub
  create and delete it, and the one who creates it also calls `--collect-stop`.
- `measurements.unread.jsonl`: an older list that could not be read, kept so that nothing is lost.
- `collect.lock`, `port.lock`, `live.lock`, `collect.port`, `collect.stop`: how the collector and the windows find each other. Leave them alone.

Both lists are replaced as a whole when a program starts or ends, and at most once a minute while programs run.
All of them contain the names that programs give to their zones, frames and threads, their times, the values of
counters, and the name and build of the program. There are no paths and no contents.

## Sending reports
If the user has connected a repository, the collector writes a report that has changed to `Reports/Program-NAME.md`
there, at most once in 24 hours per program. Before that it asks GitHub whether the repository is private, and sends nothing
if not. After an error it waits an hour. The connection is in `reports.json` next to the settings of Timesaver.
Recordings are never sent.

## A line of `measurements.jsonl`
Fields may be added, but never change their meaning. Times ending in `_ms` are milliseconds.

| Field | Meaning |
|---|---|
| `program`, `build` | what the program calls itself; empty if it does not tell |
| `started` | when it connected, UTC. A program that comes back from the live view begins a new line |
| `seconds` | from the first to the last event |
| `connected_seconds` | how long the program was connected. Longer than `seconds` if nothing was measured at the end, for example because the program draws only when something changes. Missing in lines before 2027 |
| `open` | after a sudden end, the zones that had begun and not ended, per `thread`: `zones`, outermost first. At most 20 threads, the step that began last first, and of very deep ones the first and the last steps with `…` between. Steps that began before the measuring was connected are missing. What happened in the last moment (up to about 0.25 s) may be missing. Missing in lines before 2027 |
| `end` | `running`, `clean`, `sudden` (crash or killed), `damaged`, `live_view` (a live view took over, or the one that passed it on was closed), `measuring_stopped`, `unknown` (the collector itself was killed) |
| `lost_events` | events lost because a buffer of the program was full |
| `frames` | per thread and series: `thread`, `series`, `count`, `time_ms`, `work_ms`, `worst` |
| `frames[].time_ms` | `average`, `p95`, `p99`, `longest` from one frame mark to the next, with waiting |
| `frames[].work_ms` | the same for the part spent in zones of that thread; `null` without zones |
| `frames[].worst` | the five frames with the most work: `at_seconds` after the first event, `time_ms`, `work_ms`, `zones` |
| `zones` | the ten names with the most own time: `name`, `own_ms` (without the zones inside), `total_ms`, `count`, `longest_ms` |

`p95` and `p99` are up to 3 % too high, because durations are counted in steps. The rest is exact.

For a program that draws only when something changes, `time_ms` includes the breaks. Look at `work_ms` there, and for
audio blocks too: they always come at the same distance.

## Recordings of stutters
A frame is a stutter if its work (the time in zones of the thread that marks it) is more than there was time for:
- more than the usual time from one frame mark to the next (the median, at most 50 ms), and
- more than twice the usual work, for programs that run as fast as they can, and
- at least 2 ms. The first 100 frames of a run never count, because a start is always slow.

So frames without zones, and waiting outside of zones, are never stutters.

The collector always has the last 15 seconds of every program in memory (at most 8 MB, compressed; up to 32 MB for the second
after a stutter). A program that measures so much that nothing is left of a stutter gets no recording, only numbers. After a stutter it
writes the 2 seconds before it and 1 second after it as a normal `.trace` file. The name tells the work in milliseconds
and how many times the limit that is. Each program keeps the five worst; a new build, and files older than 7 days, make
room first. "Save…" keeps a copy for good. All programs together keep 30. Timesaver lists them under "Recordings".
