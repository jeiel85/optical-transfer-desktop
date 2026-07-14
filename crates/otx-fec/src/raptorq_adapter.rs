//! `RaptorQ` adapter implementing [`FecEncoder`]/[`FecDecoder`] for one manifest block.
//!
//! Wraps `raptorq`'s single-source-block API (`SourceBlockEncoder`/`SourceBlockDecoder`), not its
//! whole-object `Encoder`/`Decoder`: `docs/03_PROTOCOL_SPECIFICATION.md` §10 already splits a
//! transformed stream into fixed-size blocks and RaptorQ-encodes each one independently, so one
//! adapter instance always represents exactly one `RaptorQ` source block (`source_blocks = 1` in
//! the Object Transmission Information). All bounds below are validated by this module before any
//! `raptorq` call, so a malformed configuration or an adversarial encoding symbol ID is rejected
//! with [`FecError`] rather than reaching (and possibly panicking inside) `raptorq`'s internals.

use raptorq::{
    EncodingPacket, ObjectTransmissionInformation, PayloadId, SourceBlockDecoder,
    SourceBlockEncoder,
};

use crate::{DecodeStatus, FecDecoder, FecEncoder, FecError, Symbol};

/// One adapter instance always encodes a single `RaptorQ` source block.
const SOURCE_BLOCK_ID: u8 = 0;

/// RFC 6330's `K'_max`: the largest source-symbol count `RaptorQ` supports for one source block.
/// Mirrors `raptorq`'s private `systematic_constants::MAX_SOURCE_SYMBOLS_PER_BLOCK`, which the
/// crate does not export; validated here so we reject an oversized block before constructing an
/// `ObjectTransmissionInformation` (whose constructor asserts, rather than returns `Result`).
const MAX_SOURCE_SYMBOLS_PER_BLOCK: u32 = 56_403;

/// `RaptorQ`'s `PayloadId` packs the encoding symbol ID into 24 bits (RFC 6330 §3.2);
/// `raptorq::PayloadId::new` asserts `encoding_symbol_id < 2^24`.
const MAX_ENCODING_SYMBOL_ID: u32 = 1 << 24;

/// Matches `raptorq::ObjectTransmissionInformation::new`'s own assert bound (RFC 6330 errata
/// 5548).
const MAX_TRANSFER_LENGTH: u64 = 942_574_504_275;

/// `RaptorQ` forward-error-correction encoder for one manifest block.
pub struct RaptorQEncoder {
    source_packets: Vec<EncodingPacket>,
    encoder: SourceBlockEncoder,
    source_symbols: u32,
    symbol_size: u16,
}

impl RaptorQEncoder {
    /// Builds an encoder for `block`, zero-padding it to a whole number of `symbol_size`-byte
    /// symbols.
    ///
    /// # Errors
    /// Returns [`FecError::InvalidConfig`] if `symbol_size` is zero, `block` is empty, the block
    /// would require more source symbols than `RaptorQ` supports per block, or the block exceeds
    /// RFC 6330's transfer-length bound.
    pub fn new(block: &[u8], symbol_size: u16) -> Result<Self, FecError> {
        if symbol_size == 0 {
            return Err(FecError::InvalidConfig {
                reason: "symbol_size must be nonzero",
            });
        }
        if block.is_empty() {
            return Err(FecError::InvalidConfig {
                reason: "block must be nonempty",
            });
        }
        let transfer_length = u64::try_from(block.len()).unwrap_or(u64::MAX);
        if transfer_length > MAX_TRANSFER_LENGTH {
            return Err(FecError::InvalidConfig {
                reason: "block exceeds RaptorQ's maximum transfer length",
            });
        }

        let symbol_size_u64 = u64::from(symbol_size);
        let source_symbols_u64 = transfer_length.div_ceil(symbol_size_u64);
        if source_symbols_u64 > u64::from(MAX_SOURCE_SYMBOLS_PER_BLOCK) {
            return Err(FecError::InvalidConfig {
                reason: "block requires more source symbols than RaptorQ supports per block",
            });
        }
        let source_symbols =
            u32::try_from(source_symbols_u64).unwrap_or(MAX_SOURCE_SYMBOLS_PER_BLOCK);

        let padded_len =
            usize::try_from(source_symbols_u64 * symbol_size_u64).unwrap_or(usize::MAX);
        let mut padded = Vec::with_capacity(padded_len);
        padded.extend_from_slice(block);
        padded.resize(padded_len, 0);

        let config = ObjectTransmissionInformation::new(transfer_length, symbol_size, 1, 1, 1);
        let encoder = SourceBlockEncoder::new(SOURCE_BLOCK_ID, &config, &padded);
        let source_packets = encoder.source_packets();

        Ok(Self {
            source_packets,
            encoder,
            source_symbols,
            symbol_size,
        })
    }
}

