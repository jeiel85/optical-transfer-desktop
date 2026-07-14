//! Deterministic `KEEPALIVE` (`0x05`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §7).

use crate::cbor::{CborError, CborReader, write_map_header, write_uint};

/// Deterministic `KEEPALIVE` payload (`docs/19` §7). Monotonic values have no cross-device clock
/// meaning and are used only for RTT/diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlivePayload {
    /// Key 1: this ping's identifier.
    pub ping_id: u32,
    /// Key 2: sender's monotonic milliseconds since session start.
    pub sender_monotonic_ms: u64,
    /// Key 3: echoed peer ping ID, present when replying to a peer KEEPALIVE.
    pub echoed_ping_id: Option<u32>,
    /// Key 4: echoed peer monotonic value, present alongside `echoed_ping_id`.
    pub echoed_peer_monotonic_ms: Option<u64>,
    /// Key 5: latest authenticated receive sequence.
    pub latest_authenticated_receive_sequence: u32,
}

/// Errors decoding a [`KeepAlivePayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeepAliveError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value did not fit its declared width.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A key not in `1..=5` appeared in the map.
    #[error("unknown KEEPALIVE field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory KEEPALIVE field key {0}")]
    MissingKey(u64),
}

impl KeepAlivePayload {
    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// This payload has no field-specific bounds beyond its wire widths, so encoding never fails
    /// once constructed with in-range Rust integer types.
    pub fn encode(&self) -> Result<Vec<u8>, KeepAliveError> {
        let entry_count = 3
            + usize::from(self.echoed_ping_id.is_some())
            + usize::from(self.echoed_peer_monotonic_ms.is_some());
        let mut out = Vec::new();
        write_map_header(&mut out, entry_count);

        write_uint(&mut out, 1);
        write_uint(&mut out, u64::from(self.ping_id));
        write_uint(&mut out, 2);
        write_uint(&mut out, self.sender_monotonic_ms);
        if let Some(echoed) = self.echoed_ping_id {
            write_uint(&mut out, 3);
            write_uint(&mut out, u64::from(echoed));
        }
        if let Some(echoed) = self.echoed_peer_monotonic_ms {
            write_uint(&mut out, 4);
            write_uint(&mut out, echoed);
        }
        write_uint(&mut out, 5);
        write_uint(
            &mut out,
            u64::from(self.latest_authenticated_receive_sequence),
        );

        Ok(out)
    }

    /// Decodes a canonical `KEEPALIVE` payload.
    ///
    /// # Errors
    /// Returns [`KeepAliveError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, KeepAliveError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut ping_id: Option<u32> = None;
        let mut sender_monotonic_ms: Option<u64> = None;
        let mut echoed_ping_id: Option<u32> = None;
        let mut echoed_peer_monotonic_ms: Option<u64> = None;
        let mut latest_authenticated_receive_sequence: Option<u32> = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => ping_id = Some(read_u32(&mut reader, "ping_id")?),
                2 => sender_monotonic_ms = Some(reader.read_uint()?),
                3 => echoed_ping_id = Some(read_u32(&mut reader, "echoed_ping_id")?),
                4 => echoed_peer_monotonic_ms = Some(reader.read_uint()?),
                5 => {
                    latest_authenticated_receive_sequence = Some(read_u32(
                        &mut reader,
                        "latest_authenticated_receive_sequence",
                    )?);
                }
                other => return Err(KeepAliveError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        Ok(Self {
            ping_id: ping_id.ok_or(KeepAliveError::MissingKey(1))?,
            sender_monotonic_ms: sender_monotonic_ms.ok_or(KeepAliveError::MissingKey(2))?,
            echoed_ping_id,
            echoed_peer_monotonic_ms,
            latest_authenticated_receive_sequence: latest_authenticated_receive_sequence
                .ok_or(KeepAliveError::MissingKey(5))?,
        })
    }
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, KeepAliveError> {
    u32::try_from(reader.read_uint()?).map_err(|_| KeepAliveError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{KeepAliveError, KeepAlivePayload};

    fn sample() -> KeepAlivePayload {
        KeepAlivePayload {
            ping_id: 7,
            sender_monotonic_ms: 12_345,
            echoed_ping_id: Some(6),
            echoed_peer_monotonic_ms: Some(12_000),
            latest_authenticated_receive_sequence: 42,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let keepalive = sample();
        let bytes = keepalive.encode().expect("valid payload encodes");
        let decoded = KeepAlivePayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, keepalive);
    }

    #[test]
    fn first_ping_with_no_echo_round_trips() {
        let mut keepalive = sample();
        keepalive.echoed_ping_id = None;
        keepalive.echoed_peer_monotonic_ms = None;
        let bytes = keepalive.encode().expect("valid payload encodes");
        let decoded = KeepAlivePayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, keepalive);
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            KeepAlivePayload::decode(&bytes),
            Err(KeepAliveError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::KeepAlivePayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The KEEPALIVE decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
            let _ = KeepAlivePayload::decode(&bytes);
        }
    }
}
