//! Deterministic `DATA` (`0x20`) / `REPAIR` (`0x21`) binary payload encoding
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §11).
//!
//! Unlike every other payload in this crate, this is not CBOR: docs/03 §11 defines a fixed
//! 16-byte offset table followed by the raw symbol bytes, so the codec here is plain
//! big-endian field reads/writes, matching the style already used for the 41-byte `KEY_CONFIRM`
//! plaintext in `otx-crypto`.

/// Byte length of the fixed prefix before the symbol bytes (`docs/03` §11 offsets 0-15).
const DATA_SYMBOL_HEADER_LEN: usize = 16;

/// No forward error correction; the symbol is the block's plaintext directly (`docs/19` FEC
/// scheme registry, matching `ManifestPayload`'s `FecSpec::wire_id` numbering).
pub const FEC_SCHEME_NONE: u16 = 0;
/// `RaptorQ` (RFC 6330) forward error correction (`docs/19` FEC scheme registry).
pub const FEC_SCHEME_RAPTORQ: u16 = 1;

/// One `DATA`/`REPAIR` frame's plaintext payload (`docs/03` §11).
///
/// A single FEC symbol plus enough context — block index, encoding symbol ID, FEC scheme, and
/// the block's true logical length — for the receiver to route and decode it without consulting
/// any other frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSymbolPayload {
    /// Which block within the transformed stream this symbol belongs to.
    pub block_index: u32,
    /// For a `DATA` frame, identifies a systematic source symbol; for a `REPAIR` frame,
    /// identifies a generated repair symbol (`docs/03` §11).
    pub encoding_symbol_id: u32,
    /// The FEC scheme this symbol was produced under ([`FEC_SCHEME_NONE`]/[`FEC_SCHEME_RAPTORQ`],
    /// or a future scheme this codec does not interpret further).
    pub fec_scheme_id: u16,
    /// This block's true logical length before any symbol-size padding, needed to truncate the
    /// recovered block to its real length.
    pub source_block_logical_length: u32,
    /// The symbol payload itself.
    pub symbol: Vec<u8>,
}

/// Errors validating, encoding, or decoding a [`DataSymbolPayload`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DataSymbolError {
    /// Fewer bytes are present than the fixed 16-byte prefix requires.
    #[error("DATA/REPAIR payload is shorter than the 16-byte fixed prefix")]
    Truncated,
    /// The declared `symbol length` field did not match the actual trailing byte count.
    #[error("declared symbol length {declared} does not match the {actual} trailing bytes")]
    LengthMismatch {
        /// The `symbol length` field's declared value.
        declared: u16,
        /// The number of bytes actually present after the fixed prefix.
        actual: usize,
    },
    /// `symbol` exceeds the 16-bit `symbol length` field's range.
    #[error("symbol length {0} exceeds the 16-bit wire field")]
    SymbolTooLarge(usize),
}

impl DataSymbolPayload {
    /// Encodes this payload as the fixed 16-byte prefix followed by `symbol`.
    ///
    /// # Errors
    /// Returns [`DataSymbolError::SymbolTooLarge`] if `symbol.len()` does not fit a 16-bit field
    /// (it always does in practice: `docs/03` §2 caps a whole frame, header included, at 4096
    /// bytes).
    pub fn encode(&self) -> Result<Vec<u8>, DataSymbolError> {
        let symbol_len = u16::try_from(self.symbol.len())
            .map_err(|_| DataSymbolError::SymbolTooLarge(self.symbol.len()))?;

        let mut out = Vec::with_capacity(DATA_SYMBOL_HEADER_LEN + self.symbol.len());
        out.extend_from_slice(&self.block_index.to_be_bytes());
        out.extend_from_slice(&self.encoding_symbol_id.to_be_bytes());
        out.extend_from_slice(&symbol_len.to_be_bytes());
        out.extend_from_slice(&self.fec_scheme_id.to_be_bytes());
        out.extend_from_slice(&self.source_block_logical_length.to_be_bytes());
        out.extend_from_slice(&self.symbol);
        Ok(out)
    }

