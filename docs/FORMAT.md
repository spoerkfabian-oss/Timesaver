# The `.trace` format, version 1

A trace is a header followed by chunks. Files and the live connection use the same bytes.
Numbers are little-endian. `varint` is unsigned LEB128 (7 bits per byte, lowest first, at most 64
bits). `text` is a `varint` byte length followed by UTF-8. Times are nanoseconds since the start.

## Header (16 bytes)

| Field | Type | Meaning |
|---|---|---|
| magic | 8 bytes | `89 54 52 43 0D 0A 1A 0A` |
| major | u16 | 1. Readers refuse a higher number. |
| minor | u16 | 0. Higher numbers only add things that can be ignored. |
| header length | u32 | 16 to 4096. Readers skip bytes they do not know. |

## Chunk (16 bytes, then the stored bytes)

| Field | Type | Meaning |
|---|---|---|
| tag | u16 | see below |
| codec | u8 | 0 = raw, 1 = LZ4 block. Raw is always allowed. |
| flags | u8 | bit 0 = required: a reader that does not know the tag must refuse the trace |
| stored length | u32 | at most 16 MiB |
| raw length | u32 | at most 16 MiB; equals the stored length for raw chunks |
| checksum | u32 | CRC-32 (as in zip) of the 12 bytes above and the stored bytes |

Unknown chunks are skipped, unless they are marked as required.

| Tag | Chunk | Content |
|---|---|---|
| 1 | Strings | records: `varint` length, then `varint` id, `text`, `u32` colour (0 = none, else `0x01RRGGBB`) |
| 2 | Threads | records: `varint` length, then `varint` id, `text` name |
| 3 | Events | `varint` thread id, `varint` base time, `varint` dropped count, then event records |
| 4 | End | `varint` end time. The last chunk of a properly finished trace. |

Strings and threads come before the events that use them. They may be repeated.
Ids are at most 32 bits. The dropped count covers the time since the thread's previous chunk.

## Event record

`u8` kind, `varint` payload length, payload. The payload always starts with a `varint`: the
nanoseconds since the event before it (since the base time for the first one).

| Kind | Event | Rest of the payload |
|---|---|---|
| 1 | Zone begins | `varint` name (string id) |
| 2 | Innermost zone ends | – |
| 3 | Frame mark | `varint` name of the frame series |
| 4 | Counter | `varint` name, `f64` value |

Unknown kinds are skipped, but their time still counts.

## Changing the format
- New fields go at the end of a record. Readers ignore bytes they do not know and use a default
  when the field is missing. New chunks and kinds get new numbers. Raise `minor`.
- Numbers are never reused or given a new meaning.
- Anything else needs a new `major`, and the owner's decision.

## Damaged and cut-off traces
A trace without an End chunk was cut off, for example by a crash. Readers keep every complete
chunk and warn the user. They stop at the first chunk with a wrong checksum.