impl FecEncoder for RaptorQEncoder {
    fn source_symbols(&self) -> u32 {
        self.source_symbols
    }

    fn symbol_size(&self) -> u16 {
        self.symbol_size
    }

    fn systematic(&self, esi: u32) -> Result<Symbol, FecError> {
        let out_of_range = || FecError::SymbolOutOfRange {
            esi,
            source_symbols: self.source_symbols,
        };
        if esi >= self.source_symbols {
            return Err(out_of_range());
        }
        let packet = self
            .source_packets
            .get(esi as usize)
            .ok_or_else(out_of_range)?;
        Ok(Symbol {
            encoding_symbol_id: packet.payload_id().encoding_symbol_id(),
            data: packet.data().to_vec(),
        })
    }

    fn repair(&self, esi: u32) -> Result<Symbol, FecError> {
        if esi >= MAX_ENCODING_SYMBOL_ID {
            return Err(FecError::SymbolIdOutOfBounds(esi));
        }
        let packet = self
            .encoder
            .repair_packets(esi, 1)
            .into_iter()
            .next()
            .ok_or(FecError::InvalidConfig {
                reason: "raptorq did not produce the requested repair packet",
            })?;
        let encoding_symbol_id = packet.payload_id().encoding_symbol_id();
        if encoding_symbol_id >= MAX_ENCODING_SYMBOL_ID {
            return Err(FecError::SymbolIdOutOfBounds(encoding_symbol_id));
        }
        let (_, data) = packet.split();
        Ok(Symbol {
            encoding_symbol_id,
            data,
        })
    }
}

/// `RaptorQ` forward-error-correction decoder for one manifest block.
pub struct RaptorQDecoder {
    decoder: SourceBlockDecoder,
    symbol_size: u16,
    logical_length: usize,
    decoded: Option<Vec<u8>>,
}

impl RaptorQDecoder {
    /// Builds a decoder expecting `source_symbols` systematic symbols of `symbol_size` bytes,
    /// recovering exactly `logical_length` bytes (the block's true length before symbol padding).
    ///
    /// # Errors
    /// Returns [`FecError::InvalidConfig`] if `symbol_size` or `source_symbols` is zero,
    /// `source_symbols` exceeds `RaptorQ`'s per-block limit, or `logical_length` is not consistent
    /// with requiring exactly `source_symbols` symbols of `symbol_size` bytes.
    pub fn new(
        source_symbols: u32,
        symbol_size: u16,
        logical_length: u64,
    ) -> Result<Self, FecError> {
        if symbol_size == 0 {
            return Err(FecError::InvalidConfig {
                reason: "symbol_size must be nonzero",
            });
        }
        if source_symbols == 0 {
            return Err(FecError::InvalidConfig {
                reason: "source_symbols must be nonzero",
            });
        }
        if source_symbols > MAX_SOURCE_SYMBOLS_PER_BLOCK {
            return Err(FecError::InvalidConfig {
                reason: "source_symbols exceeds RaptorQ's per-block limit",
            });
        }
        let symbol_size_u64 = u64::from(symbol_size);
        let padded_len_u64 = u64::from(source_symbols) * symbol_size_u64;
        if logical_length == 0 || logical_length > padded_len_u64 {
            return Err(FecError::InvalidConfig {
                reason: "logical_length is inconsistent with source_symbols and symbol_size",
            });
        }
        if logical_length.div_ceil(symbol_size_u64) != u64::from(source_symbols) {
            return Err(FecError::InvalidConfig {
                reason: "logical_length does not require exactly source_symbols symbols",
            });
        }

        let config = ObjectTransmissionInformation::new(padded_len_u64, symbol_size, 1, 1, 1);
        let decoder = SourceBlockDecoder::new(SOURCE_BLOCK_ID, &config, padded_len_u64);

        Ok(Self {
            decoder,
            symbol_size,
            logical_length: usize::try_from(logical_length).unwrap_or(usize::MAX),
            decoded: None,
        })
    }
}

