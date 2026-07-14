//! Deterministic `HELLO` (`0x01`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §3,
//! `schemas/otx1.cddl` `hello`).

use crate::cbor::{
    CborError, CborReader, write_array_header, write_bytes, write_map_header, write_text,
    write_uint,
};

/// Bounds on `HELLO` fields (`docs/19` §3).
const MAX_SUPPORTED_VERSIONS: usize = 16;
const MAX_SUPPORTED_PROFILES: usize = 64;
const MAX_SUPPORTED_COMPRESSION: usize = 16;
const MAX_SUPPORTED_FEC: usize = 16;
const MIN_MAX_FRAME_BYTES: u16 = 64;
const MAX_MAX_FRAME_BYTES: u16 = 4096;
const MAX_DEVICE_LABEL_BYTES: usize = 64;
const MAX_IMPLEMENTATION_VERSION_BYTES: usize = 32;

/// A protocol version pair, `[major, minor]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionPair {
    /// Major version.
    pub major: u8,
    /// Minor version.
    pub minor: u8,
}

/// Deterministic `HELLO` payload (`docs/19` §3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloPayload {
    /// Key 1: endpoint nonce.
    pub endpoint_nonce: [u8; 16],
    /// Key 2: ephemeral X25519 public key.
    pub ephemeral_public_key: [u8; 32],
    /// Key 3: supported protocol versions, 1-16 entries.
    pub supported_versions: Vec<VersionPair>,
    /// Key 4: supported optical profile IDs, 1-64 unique entries.
    pub supported_profiles: Vec<u16>,
    /// Key 5: supported compression IDs, 1-16 unique entries.
    pub supported_compression: Vec<u16>,
    /// Key 6: supported FEC IDs, 1-16 unique entries.
    pub supported_fec: Vec<u16>,
    /// Key 7: maximum frame bytes this endpoint accepts, 64-4096.
    pub max_frame_bytes: u16,
    /// Key 8: optional device label, 0-64 UTF-8 bytes.
    pub device_label: Option<String>,
    /// Key 9: implementation instance nonce.
    pub instance_nonce: [u8; 16],
    /// Key 10: feature flags; unknown set bits are not automatically enabled.
    pub feature_flags: u64,
    /// Key 11: optional implementation version, 0-32 ASCII bytes, diagnostic only.
    pub implementation_version: Option<String>,
}

/// Errors validating or decoding a [`HelloPayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HelloError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's collection length or numeric value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A key not in `1..=11` appeared in the map.
    #[error("unknown HELLO field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory HELLO field key {0}")]
    MissingKey(u64),
}

