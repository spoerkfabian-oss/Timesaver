//! Numbers that are part of the file format. Only ever append to these lists.

/// Files with a higher major version cannot be read by this version.
pub const FORMAT_MAJOR: u16 = 1;
/// Raised when something is added that older versions can safely ignore.
pub const FORMAT_MINOR: u16 = 1;
/// Longer texts are shortened when they are written.
pub const MAX_TEXT_BYTES: usize = 4096;

/// First bytes of every trace. Like PNG, it reveals transfers that changed line endings.
pub(crate) const MAGIC: [u8; 8] = *b"\x89TRC\r\n\x1a\n";
/// Header size of this version: magic, major, minor, header length.
pub(crate) const HEADER_LEN: u32 = 16;
/// Larger headers are treated as damage.
pub(crate) const MAX_HEADER_LEN: u32 = 4096;

/// Tag, codec, flags, stored length, raw length, checksum.
pub(crate) const CHUNK_HEADER_LEN: usize = 16;
/// The checksum covers this many bytes of the chunk header, followed by the stored bytes.
pub(crate) const CHECKED_HEADER_LEN: usize = 12;
/// Upper limit for the size of a chunk, both stored and raw.
pub(crate) const MAX_CHUNK_LEN: u32 = 16 * 1024 * 1024;
/// A reader that does not know this chunk's tag must refuse the trace.
pub(crate) const FLAG_REQUIRED: u8 = 1;

pub(crate) mod tag {
    pub(crate) const STRINGS: u16 = 1;
    pub(crate) const THREADS: u16 = 2;
    pub(crate) const EVENTS: u16 = 3;
    pub(crate) const END: u16 = 4;
    pub(crate) const PROGRAM: u16 = 5;
}

pub(crate) mod codec {
    pub(crate) const RAW: u8 = 0;
    pub(crate) const LZ4_BLOCK: u8 = 1;
}

pub(crate) mod kind {
    pub(crate) const ZONE_BEGIN: u8 = 1;
    pub(crate) const ZONE_END: u8 = 2;
    pub(crate) const FRAME_MARK: u8 = 3;
    pub(crate) const COUNTER: u8 = 4;
    /// Readers must refuse a trace with an unknown kind from here on.
    pub(crate) const FIRST_REQUIRED: u8 = 128;
}

/// Marks a stored colour as present; the lower 24 bits are red, green, blue.
pub(crate) const COLOR_PRESENT: u32 = 0x0100_0000;