impl FecDecoder for RaptorQDecoder {
    fn receive(&mut self, symbol: Symbol) -> Result<DecodeStatus, FecError> {
        if self.decoded.is_some() {
            return Ok(DecodeStatus::Complete);
        }
        if symbol.data.len() != usize::from(self.symbol_size) {
            return Err(FecError::SymbolLengthMismatch {
                expected: self.symbol_size,
                actual: symbol.data.len(),
            });
        }
        if symbol.encoding_symbol_id >= MAX_ENCODING_SYMBOL_ID {
            return Err(FecError::SymbolIdOutOfBounds(symbol.encoding_symbol_id));
        }

        let payload_id = PayloadId::new(SOURCE_BLOCK_ID, symbol.encoding_symbol_id);
        let packet = EncodingPacket::new(payload_id, symbol.data);
        if let Some(padded) = self.decoder.decode(std::iter::once(packet)) {
            let mut recovered = padded;
            recovered.truncate(self.logical_length);
            self.decoded = Some(recovered);
            Ok(DecodeStatus::Complete)
        } else {
            Ok(DecodeStatus::Incomplete)
        }
    }

    fn recover(&mut self) -> Result<Option<Vec<u8>>, FecError> {
        Ok(self.decoded.clone())
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{RaptorQDecoder, RaptorQEncoder};
    use crate::{DecodeStatus, FecDecoder, FecEncoder, FecError};

    fn sample_block(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| u8::try_from(i % 251).unwrap_or(0))
            .collect()
    }

    #[test]
    fn encoder_reports_expected_source_symbol_count_and_size() {
        let block = sample_block(10);
        let encoder = RaptorQEncoder::new(&block, 4).expect("valid config encodes");
        assert_eq!(encoder.source_symbols(), 3);
        assert_eq!(encoder.symbol_size(), 4);
    }

    #[test]
    fn systematic_symbols_round_trip_without_loss() {
        let block = sample_block(1000);
        let encoder = RaptorQEncoder::new(&block, 64).expect("valid config encodes");
        let mut decoder = RaptorQDecoder::new(encoder.source_symbols(), 64, block.len() as u64)
            .expect("valid config decodes");

        let mut status = DecodeStatus::Incomplete;
        for esi in 0..encoder.source_symbols() {
            let symbol = encoder.systematic(esi).expect("in-range esi");
            status = decoder.receive(symbol).expect("well-formed symbol");
        }
        assert_eq!(status, DecodeStatus::Complete);
        assert_eq!(
            decoder.recover().expect("no post-hoc error").as_deref(),
            Some(block.as_slice())
        );
    }

    #[test]
    fn decoder_recovers_from_configured_erasure_rate_using_repair_symbols() {
        let block = sample_block(5000);
        let encoder = RaptorQEncoder::new(&block, 128).expect("valid config encodes");
        let k = encoder.source_symbols();
        let mut decoder =
            RaptorQDecoder::new(k, 128, block.len() as u64).expect("valid config decodes");

        // Simulate a 30% erasure rate on systematic symbols: only deliver the ones whose ESI is
        // not a multiple of 3, then fill the gap with repair symbols instead.
        let mut delivered = 0u32;
        for esi in 0..k {
            if esi % 3 != 0 {
                let symbol = encoder.systematic(esi).expect("in-range esi");
                decoder.receive(symbol).expect("well-formed symbol");
                delivered += 1;
            }
        }
        let erased = k - delivered;

        let mut status = DecodeStatus::Incomplete;
        for repair_esi in 0..erased.max(1) + 5 {
            let symbol = encoder.repair(repair_esi).expect("repair symbol generates");
            status = decoder.receive(symbol).expect("well-formed symbol");
            if status == DecodeStatus::Complete {
                break;
            }
        }

        assert_eq!(status, DecodeStatus::Complete);
        assert_eq!(
            decoder.recover().expect("no post-hoc error").as_deref(),
            Some(block.as_slice())
        );
    }