impl HelloPayload {
    /// Validates field bounds (`docs/19` §3).
    ///
    /// # Errors
    /// Returns [`HelloError::FieldOutOfBounds`] naming the first violated field.
    pub fn validate(&self) -> Result<(), HelloError> {
        if self.supported_versions.is_empty()
            || self.supported_versions.len() > MAX_SUPPORTED_VERSIONS
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "supported_versions",
            });
        }
        if self.supported_profiles.is_empty()
            || self.supported_profiles.len() > MAX_SUPPORTED_PROFILES
            || !has_unique_elements(&self.supported_profiles)
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "supported_profiles",
            });
        }
        if self.supported_compression.is_empty()
            || self.supported_compression.len() > MAX_SUPPORTED_COMPRESSION
            || !has_unique_elements(&self.supported_compression)
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "supported_compression",
            });
        }
        if self.supported_fec.is_empty()
            || self.supported_fec.len() > MAX_SUPPORTED_FEC
            || !has_unique_elements(&self.supported_fec)
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "supported_fec",
            });
        }
        if self.max_frame_bytes < MIN_MAX_FRAME_BYTES || self.max_frame_bytes > MAX_MAX_FRAME_BYTES
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "max_frame_bytes",
            });
        }
        if let Some(label) = &self.device_label
            && label.len() > MAX_DEVICE_LABEL_BYTES
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "device_label",
            });
        }
        if let Some(version) = &self.implementation_version
            && (version.len() > MAX_IMPLEMENTATION_VERSION_BYTES || !version.is_ascii())
        {
            return Err(HelloError::FieldOutOfBounds {
                field: "implementation_version",
            });
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR (`docs/19` §1).
    ///
    /// # Errors
    /// Returns [`HelloError::FieldOutOfBounds`] if a field fails [`Self::validate`].
    pub fn encode(&self) -> Result<Vec<u8>, HelloError> {
        self.validate()?;

        let entry_count = 9
            + usize::from(self.device_label.is_some())
            + usize::from(self.implementation_version.is_some());
        let mut out = Vec::new();
        write_map_header(&mut out, entry_count);

        write_uint(&mut out, 1);
        write_bytes(&mut out, &self.endpoint_nonce);

        write_uint(&mut out, 2);
        write_bytes(&mut out, &self.ephemeral_public_key);

        write_uint(&mut out, 3);
        write_array_header(&mut out, self.supported_versions.len());
        for version in &self.supported_versions {
            write_array_header(&mut out, 2);
            write_uint(&mut out, u64::from(version.major));
            write_uint(&mut out, u64::from(version.minor));
        }

        write_uint(&mut out, 4);
        write_array_header(&mut out, self.supported_profiles.len());
        for profile in &self.supported_profiles {
            write_uint(&mut out, u64::from(*profile));
        }

        write_uint(&mut out, 5);
        write_array_header(&mut out, self.supported_compression.len());
        for compression in &self.supported_compression {
            write_uint(&mut out, u64::from(*compression));
        }

        write_uint(&mut out, 6);
        write_array_header(&mut out, self.supported_fec.len());
        for fec in &self.supported_fec {
            write_uint(&mut out, u64::from(*fec));
        }

        write_uint(&mut out, 7);
        write_uint(&mut out, u64::from(self.max_frame_bytes));

        // Key 8 (device_label) is written between 7 and 9 only when present, per docs/19's
        // ascending-key-order requirement combined with it being optional.
        if let Some(label) = &self.device_label {
            write_uint(&mut out, 8);
            write_text(&mut out, label);
        }

        write_uint(&mut out, 9);
        write_bytes(&mut out, &self.instance_nonce);

        write_uint(&mut out, 10);
        write_uint(&mut out, self.feature_flags);

        if let Some(version) = &self.implementation_version {
            write_uint(&mut out, 11);
            write_text(&mut out, version);
        }

        Ok(out)
    }

    /// Decodes and validates a canonical `HELLO` payload.
    ///
    /// # Errors
    /// Returns [`HelloError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, HelloError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut endpoint_nonce: Option<[u8; 16]> = None;
        let mut ephemeral_public_key: Option<[u8; 32]> = None;
        let mut supported_versions: Option<Vec<VersionPair>> = None;
        let mut supported_profiles: Option<Vec<u16>> = None;
        let mut supported_compression: Option<Vec<u16>> = None;
        let mut supported_fec: Option<Vec<u16>> = None;
        let mut max_frame_bytes: Option<u16> = None;
        let mut device_label: Option<String> = None;
        let mut instance_nonce: Option<[u8; 16]> = None;
        let mut feature_flags: Option<u64> = None;
        let mut implementation_version: Option<String> = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => endpoint_nonce = Some(read_fixed_bytes(&mut reader, "endpoint_nonce")?),
                2 => {
                    ephemeral_public_key =
                        Some(read_fixed_bytes(&mut reader, "ephemeral_public_key")?);
                }
                3 => supported_versions = Some(read_versions(&mut reader)?),
                4 => supported_profiles = Some(read_u16_array(&mut reader)?),
                5 => supported_compression = Some(read_u16_array(&mut reader)?),
                6 => supported_fec = Some(read_u16_array(&mut reader)?),
                7 => {
                    max_frame_bytes = Some(u16::try_from(reader.read_uint()?).map_err(|_| {
                        HelloError::FieldOutOfBounds {
                            field: "max_frame_bytes",
                        }
                    })?);
                }
                8 => device_label = Some(reader.read_text()?.to_owned()),
                9 => instance_nonce = Some(read_fixed_bytes(&mut reader, "instance_nonce")?),
                10 => feature_flags = Some(reader.read_uint()?),
                11 => implementation_version = Some(reader.read_text()?.to_owned()),
                other => return Err(HelloError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        let payload = Self {
            endpoint_nonce: endpoint_nonce.ok_or(HelloError::MissingKey(1))?,
            ephemeral_public_key: ephemeral_public_key.ok_or(HelloError::MissingKey(2))?,
            supported_versions: supported_versions.ok_or(HelloError::MissingKey(3))?,
            supported_profiles: supported_profiles.ok_or(HelloError::MissingKey(4))?,
            supported_compression: supported_compression.ok_or(HelloError::MissingKey(5))?,
            supported_fec: supported_fec.ok_or(HelloError::MissingKey(6))?,
            max_frame_bytes: max_frame_bytes.ok_or(HelloError::MissingKey(7))?,
            device_label,
            instance_nonce: instance_nonce.ok_or(HelloError::MissingKey(9))?,
            feature_flags: feature_flags.ok_or(HelloError::MissingKey(10))?,
            implementation_version,
        };
        payload.validate()?;
        Ok(payload)
    }
}

fn read_fixed_bytes<const N: usize>(
    reader: &mut CborReader<'_>,
    field: &'static str,
) -> Result<[u8; N], HelloError> {
    let bytes = reader.read_bytes()?;
    <[u8; N]>::try_from(bytes).map_err(|_| HelloError::FieldOutOfBounds { field })
}

