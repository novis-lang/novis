//! The data types of RFC 4251 § 5: `byte`, `boolean`, `uint32`, `string`, `mpint` and
//! `name-list`, written into a growing buffer and read from a borrowed one.
//!
//! A read past the end is an [`Error::Protocol`], never a panic, because every byte a
//! [`Reader`] sees came from the peer.

use crate::Error;

/// Writes the RFC 4251 data types into a buffer.
#[derive(Default)]
pub(crate) struct Writer(pub(crate) Vec<u8>);

impl Writer {
    pub(crate) fn new() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn byte(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }

    pub(crate) fn boolean(&mut self, value: bool) -> &mut Self {
        self.byte(u8::from(value))
    }

    pub(crate) fn uint32(&mut self, value: u32) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub(crate) fn uint64(&mut self, value: u64) -> &mut Self {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub(crate) fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    /// A length-prefixed byte string.
    ///
    /// # Panics
    ///
    /// Never for a packet this crate builds: every one is bounded by [`crate::MAX_PACKET`].
    pub(crate) fn string(&mut self, bytes: &[u8]) -> &mut Self {
        let len = u32::try_from(bytes.len()).expect("an SSH string is under 4 GiB");
        self.uint32(len).raw(bytes)
    }

    pub(crate) fn name_list(&mut self, names: &[&str]) -> &mut Self {
        self.string(names.join(",").as_bytes())
    }

    /// `bytes` as an unsigned big-endian integer: leading zeros are dropped, and a zero
    /// byte is added when the top bit is set, so the number is not read as negative.
    pub(crate) fn mpint(&mut self, bytes: &[u8]) -> &mut Self {
        let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
        let digits = &bytes[start..];
        if digits.first().is_some_and(|&b| b & 0x80 != 0) {
            let len = u32::try_from(digits.len() + 1).expect("an SSH mpint is under 4 GiB");
            self.uint32(len).byte(0).raw(digits)
        } else {
            self.string(digits)
        }
    }
}

/// Reads the RFC 4251 data types from bytes the peer sent.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.bytes.len() < n {
            return Err(Error::Protocol(
                "a message ends before its last field".into(),
            ));
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    pub(crate) fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn boolean(&mut self) -> Result<bool, Error> {
        Ok(self.byte()? != 0)
    }

    pub(crate) fn uint32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn raw(&mut self, n: usize) -> Result<&'a [u8], Error> {
        self.take(n)
    }

    pub(crate) fn uint64(&mut self) -> Result<u64, Error> {
        let b = self.take(8)?;
        let mut word = [0_u8; 8];
        word.copy_from_slice(b);
        Ok(u64::from_be_bytes(word))
    }

    /// Every byte not yet read.
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.bytes)
    }

    pub(crate) fn string(&mut self) -> Result<&'a [u8], Error> {
        let len = self.uint32()? as usize;
        self.take(len)
    }

    pub(crate) fn utf8(&mut self) -> Result<&'a str, Error> {
        std::str::from_utf8(self.string()?)
            .map_err(|_| Error::Protocol("a text field is not UTF-8".into()))
    }

    pub(crate) fn name_list(&mut self) -> Result<Vec<&'a str>, Error> {
        let text = self.utf8()?;
        Ok(if text.is_empty() {
            Vec::new()
        } else {
            text.split(',').collect()
        })
    }

    /// A non-negative `mpint`, as its big-endian digits with no leading zero.
    pub(crate) fn mpint(&mut self) -> Result<&'a [u8], Error> {
        let bytes = self.string()?;
        if bytes.first().is_some_and(|&b| b & 0x80 != 0) {
            return Err(Error::Protocol(
                "a number that must be positive is negative".into(),
            ));
        }
        let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
        Ok(&bytes[start..])
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{Reader, Writer};

    #[test]
    fn an_mpint_with_its_top_bit_set_gets_a_zero_byte_and_reads_back() {
        let mut w = Writer::new();
        w.mpint(&[0, 0, 0x80, 1]).mpint(&[0x7f]).mpint(&[0, 0]);
        assert_eq!(w.0, [0, 0, 0, 3, 0, 0x80, 1, 0, 0, 0, 1, 0x7f, 0, 0, 0, 0]);
        let mut r = Reader::new(&w.0);
        assert_eq!(r.mpint().unwrap(), [0x80, 1]);
        assert_eq!(r.mpint().unwrap(), [0x7f]);
        assert_eq!(r.mpint().unwrap(), [] as [u8; 0]);
        assert!(r.is_empty());
    }

    #[test]
    fn a_string_longer_than_its_message_is_an_error() {
        assert!(Reader::new(&[0, 0, 0, 9, 1]).string().is_err());
    }
}