    #[test]
    fn zero_symbol_size_is_rejected() {
        let block = sample_block(10);
        assert!(matches!(
            RaptorQEncoder::new(&block, 0),
            Err(FecError::InvalidConfig { .. })
        ));
        assert!(matches!(
            RaptorQDecoder::new(3, 0, 10),
            Err(FecError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn empty_block_is_rejected() {
        assert!(matches!(
            RaptorQEncoder::new(&[], 4),
            Err(FecError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn zero_source_symbols_is_rejected() {
        assert!(matches!(
            RaptorQDecoder::new(0, 4, 10),
            Err(FecError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn logical_length_inconsistent_with_source_symbols_is_rejected() {
        // 3 symbols of 4 bytes covers 9..=12 bytes; 20 doesn't fit, 4 needs only 1 symbol.
        assert!(matches!(
            RaptorQDecoder::new(3, 4, 20),
            Err(FecError::InvalidConfig { .. })
        ));
        assert!(matches!(
            RaptorQDecoder::new(3, 4, 4),
            Err(FecError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn oversized_source_block_is_rejected() {
        assert!(matches!(
            RaptorQDecoder::new(56_404, 4, u64::from(56_404u32) * 4),
            Err(FecError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn systematic_esi_out_of_range_is_rejected() {
        let block = sample_block(10);
        let encoder = RaptorQEncoder::new(&block, 4).expect("valid config encodes");
        assert!(matches!(
            encoder.systematic(encoder.source_symbols()),
            Err(FecError::SymbolOutOfRange { .. })
        ));
    }

    #[test]
    fn repair_esi_at_the_24_bit_boundary_is_rejected() {
        let block = sample_block(10);
        let encoder = RaptorQEncoder::new(&block, 4).expect("valid config encodes");
        assert!(matches!(
            encoder.repair(1 << 24),
            Err(FecError::SymbolIdOutOfBounds(_))
        ));
    }

    #[test]
    fn symbol_length_mismatch_is_rejected() {
        let mut decoder = RaptorQDecoder::new(3, 4, 10).expect("valid config decodes");
        let bad = crate::Symbol {
            encoding_symbol_id: 0,
            data: vec![0u8; 3],
        };
        assert!(matches!(
            decoder.receive(bad),
            Err(FecError::SymbolLengthMismatch { .. })
        ));
    }

    #[test]
    fn encoding_symbol_id_over_24_bit_limit_is_rejected_by_decoder() {
        let mut decoder = RaptorQDecoder::new(3, 4, 10).expect("valid config decodes");
        let bad = crate::Symbol {
            encoding_symbol_id: 1 << 24,
            data: vec![0u8; 4],
        };
        assert!(matches!(
            decoder.receive(bad),
            Err(FecError::SymbolIdOutOfBounds(_))
        ));
    }

    #[test]
    fn recover_returns_none_before_completion() {
        let mut decoder = RaptorQDecoder::new(3, 4, 10).expect("valid config decodes");
        assert_eq!(decoder.recover().expect("no post-hoc error"), None);
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::RaptorQDecoder;
    use crate::{FecDecoder, Symbol};

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(5_000))]

        /// The decoder must never panic on arbitrary, possibly malformed symbols, regardless of
        /// how large the caller claims the encoding symbol ID or payload to be.
        #[test]
        fn decode_never_panics_on_arbitrary_symbols(
            encoding_symbol_id in any::<u32>(),
            data in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            let mut decoder = RaptorQDecoder::new(4, 8, 30).unwrap_or_else(|_| {
                unreachable!("4 symbols of 8 bytes covering 30 bytes is a valid configuration")
            });
            let _ = decoder.receive(Symbol { encoding_symbol_id, data });
        }
    }
}