fn read_versions(reader: &mut CborReader<'_>) -> Result<Vec<VersionPair>, HelloError> {
    let len = reader.read_array_header()?;
    let mut versions = Vec::with_capacity(len.min(MAX_SUPPORTED_VERSIONS));
    for _ in 0..len {
        let pair_len = reader.read_array_header()?;
        if pair_len != 2 {
            return Err(HelloError::FieldOutOfBounds {
                field: "supported_versions",
            });
        }
        let major =
            u8::try_from(reader.read_uint()?).map_err(|_| HelloError::FieldOutOfBounds {
                field: "supported_versions",
            })?;
        let minor =
            u8::try_from(reader.read_uint()?).map_err(|_| HelloError::FieldOutOfBounds {
                field: "supported_versions",
            })?;
        versions.push(VersionPair { major, minor });
    }
    Ok(versions)
}

fn read_u16_array(reader: &mut CborReader<'_>) -> Result<Vec<u16>, HelloError> {
    let len = reader.read_array_header()?;
    let mut values = Vec::with_capacity(len.min(MAX_SUPPORTED_PROFILES));
    for _ in 0..len {
        let value =
            u16::try_from(reader.read_uint()?).map_err(|_| HelloError::FieldOutOfBounds {
                field: "profile/compression/fec id",
            })?;
        values.push(value);
    }
    Ok(values)
}

fn has_unique_elements<T: Eq>(values: &[T]) -> bool {
    for (i, a) in values.iter().enumerate() {
        for b in values.iter().skip(i + 1) {
            if a == b {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on an unexpected result is the correct test-failure behavior"
)]
mod tests {
    use super::{HelloError, HelloPayload, VersionPair};

    fn sample() -> HelloPayload {
        HelloPayload {
            endpoint_nonce: [1u8; 16],
            ephemeral_public_key: [2u8; 32],
            supported_versions: vec![VersionPair { major: 1, minor: 0 }],
            supported_profiles: vec![0x0101, 0x0102],
            supported_compression: vec![0, 1],
            supported_fec: vec![0, 1],
            max_frame_bytes: 512,
            device_label: Some("Test".to_owned()),
            instance_nonce: [3u8; 16],
            feature_flags: 0,
            implementation_version: None,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let hello = sample();
        let bytes = hello.encode().expect("valid payload encodes");
        let decoded = HelloPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, hello);
    }

    #[test]
    fn omitting_both_optional_fields_round_trips() {
        let mut hello = sample();
        hello.device_label = None;
        let bytes = hello.encode().expect("valid payload encodes");
        let decoded = HelloPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, hello);
    }

    #[test]
    fn including_the_optional_version_field_round_trips() {
        let mut hello = sample();
        hello.implementation_version = Some("1.0".to_owned());
        let bytes = hello.encode().expect("valid payload encodes");
        let decoded = HelloPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, hello);
    }

    #[test]
    fn rejects_empty_supported_versions() {
        let mut hello = sample();
        hello.supported_versions.clear();
        assert!(matches!(
            hello.validate(),
            Err(HelloError::FieldOutOfBounds {
                field: "supported_versions"
            })
        ));
    }

    #[test]
    fn rejects_duplicate_profile_ids() {
        let mut hello = sample();
        hello.supported_profiles = vec![0x0101, 0x0101];
        assert!(matches!(
            hello.validate(),
            Err(HelloError::FieldOutOfBounds {
                field: "supported_profiles"
            })
        ));
    }

    #[test]
    fn rejects_max_frame_bytes_below_minimum() {
        let mut hello = sample();
        hello.max_frame_bytes = 10;
        assert!(matches!(
            hello.validate(),
            Err(HelloError::FieldOutOfBounds {
                field: "max_frame_bytes"
            })
        ));
    }

    #[test]
    fn decode_rejects_unknown_key() {
        // A minimal one-entry canonical map: {12: 0}, key 12 is not a valid HELLO field.
        let bytes = vec![0xA1, 0x0C, 0x00];
        assert!(matches!(
            HelloPayload::decode(&bytes),
            Err(HelloError::UnknownKey(12))
        ));
    }

    #[test]
    fn decode_rejects_non_ascending_keys() {
        // {2: 0, 1: 0} — key 1 after key 2 violates canonical ascending order.
        let bytes = vec![0xA2, 0x02, 0x00, 0x01, 0x00];
        assert!(HelloPayload::decode(&bytes).is_err());
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        // An empty map has none of the ten mandatory keys.
        let bytes = vec![0xA0];
        assert!(matches!(
            HelloPayload::decode(&bytes),
            Err(HelloError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::HelloPayload;

    proptest! {
        // Fuzz-substitute for `fuzz_hello_cbor` (`docs/09_TEST_STRATEGY.md` §5); see the note by
        // `decode_never_panics_on_arbitrary_bytes` in `frame.rs` about the lack of cargo-fuzz here.
        #![proptest_config(ProptestConfig::with_cases(50_000))]

        /// The HELLO decoder must never panic on arbitrary bytes, regardless of content.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let _ = HelloPayload::decode(&bytes);
        }
    }
}
