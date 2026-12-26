# The `.trace` format, version 1

A trace is a header followed by chunks. Files and the live connection use the same bytes.
Numbers are little-endian. `varint` is unsigned LEB128 (7 bits per byte, lowest first, at most 64
bits). `text` is a `varint` byte length followed by UTF-8. Times are nanoseconds since the start.

A text has at most 4096 bytes. Readers shorten longer ones.

## Header (16 bytes)

| Field | Type | Meaning |
|---|---|---|
| magic | 8 bytes | `89 54 52 43 0D 0A 1A 0A` |
| major | u16 | 1. Readers refuse a higher number. |
| minor | u16 | 1. Higher numbers only add things that can be ignored. |
| header length | u32 | 16 to 4096. Readers skip bytes they do not know. |

## Chunk (16 bytes, then the stored bytes)

| Field | Type | Meaning |
|---|---|---|
| tag | u16 | see below |
| codec | u8 | 0 = raw, 1 = LZ4 block. Raw is always allowed. |
| flags | u8 | bit 0 = required: a reader that does not know the tag must refuse the trace. Write 0 for the other bits; readers ignore them. |
| stored length | u32 | at most 16 MiB |
| raw length | u32 | at most 16 MiB; equals the stored length for raw chunks |
| checksum | u32 | CRC-32 (as in zip) of the 12 bytes above and the stored bytes |

Unknown chunks are skipped, unless they are marked as required.
An unknown codec on a known chunk means that the reader is too old for the trace.

| Tag | Chunk | Content |
|---|---|---|
| 1 | Strings | records: `varint` length, then `varint` id, `text`, `u32` colour (0 = none, else `0x01RRGGBB`) |
| 2 | Threads | records: `varint` length, then `varint` id, `text` name |
| 3 | Events | `varint` thread id, `varint` base time, `varint` dropped count, then event records |
| 4 | End | `varint` end time. The last chunk of a properly finished trace. |
| 5 | Program | `text` name, `text` build (may be empty). Since 1.1. The first chunk, at most one per trace; older traces do not have it. |

### Ids and names
- Ids are at most 32 bits. The writer counts them up itself; never use addresses or the thread
  numbers of the operating system. The id of a finished thread is not used again.
- Strings and threads come before the events that use them. They may be repeated; the last
  definition of an id counts.
- Several string ids may have the same text. Zones, frame series and counters with the same text
  are the same thing to the user, so readers group by text.
  Frame marks of different threads are separate series, even with the same text.

### Events
- The chunks of one thread are in time order. Chunks of different threads may be mixed freely.
- Zones may stay open across chunks. A zone without an end lasts until the end of the trace. An
  end without a begin is ignored (its begin was before the start of a live connection).
- The dropped count covers the time since the thread's previous chunk. A zone lost with both its
  begin and its end counts as 1. A writer must never drop only one of the two.
- A chunk may have a dropped count and no events. Its base time then means nothing.

## Event record

`u8` kind, `varint` payload length, payload. The payload always starts with a `varint`: the
nanoseconds since the event before it (since the base time for the first one). It cannot be
negative: if the clock went backwards, write 0.

| Kind | Event | Rest of the payload |
|---|---|---|
| 1 | Zone begins | `varint` name (string id) |
| 2 | Innermost zone ends | – |
| 3 | Frame mark | `varint` name of the frame series |
| 4 | Counter | `varint` name, `f64` value |

Unknown kinds up to 127 are skipped, but their time still counts. A reader must refuse a trace
with an unknown kind from 128 on.

## Changing the format
- New fields go at the end of a record. Readers ignore bytes they do not know and use a default
  when the field is missing. New chunks and kinds get new numbers. Raise `minor`.
- A new kind that starts or ends zones, or changes what other events mean, must be 128 or higher.
  More data about a zone goes at the end of the payload of kind 1.
- Numbers are never reused or given a new meaning.
- Anything else needs a new `major`, and the owner's decision.

## Crash memory
Programs can keep their last seconds in files, which stay if the program crashes. Everybody uses the
same folder: `%LOCALAPPDATA%\TimesaverRecordings`, on Linux `$XDG_STATE_HOME/timesaver/recordings`
(normally `~/.local/state/timesaver/recordings`).

- A recording has the id `SECONDS-PROCESS-NUMBER`: seconds since 1970, process id and a running number,
  all decimal without leading zeros.
- Its parts are the files `ID.N.trace`, with N counting up. Each is a whole trace with its own names and
  threads. Ids mean the same in all parts of a recording. All parts but the last have an End chunk.
- A part begins with a "zone begins" event for every zone that is open at that time. A reader that joins the
  parts leaves these out, because the part before has them already.
- The program deletes the oldest parts while it runs. After a gap in the numbers only the later parts count.
- While the program runs it holds an exclusive lock on the file `ID.lock` (`flock`, on Windows `LockFileEx`).
  Nobody else may change or delete such a recording.
- After a proper end the program deletes its recording. So what is left without a lock belongs to a crash, or
  was kept on purpose; then the last part has an End chunk too.
- Every program that starts deletes the recordings that were written longest ago, until at most 20 with 1 GiB
  together are left. Those with an End chunk in the last part are counted apart from those without.

## Markers
The places that a user has marked are not part of the trace, so opening a trace never changes it. They are in
`NAME.markers.csv` next to `NAME.trace`: UTF-8 with a byte order mark, one title row, columns separated by
semicolons (readers also take commas and tabs). Readers find columns by their titles: `Name` and
`Exact start` are needed, `Exact duration` (0 without it) and `Colour` (`#RRGGBB`) are optional. Times are whole
nanoseconds like `1500000 ns`; the unit may be missing. Other columns are ignored, and are lost as soon as
somebody changes the markers in the window. At most 1000 markers
and 1 MiB. A list that cannot be read is never overwritten: if another recording is saved under
that name, the old list becomes `NAME.markers.old1.csv`.

## Damaged and cut-off traces
A trace without an End chunk was cut off, for example by a crash. Readers keep every complete
chunk and warn the user. They stop at the first chunk with a wrong checksum, an impossible size or
impossible content. Damage to a length can look like a cut-off trace.
