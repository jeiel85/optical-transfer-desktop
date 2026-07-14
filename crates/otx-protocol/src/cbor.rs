//! Canonical CBOR primitives for the constrained OTX/1 payload profile
//! (`docs/19_PAYLOAD_SCHEMAS.md` §1, `schemas/otx1.cddl`).
//!
//! Deliberately narrower than general CBOR: only definite-length unsigned integers in shortest
//! form, byte strings, UTF-8 text strings, arrays, and maps with small non-negative integer keys.
//! No floats, tags, negative integers, or indefinite-length items — exactly what every OTX/1
//! payload in `19_PAYLOAD_SCHEMAS.md` uses. Rejecting anything outside this profile on decode (not
//! just enforcing it on encode) closes a transcript-malleability gap a lenient general-purpose
//! CBOR reader would leave open: two different byte strings must never decode to values this
//! module treats as equal, since OTX/1 hashes raw HELLO bytes into the handshake transcript
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §7.4).

/// Maximum CBOR container nesting depth (`docs/19` §1).
pub const MAX_NESTING_DEPTH: usize = 8;

/// Errors from encoding or decoding within the OTX/1 canonical CBOR profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CborError {
    /// Fewer bytes remain than the item being decoded requires.
    #[error("CBOR item is truncated")]
    Truncated,
    /// An integer argument was not encoded in its shortest form.
    #[error("integer is not encoded in its shortest form")]
    NotShortestForm,
    /// An indefinite-length item was present.
    #[error("indefinite-length items are not permitted")]
    IndefiniteLength,
    /// A major type or additional-info value outside this profile was present.
    #[error("major type {0} is not permitted in this payload profile")]
    UnsupportedMajorType(u8),
    /// The decoded major type did not match what the caller expected at this position.
    #[error("expected major type {expected}, found {found}")]
    UnexpectedMajorType {
        /// The major type the caller required.
        expected: u8,
        /// The major type actually present.
        found: u8,
    },
    /// Extra bytes remained after the expected item was fully decoded.
    #[error("trailing bytes after the decoded item")]
    TrailingBytes,
    /// A length or count fell outside its field-specific bound.
    #[error("value is outside its declared bounds")]
    OutOfBounds,
    /// A text string's bytes were not valid UTF-8.
    #[error("text is not valid UTF-8")]
    InvalidUtf8,
    /// A map's keys were not integers, unique, and in strictly ascending order.
    #[error("map keys are not unique integers in strictly ascending order")]
    KeysNotCanonicalOrder,
    /// Container nesting exceeded [`MAX_NESTING_DEPTH`].
    #[error("nesting depth exceeds the maximum of {MAX_NESTING_DEPTH}")]
    NestingTooDeep,
}

/// Converts a `usize` length into the `u64` CBOR uses for argument encoding, saturating instead of
/// panicking (only reachable for lengths this profile's own bounds already forbid).
const fn length_to_u64(len: usize) -> u64 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "usize wider than u64 does not occur on any supported target"
    )]
    {
        len as u64
    }
}

fn write_header(out: &mut Vec<u8>, major: u8, argument: u64) {
    let top = major << 5;
    if argument < 24 {
        out.push(top | u8::try_from(argument).unwrap_or(0));
    } else if argument <= 0xFF {
        out.push(top | 0x18);
        out.push(u8::try_from(argument).unwrap_or(0));
    } else if argument <= 0xFFFF {
        out.push(top | 0x19);
        out.extend_from_slice(&u16::try_from(argument).unwrap_or(0).to_be_bytes());
    } else if argument <= 0xFFFF_FFFF {
        out.push(top | 0x1A);
        out.extend_from_slice(&u32::try_from(argument).unwrap_or(0).to_be_bytes());
    } else {
        out.push(top | 0x1B);
        out.extend_from_slice(&argument.to_be_bytes());
    }
}

/// Encodes an unsigned integer (CBOR major type 0).
pub fn write_uint(out: &mut Vec<u8>, value: u64) {
    write_header(out, 0, value);
}

/// Encodes a signed integer.
///
/// Non-negative values use major type 0 (unsigned); negative values use major type 1, whose
/// argument represents `-1 - value` (RFC 8949 §3.1). Used only where `19_PAYLOAD_SCHEMAS.md`
/// explicitly names a signed field (e.g. a modification timestamp or a Zstandard compression
/// level).
pub fn write_int(out: &mut Vec<u8>, value: i64) {
    if value >= 0 {
        write_header(out, 0, u64::try_from(value).unwrap_or(0));
    } else {
        // `-(value + 1)` never overflows `i64`: `value` is negative, so `value + 1` stays within
        // `i64`'s range, and negating anything except `i64::MIN` (already excluded since
        // `value + 1 > value >= i64::MIN`) is safe.
        let magnitude = u64::try_from(-(value + 1)).unwrap_or(0);
        write_header(out, 1, magnitude);
    }
}

/// Encodes a definite-length byte string (CBOR major type 2).
pub fn write_bytes(out: &mut Vec<u8>, value: &[u8]) {
    write_header(out, 2, length_to_u64(value.len()));
    out.extend_from_slice(value);
}

