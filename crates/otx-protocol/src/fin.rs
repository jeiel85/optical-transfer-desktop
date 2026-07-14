//! Deterministic `FIN` (`0x30`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §15).

use crate::cbor::{CborError, CborReader, write_bytes, write_map_header, write_uint};

/// Deterministic `FIN` payload (`docs/19` §15): the sender declares a stream complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinPayload {
    /// Key 1: which stream is complete.
    pub stream_uuid: [u8; 16],
    /// Key 2: the accepted manifest's hash.
    pub manifest_hash: [u8; 32],
    /// Key 3: SHA-256 of the original (pre-transform) file, as claimed by the sender.
    pub original_sha256: [u8; 32],
    /// Key 4: SHA-256 of the transformed stream, as claimed by the sender.
    pub transformed_sha256: [u8; 32],
    /// Key 5: original (pre-transform) file length in bytes.
    pub original_length: u64,
    /// Key 6: transformed (on-wire) stream length in bytes.
    pub transformed_length: u64,
    /// Key 7: sender's monotonic completion timestamp in milliseconds.
    pub sender_completion_monotonic_ms: u64,
    /// Key 8: final repair epoch in effect when the sender declared completion.
    pub final_repair_epoch: u32,
}

/// Errors decoding a [`FinPayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FinError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value did not fit its declared width.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A key not in `1..=8` appeared in the map.
    #[error("unknown FIN field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory FIN field key {0}")]
    MissingKey(u64),
}

impl FinPayload {
    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// This payload has no field-specific bounds beyond its wire widths, so encoding never fails
    /// once constructed with in-range Rust integer types.
    pub fn encode(&self) -> Result<Vec<u8>, FinError> {
        let mut out = Vec::new();
        write_map_header(&mut out, 8);
        write_uint(&mut out, 1);
        write_bytes(&mut out, &self.stream_uuid);
        write_uint(&mut out, 2);
        write_bytes(&mut out, &self.manifest_hash);
        write_uint(&mut out, 3);
        write_bytes(&mut out, &self.original_sha256);
        write_uint(&mut out, 4);
        write_bytes(&mut out, &self.transformed_sha256);
        write_uint(&mut out, 5);
        write_uint(&mut out, self.original_length);
        write_uint(&mut out, 6);
        write_uint(&mut out, self.transformed_length);
        write_uint(&mut out, 7);
        write_uint(&mut out, self.sender_completion_monotonic_ms);
        write_uint(&mut out, 8);
        write_uint(&mut out, u64::from(self.final_repair_epoch));
        Ok(out)
    }

    /// Decodes a canonical `FIN` payload.
    ///
    /// # Errors
    /// Returns [`FinError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, FinError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut stream_uuid = None;
        let mut manifest_hash = None;
        let mut original_sha256 = None;
        let mut transformed_sha256 = None;
        let mut original_length = None;
        let mut transformed_length = None;
        let mut sender_completion_monotonic_ms = None;
        let mut final_repair_epoch = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => stream_uuid = Some(read_bytes16(&mut reader, "stream_uuid")?),
                2 => manifest_hash = Some(read_bytes32(&mut reader, "manifest_hash")?),
                3 => original_sha256 = Some(read_bytes32(&mut reader, "original_sha256")?),
                4 => transformed_sha256 = Some(read_bytes32(&mut reader, "transformed_sha256")?),
                5 => original_length = Some(reader.read_uint()?),
                6 => transformed_length = Some(reader.read_uint()?),
                7 => sender_completion_monotonic_ms = Some(reader.read_uint()?),
                8 => final_repair_epoch = Some(read_u32(&mut reader, "final_repair_epoch")?),
                other => return Err(FinError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        Ok(Self {
            stream_uuid: stream_uuid.ok_or(FinError::MissingKey(1))?,
            manifest_hash: manifest_hash.ok_or(FinError::MissingKey(2))?,
            original_sha256: original_sha256.ok_or(FinError::MissingKey(3))?,
            transformed_sha256: transformed_sha256.ok_or(FinError::MissingKey(4))?,
            original_length: original_length.ok_or(FinError::MissingKey(5))?,
            transformed_length: transformed_length.ok_or(FinError::MissingKey(6))?,
            sender_completion_monotonic_ms: sender_completion_monotonic_ms
                .ok_or(FinError::MissingKey(7))?,
            final_repair_epoch: final_repair_epoch.ok_or(FinError::MissingKey(8))?,
        })
    }
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, FinError> {
    u32::try_from(reader.read_uint()?).map_err(|_| FinError::FieldOutOfBounds { field })
}

fn read_bytes16(reader: &mut CborReader<'_>, field: &'static str) -> Result<[u8; 16], FinError> {
    <[u8; 16]>::try_from(reader.read_bytes()?).map_err(|_| FinError::FieldOutOfBounds { field })
}

fn read_bytes32(reader: &mut CborReader<'_>, field: &'static str) -> Result<[u8; 32], FinError> {
    <[u8; 32]>::try_from(reader.read_bytes()?).map_err(|_| FinError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{FinError, FinPayload};

    fn sample() -> FinPayload {
        FinPayload {
            stream_uuid: [1u8; 16],
            manifest_hash: [2u8; 32],
            original_sha256: [3u8; 32],
            transformed_sha256: [3u8; 32],
            original_length: 1000,
            transformed_length: 1000,
            sender_completion_monotonic_ms: 5000,
            final_repair_epoch: 0,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let fin = sample();
        let bytes = fin.encode().expect("valid payload encodes");
        let decoded = FinPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, fin);
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            FinPayload::decode(&bytes),
            Err(FinError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::FinPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The FIN decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = FinPayload::decode(&bytes);
        }
    }
}