    /// Decodes a `DATA`/`REPAIR` payload from its fixed binary layout.
    ///
    /// # Errors
    /// Returns [`DataSymbolError::Truncated`] if `bytes` is shorter than the fixed prefix, or
    /// [`DataSymbolError::LengthMismatch`] if the declared symbol length does not match the
    /// trailing byte count.
    pub fn decode(bytes: &[u8]) -> Result<Self, DataSymbolError> {
        let block_index_bytes = bytes.get(0..4).ok_or(DataSymbolError::Truncated)?;
        let esi_bytes = bytes.get(4..8).ok_or(DataSymbolError::Truncated)?;
        let symbol_len_bytes = bytes.get(8..10).ok_or(DataSymbolError::Truncated)?;
        let fec_scheme_bytes = bytes.get(10..12).ok_or(DataSymbolError::Truncated)?;
        let logical_len_bytes = bytes.get(12..16).ok_or(DataSymbolError::Truncated)?;
        let trailing = bytes
            .get(DATA_SYMBOL_HEADER_LEN..)
            .ok_or(DataSymbolError::Truncated)?;

        let symbol_len = u16_from_be(symbol_len_bytes);
        if usize::from(symbol_len) != trailing.len() {
            return Err(DataSymbolError::LengthMismatch {
                declared: symbol_len,
                actual: trailing.len(),
            });
        }

        Ok(Self {
            block_index: u32_from_be(block_index_bytes),
            encoding_symbol_id: u32_from_be(esi_bytes),
            fec_scheme_id: u16_from_be(fec_scheme_bytes),
            source_block_logical_length: u32_from_be(logical_len_bytes),
            symbol: trailing.to_vec(),
        })
    }
}

/// Reads a 2-byte big-endian field. `slice` is always exactly 2 bytes here (sliced by fixed
/// offsets above), so the fallback below is unreachable in practice; it exists only so this stays
/// panic-free if that invariant is ever violated.
fn u16_from_be(slice: &[u8]) -> u16 {
    u16::from_be_bytes(slice.try_into().unwrap_or([0, 0]))
}

/// Reads a 4-byte big-endian field. See [`u16_from_be`] for the fallback rationale.
fn u32_from_be(slice: &[u8]) -> u32 {
    u32::from_be_bytes(slice.try_into().unwrap_or([0, 0, 0, 0]))
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{DataSymbolError, DataSymbolPayload, FEC_SCHEME_NONE, FEC_SCHEME_RAPTORQ};

    fn sample() -> DataSymbolPayload {
        DataSymbolPayload {
            block_index: 7,
            encoding_symbol_id: 42,
            fec_scheme_id: FEC_SCHEME_RAPTORQ,
            source_block_logical_length: 262_144,
            symbol: vec![0xAB; 128],
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let payload = sample();
        let bytes = payload.encode().expect("valid payload encodes");
        assert_eq!(bytes.len(), 16 + 128);
        let decoded = DataSymbolPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, payload);
    }

    #[test]
    fn empty_symbol_round_trips() {
        let payload = DataSymbolPayload {
            symbol: Vec::new(),
            fec_scheme_id: FEC_SCHEME_NONE,
            ..sample()
        };
        let bytes = payload.encode().expect("valid payload encodes");
        assert_eq!(bytes.len(), 16);
        let decoded = DataSymbolPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, payload);
    }

    #[test]
    fn decode_rejects_truncated_prefix() {
        assert_eq!(
            DataSymbolPayload::decode(&[0u8; 15]),
            Err(DataSymbolError::Truncated)
        );
    }

    #[test]
    fn decode_rejects_declared_length_mismatch() {
        let payload = sample();
        let mut bytes = payload.encode().expect("valid payload encodes");
        bytes.push(0xFF); // one extra byte beyond the declared symbol length
        assert_eq!(
            DataSymbolPayload::decode(&bytes),
            Err(DataSymbolError::LengthMismatch {
                declared: 128,
                actual: 129
            })
        );
    }

    #[test]
    fn fields_are_big_endian_at_their_documented_offsets() {
        let payload = DataSymbolPayload {
            block_index: 0x0102_0304,
            encoding_symbol_id: 0x0506_0708,
            fec_scheme_id: 0x090A,
            source_block_logical_length: 0x0B0C_0D0E,
            symbol: vec![0x11, 0x22],
        };
        let bytes = payload.encode().expect("valid payload encodes");
        assert_eq!(&bytes[0..4], [0x01, 0x02, 0x03, 0x04]);
        assert_eq!(&bytes[4..8], [0x05, 0x06, 0x07, 0x08]);
        assert_eq!(&bytes[8..10], [0x00, 0x02]); // symbol length = 2
        assert_eq!(&bytes[10..12], [0x09, 0x0A]);
        assert_eq!(&bytes[12..16], [0x0B, 0x0C, 0x0D, 0x0E]);
        assert_eq!(&bytes[16..18], [0x11, 0x22]);
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::DataSymbolPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The DATA/REPAIR decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = DataSymbolPayload::decode(&bytes);
        }
    }
}