/// Encodes a definite-length UTF-8 text string (CBOR major type 3).
pub fn write_text(out: &mut Vec<u8>, value: &str) {
    let raw = value.as_bytes();
    write_header(out, 3, length_to_u64(raw.len()));
    out.extend_from_slice(raw);
}

/// Encodes a definite-length array header (CBOR major type 4); caller writes `len` items after.
pub fn write_array_header(out: &mut Vec<u8>, len: usize) {
    write_header(out, 4, length_to_u64(len));
}

/// Encodes a definite-length map header (CBOR major type 5); caller writes `len` key/value pairs
/// after, in strictly ascending key order.
pub fn write_map_header(out: &mut Vec<u8>, len: usize) {
    write_header(out, 5, length_to_u64(len));
}

/// A cursor over a byte slice that decodes one canonical CBOR item at a time.
#[derive(Debug, Clone, Copy)]
pub struct CborReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> CborReader<'a> {
    /// Creates a reader positioned at the start of `bytes`.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    /// Bytes not yet consumed.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    /// Errors with [`CborError::TrailingBytes`] if any bytes remain unconsumed.
    ///
    /// # Errors
    /// See above.
    pub const fn expect_exhausted(&self) -> Result<(), CborError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(CborError::TrailingBytes)
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], CborError> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + n)
            .ok_or(CborError::Truncated)?;
        self.pos += n;
        Ok(slice)
    }

    /// Reads one major-type/argument header, validating shortest-form encoding and rejecting
    /// indefinite-length markers.
    ///
    /// # Errors
    /// See [`CborError`].
    fn read_header(&mut self) -> Result<(u8, u64), CborError> {
        let first = *self.take(1)?.first().ok_or(CborError::Truncated)?;
        let major = first >> 5;
        let additional_info = first & 0x1F;
        match additional_info {
            0..=23 => Ok((major, u64::from(additional_info))),
            24 => {
                let raw = *self.take(1)?.first().ok_or(CborError::Truncated)?;
                if raw < 24 {
                    return Err(CborError::NotShortestForm);
                }
                Ok((major, u64::from(raw)))
            }
            25 => {
                let raw: [u8; 2] = self.take(2)?.try_into().map_err(|_| CborError::Truncated)?;
                let value = u64::from(u16::from_be_bytes(raw));
                if value <= 0xFF {
                    return Err(CborError::NotShortestForm);
                }
                Ok((major, value))
            }
            26 => {
                let raw: [u8; 4] = self.take(4)?.try_into().map_err(|_| CborError::Truncated)?;
                let value = u64::from(u32::from_be_bytes(raw));
                if value <= 0xFFFF {
                    return Err(CborError::NotShortestForm);
                }
                Ok((major, value))
            }
            27 => {
                let raw: [u8; 8] = self.take(8)?.try_into().map_err(|_| CborError::Truncated)?;
                let value = u64::from_be_bytes(raw);
                if value <= 0xFFFF_FFFF {
                    return Err(CborError::NotShortestForm);
                }
                Ok((major, value))
            }
            31 => Err(CborError::IndefiniteLength),
            _ => Err(CborError::UnsupportedMajorType(major)),
        }
    }

    /// Reads an unsigned integer (major type 0).
    ///
    /// # Errors
    /// See [`CborError`].
    pub fn read_uint(&mut self) -> Result<u64, CborError> {
        let (major, value) = self.read_header()?;
        if major != 0 {
            return Err(CborError::UnexpectedMajorType {
                expected: 0,
                found: major,
            });
        }
        Ok(value)
    }

    /// Reads a signed integer (major type 0 as non-negative, or major type 1 as negative per RFC
    /// 8949 §3.1: represented value `-1 - argument`).
    ///
    /// # Errors
    /// Returns [`CborError::OutOfBounds`] if the represented value does not fit `i64`, or
    /// [`CborError::UnexpectedMajorType`] for any other major type.
    pub fn read_int(&mut self) -> Result<i64, CborError> {
        let (major, value) = self.read_header()?;
        match major {
            0 => i64::try_from(value).map_err(|_| CborError::OutOfBounds),
            1 => {
                let represented = -1i128 - i128::from(value);
                i64::try_from(represented).map_err(|_| CborError::OutOfBounds)
            }
            other => Err(CborError::UnexpectedMajorType {
                expected: 0,
                found: other,
            }),
        }
    }

    /// Reads a definite-length byte string (major type 2).
    ///
    /// # Errors
    /// See [`CborError`].
    pub fn read_bytes(&mut self) -> Result<&'a [u8], CborError> {
        let (major, len) = self.read_header()?;
        if major != 2 {
            return Err(CborError::UnexpectedMajorType {
                expected: 2,
                found: major,
            });
        }
        let len = usize::try_from(len).map_err(|_| CborError::OutOfBounds)?;
        self.take(len)
    }

    /// Reads a definite-length UTF-8 text string (major type 3).
    ///
    /// # Errors
    /// See [`CborError`].
    pub fn read_text(&mut self) -> Result<&'a str, CborError> {
        let (major, len) = self.read_header()?;
        if major != 3 {
            return Err(CborError::UnexpectedMajorType {
                expected: 3,
                found: major,
            });
        }
        let len = usize::try_from(len).map_err(|_| CborError::OutOfBounds)?;
        let raw = self.take(len)?;
        core::str::from_utf8(raw).map_err(|_| CborError::InvalidUtf8)
    }

    /// Reads a definite-length array header (major type 4), returning its declared item count.
    ///
    /// # Errors
    /// See [`CborError`].
    pub fn read_array_header(&mut self) -> Result<usize, CborError> {
        let (major, len) = self.read_header()?;
        if major != 4 {
            return Err(CborError::UnexpectedMajorType {
                expected: 4,
                found: major,
            });
        }
        usize::try_from(len).map_err(|_| CborError::OutOfBounds)
    }

    /// Reads a definite-length map header (major type 5), returning its declared entry count.
    ///
    /// # Errors
    /// See [`CborError`].
    pub fn read_map_header(&mut self) -> Result<usize, CborError> {
        let (major, len) = self.read_header()?;
        if major != 5 {
            return Err(CborError::UnexpectedMajorType {
                expected: 5,
                found: major,
            });
        }
        usize::try_from(len).map_err(|_| CborError::OutOfBounds)
    }

    /// Reads one map-entry integer key, enforcing that it is strictly greater than
    /// `previous_key` (canonical ascending order, no duplicates).
    ///
    /// # Errors
    /// Returns [`CborError::KeysNotCanonicalOrder`] if the key is not strictly greater than
    /// `previous_key`.
    pub fn read_map_key_after(&mut self, previous_key: Option<u64>) -> Result<u64, CborError> {
        let key = self.read_uint()?;
        if let Some(previous) = previous_key
            && key <= previous
        {
            return Err(CborError::KeysNotCanonicalOrder);
        }
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::{CborError, CborReader, write_bytes, write_int, write_text, write_uint};

    #[test]
    fn uint_round_trips_across_all_widths() {
        for value in [
            0u64,
            23,
            24,
            0xFF,
            0x100,
            0xFFFF,
            0x1_0000,
            0xFFFF_FFFF,
            0x1_0000_0000,
        ] {
            let mut out = Vec::new();
            write_uint(&mut out, value);
            let mut reader = CborReader::new(&out);
            assert_eq!(reader.read_uint(), Ok(value));
            assert_eq!(reader.remaining(), 0);
        }
    }

    #[test]
    fn bytes_and_text_round_trip() {
        let mut out = Vec::new();
        write_bytes(&mut out, &[1, 2, 3]);
        write_text(&mut out, "hi");
        let mut reader = CborReader::new(&out);
        assert_eq!(reader.read_bytes(), Ok([1u8, 2, 3].as_slice()));
        assert_eq!(reader.read_text(), Ok("hi"));
    }

    #[test]
    fn rejects_non_shortest_form_uint() {
        // 0x18 0x05 encodes 5 using the one-byte-follows form, but 5 < 24 must use the inline
        // form, so this is not shortest-form.
        let bytes = [0x18, 0x05];
        let mut reader = CborReader::new(&bytes);
        assert_eq!(reader.read_uint(), Err(CborError::NotShortestForm));
    }

    #[test]
    fn rejects_indefinite_length() {
        let bytes = [0x5F]; // major type 2 (bytes), additional info 31 (indefinite)
        let mut reader = CborReader::new(&bytes);
        assert_eq!(reader.read_bytes(), Err(CborError::IndefiniteLength));
    }

    #[test]
    fn rejects_truncated_header() {
        let bytes = [0x19, 0x01]; // two-byte-argument marker with only one byte following
        let mut reader = CborReader::new(&bytes);
        assert_eq!(reader.read_uint(), Err(CborError::Truncated));
    }

    #[test]
    fn map_key_order_rejects_non_ascending_and_duplicate_keys() {
        let mut out = Vec::new();
        write_uint(&mut out, 2);
        let mut reader = CborReader::new(&out);
        assert_eq!(
            reader.read_map_key_after(Some(2)),
            Err(CborError::KeysNotCanonicalOrder)
        );

        let mut out2 = Vec::new();
        write_uint(&mut out2, 5);
        let mut reader2 = CborReader::new(&out2);
        assert_eq!(reader2.read_map_key_after(Some(2)), Ok(5));
    }

    #[test]
    fn int_round_trips_across_the_full_i64_range() {
        for value in [
            0i64,
            1,
            -1,
            23,
            -24,
            255,
            -256,
            i64::MAX,
            i64::MIN,
            i64::MIN + 1,
        ] {
            let mut out = Vec::new();
            write_int(&mut out, value);
            let mut reader = CborReader::new(&out);
            assert_eq!(
                reader.read_int(),
                Ok(value),
                "round trip failed for {value}"
            );
        }
    }

    #[test]
    fn negative_int_uses_major_type_one() {
        let mut out = Vec::new();
        write_int(&mut out, -1);
        // -1 encodes as major type 1, argument 0: 0x20.
        assert_eq!(out, vec![0x20]);
    }
}
