//! Reading and writing of the basic values: little-endian numbers, varints (LEB128) and texts.

use crate::layout::MAX_TEXT_BYTES;

/// The bytes do not form a valid value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Malformed;

/// Appends `value` in 1 to 10 bytes; small numbers take fewer bytes.
pub(crate) fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Appends a text with its length in front.
pub(crate) fn put_text(out: &mut Vec<u8>, text: &str) {
    put_varint(out, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

/// Reads values from the front of a byte slice. Never reads past its end.
#[derive(Clone, Copy)]
pub(crate) struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub(crate) fn bytes(&mut self, len: u64) -> Result<&'a [u8], Malformed> {
        let len = usize::try_from(len).map_err(|_| Malformed)?;
        let (taken, rest) = self.rest.split_at_checked(len).ok_or(Malformed)?;
        self.rest = rest;
        Ok(taken)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], Malformed> {
        let (taken, rest) = self.rest.split_first_chunk().ok_or(Malformed)?;
        self.rest = rest;
        Ok(*taken)
    }

    pub(crate) fn varint(&mut self) -> Result<u64, Malformed> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let [byte] = self.array()?;
            let bits = u64::from(byte & 0x7f);
            if shift == 63 && bits > 1 {
                return Err(Malformed);
            }
            value |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(Malformed)
    }

    /// A varint that must fit into an id.
    pub(crate) fn id(&mut self) -> Result<u32, Malformed> {
        u32::try_from(self.varint()?).map_err(|_| Malformed)
    }

    /// A text. Bytes that are not UTF-8 are replaced instead of failing. Too long texts, which
    /// only other writers make, are shortened.
    pub(crate) fn text(&mut self) -> Result<String, Malformed> {
        let len = self.varint()?;
        let mut text = String::from_utf8_lossy(self.bytes(len)?).into_owned();
        text.truncate(text.floor_char_boundary(MAX_TEXT_BYTES));
        text.shrink_to_fit();
        Ok(text)
    }

    /// A part with its length in front; a reader may ignore bytes at its end.
    pub(crate) fn record(&mut self) -> Result<Cursor<'a>, Malformed> {
        let len = self.varint()?;
        Ok(Cursor::new(self.bytes(len)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_survive_a_round_trip() {
        for value in [
            0,
            1,
            127,
            128,
            16_383,
            16_384,
            u64::from(u32::MAX),
            u64::MAX,
        ] {
            let mut bytes = Vec::new();
            put_varint(&mut bytes, value);
            let mut cursor = Cursor::new(&bytes);
            assert_eq!(cursor.varint(), Ok(value));
            assert!(cursor.is_empty());
        }
    }

    #[test]
    fn varint_uses_the_documented_bytes() {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, 300);
        assert_eq!(bytes, [0xac, 0x02]);
    }

    #[test]
    fn bad_varints_are_rejected() {
        assert_eq!(Cursor::new(&[]).varint(), Err(Malformed));
        assert_eq!(Cursor::new(&[0x80]).varint(), Err(Malformed));
        // 11 bytes, and 10 bytes with more than 64 bits.
        assert_eq!(Cursor::new(&[0x80; 11]).varint(), Err(Malformed));
        let mut too_big = [0xff; 10];
        too_big[9] = 0x02;
        assert_eq!(Cursor::new(&too_big).varint(), Err(Malformed));
    }

    #[test]
    fn ids_and_texts_check_their_limits() {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, u64::from(u32::MAX) + 1);
        assert_eq!(Cursor::new(&bytes).id(), Err(Malformed));
        // Says 5 bytes, has 2.
        assert_eq!(Cursor::new(&[5, b'a', b'b']).text(), Err(Malformed));
        assert_eq!(
            Cursor::new(&[2, b'a', 0xff]).text().as_deref(),
            Ok("a\u{fffd}")
        );
        let mut long = Vec::new();
        put_text(&mut long, &"x".repeat(MAX_TEXT_BYTES + 1));
        let text = Cursor::new(&long).text().unwrap();
        assert_eq!(text.len(), MAX_TEXT_BYTES);
    }
}
