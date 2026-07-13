#![forbid(unsafe_code)]

//! Forward-error-correction adapter boundary.
//!
//! Integrates the `raptorq` pure Rust library to offer block-level packet erasure protection.

use raptorq::{Encoder, Decoder, EncodingPacket};

/// Negotiated FEC identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FecScheme {
    None,
    RaptorQ,
}

/// Errors returned by FEC encode/decode operations.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum FecError {
    #[error("RaptorQ encoding failed")]
    EncodeError,
    #[error("RaptorQ decoding failed")]
    DecodeError,
    #[error("Invalid packet data format")]
    InvalidPacket,
}

/// Helper to encode block data into a series of systematic source and repair symbols.
pub fn encode_block_fec(
    data: &[u8],
    symbol_size: u16,
    repair_count: u32,
) -> Result<Vec<Vec<u8>>, FecError> {
    // raptorq Encoder checks alignment and bounds internally
    let encoder = Encoder::with_defaults(data, symbol_size);
    let packets = encoder.get_encoded_packets(repair_count);
    
    let mut serialized_packets = Vec::with_capacity(packets.len());
    for p in packets {
        serialized_packets.push(p.serialize());
    }
    Ok(serialized_packets)
}

/// Context for decoding a block from systematic or repair symbols.
pub struct RaptorqBlockDecoder {
    decoder: Decoder,
}

impl RaptorqBlockDecoder {
    /// Creates a decoder initialized for a block of `original_size` and a given `symbol_size`.
    pub fn new(original_size: u64, symbol_size: u16) -> Self {
        let config = raptorq::ObjectTransmissionInformation::with_defaults(original_size, symbol_size);
        Self {
            decoder: Decoder::new(config),
        }
    }

    /// Feeds a packet byte slice to the RaptorQ engine.
    /// Returns `Some(original_block_bytes)` when enough symbols are received to recover.
    pub fn add_packet(&mut self, packet_bytes: &[u8]) -> Result<Option<Vec<u8>>, FecError> {
        let packet = EncodingPacket::deserialize(packet_bytes);
        let result = self.decoder.decode(packet);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_raptorq_fec_recovery_from_erasure() {
        let block_data = b"This is a sample payload to test RaptorQ FEC erasure coding adapter integration!".to_vec();
        let original_len = block_data.len() as u64;
        let symbol_size = 8; // Small symbol size for test payload

        // Encode: 10 original symbols + 12 repair symbols
        let mut packets = encode_block_fec(&block_data, symbol_size, 12).unwrap();
        assert!(packets.len() > 10);

        // Simulate erasures: drop 4 random packets (including some systematic source packets)
        packets.remove(0); // dropped
        packets.remove(2); // dropped
        packets.remove(4); // dropped
        packets.remove(6); // dropped

        let mut decoder = RaptorqBlockDecoder::new(original_len, symbol_size);
        let mut recovered_data = None;

        for p in &packets {
            if let Some(data) = decoder.add_packet(p).unwrap() {
                recovered_data = Some(data);
                break;
            }
        }

        assert_eq!(recovered_data.unwrap(), block_data);
    }
}
