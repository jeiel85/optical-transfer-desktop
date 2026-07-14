//! Deterministic `MANIFEST` (`0x12`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §11).

use crate::cbor::{
    CborError, CborReader, write_bytes, write_int, write_map_header, write_text, write_uint,
};

const MANIFEST_VERSION: u16 = 1;
const MAX_NAME_BYTES: usize = 255;
const MAX_MIME_HINT_BYTES: usize = 128;

/// Compression applied to the transformed stream (`docs/19` §2.3, §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionSpec {
    /// No compression; transformed bytes equal original bytes.
    None,
    /// Zstandard compression.
    Zstd {
        /// Compression level, reviewed range -5..19.
        level: i8,
        /// Pledged source size passed to the encoder.
        pledged_source_size: u64,
        /// Whether the Zstandard frame checksum is enabled.
        checksum_enabled: bool,
    },
}

impl CompressionSpec {
    const fn wire_id(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Zstd { .. } => 1,
        }
    }
}

/// FEC applied to the transformed stream (`docs/19` §2.4, §11). Goal 5 uses only `None` (direct
/// selective-repeat symbols); `RaptorQ` is Goal 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FecSpec {
    /// No FEC; frames carry direct, non-repairable symbols.
    None,
    /// `RaptorQ` (RFC 6330) forward error correction.
    RaptorQ {
        /// `RaptorQ` object transfer length.
        object_transfer_length: u64,
        /// `RaptorQ` symbol size.
        symbol_size: u16,
        /// Number of `RaptorQ` source blocks.
        source_blocks: u8,
        /// Number of `RaptorQ` sub-blocks.
        sub_blocks: u16,
        /// `RaptorQ` symbol alignment.
        symbol_alignment: u8,
    },
}

impl FecSpec {
    const fn wire_id(self) -> u16 {
        match self {
            Self::None => 0,
            Self::RaptorQ { .. } => 1,
        }
    }
}

/// Deterministic `MANIFEST` payload (`docs/19` §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ManifestFixed {
    stream_id: u32,
    original_length: u64,
    transformed_length: u64,
    original_sha256: [u8; 32],
    transformed_sha256: [u8; 32],
    block_size: u32,
    symbol_size: u16,
    block_count: u32,
    final_block_len: u32,
    modified_at_unix_seconds: Option<i64>,
    source_fingerprint_hash: [u8; 32],
    resume_capability_hash: [u8; 32],
    manifest_flags: u32,
}

/// Deterministic `MANIFEST` payload: complete file manifest for one accepted stream.
///
/// `docs/19` §11. [`Self::manifest_hash`] (used to bind resume capabilities, `docs/03` §16.1) is
/// `SHA-256` over this struct's exact [`Self::encode`] output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestPayload {
    /// Key 2: which batch this stream belongs to.
    pub batch_uuid: [u8; 16],
    /// Key 3: stable stream identity.
    pub stream_uuid: [u8; 16],
    /// Key 4: nonzero stream ID, equal to the outer frame header's `stream_id`.
    pub stream_id: u32,
    /// Key 5: sanitized name, 1-255 UTF-8 bytes.
    pub sanitized_name: String,
    /// Key 6: original (pre-transform) length in bytes.
    pub original_length: u64,
    /// Key 7: transformed (on-wire) length in bytes.
    pub transformed_length: u64,
    /// Key 8: SHA-256 of the original file.
    pub original_sha256: [u8; 32],
    /// Key 9: SHA-256 of the transformed stream.
    pub transformed_sha256: [u8; 32],
    /// Keys 10-11: compression and its parameters.
    pub compression: CompressionSpec,
    /// Keys 12-13: FEC and its parameters.
    pub fec: FecSpec,
    /// Key 14: fixed block size in bytes.
    pub block_size: u32,
    /// Key 15: symbol size in bytes.
    pub symbol_size: u16,
    /// Key 16: number of blocks.
    pub block_count: u32,
    /// Key 17: final block's logical length in bytes.
    pub final_block_len: u32,
    /// Key 18: optional MIME hint, max 128 bytes.
    pub mime_hint: Option<String>,
    /// Key 19: optional modification time, signed Unix seconds, informational only.
    pub modified_at_unix_seconds: Option<i64>,
    /// Key 20: source fingerprint hash (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §9-related
    /// resume validation).
    pub source_fingerprint_hash: [u8; 32],
    /// Key 21: resume capability hash (`docs/03` §16.1); never the raw capability.
    pub resume_capability_hash: [u8; 32],
    /// Key 22: manifest flag bits.
    pub manifest_flags: u32,
}

/// Errors validating or decoding a [`ManifestPayload`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The manifest version was not 1.
    #[error("unsupported manifest version {0}")]
    UnsupportedVersion(u16),
    /// A compression/FEC ID held a value outside its registry.
    #[error("unknown {0} ID {1}")]
    UnknownId(&'static str, u16),
    /// `block_count` did not equal the checked ceiling division of `transformed_length` by
    /// `block_size` (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §8: "`block_count` equals checked
    /// ceiling division of transformed length").
    #[error("block_count is inconsistent with transformed_length and block_size")]
    InconsistentBlockCount,
    /// A key outside a frame's declared map appeared.
    #[error("unknown MANIFEST field key {key} in {context}")]
    UnknownKey {
        /// Which map the unknown key appeared in.
        context: &'static str,
        /// The unknown key.
        key: u64,
    },
    /// A mandatory key was absent.
    #[error("missing mandatory MANIFEST field key {key} in {context}")]
    MissingKey {
        /// Which map the mandatory key was missing from.
        context: &'static str,
        /// The missing key.
        key: u64,
    },
}

impl ManifestPayload {
    /// Validates field bounds and checked cross-field arithmetic
    /// (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §8).
    ///
    /// # Errors
    /// See [`ManifestError`].
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.stream_id == 0 {
            return Err(ManifestError::FieldOutOfBounds { field: "stream_id" });
        }
        if self.sanitized_name.is_empty() || self.sanitized_name.len() > MAX_NAME_BYTES {
            return Err(ManifestError::FieldOutOfBounds {
                field: "sanitized_name",
            });
        }
        if let Some(hint) = &self.mime_hint
            && (hint.len() > MAX_MIME_HINT_BYTES || !hint.is_ascii())
        {
            return Err(ManifestError::FieldOutOfBounds { field: "mime_hint" });
        }
        if self.block_size == 0 {
            return Err(ManifestError::FieldOutOfBounds {
                field: "block_size",
            });
        }
        let expected_block_count = u32::try_from(
            self.transformed_length.div_ceil(u64::from(self.block_size)),
        )
        .map_err(|_| ManifestError::FieldOutOfBounds {
            field: "block_count",
        })?;
        if expected_block_count != self.block_count {
            return Err(ManifestError::InconsistentBlockCount);
        }
        Ok(())
    }

    const fn fixed(&self) -> ManifestFixed {
        ManifestFixed {
            stream_id: self.stream_id,
            original_length: self.original_length,
            transformed_length: self.transformed_length,
            original_sha256: self.original_sha256,
            transformed_sha256: self.transformed_sha256,
            block_size: self.block_size,
            symbol_size: self.symbol_size,
            block_count: self.block_count,
            final_block_len: self.final_block_len,
            modified_at_unix_seconds: self.modified_at_unix_seconds,
            source_fingerprint_hash: self.source_fingerprint_hash,
            resume_capability_hash: self.resume_capability_hash,
            manifest_flags: self.manifest_flags,
        }
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns an error if [`Self::validate`] fails.
    pub fn encode(&self) -> Result<Vec<u8>, ManifestError> {
        self.validate()?;
        let fixed = self.fixed();

        let mut out = Vec::new();
        let entry_count = 20
            + usize::from(self.mime_hint.is_some())
            + usize::from(fixed.modified_at_unix_seconds.is_some());
        write_map_header(&mut out, entry_count);

        write_uint(&mut out, 1);
        write_uint(&mut out, u64::from(MANIFEST_VERSION));
        write_uint(&mut out, 2);
        write_bytes(&mut out, &self.batch_uuid);
        write_uint(&mut out, 3);
        write_bytes(&mut out, &self.stream_uuid);
        write_uint(&mut out, 4);
        write_uint(&mut out, u64::from(fixed.stream_id));
        write_uint(&mut out, 5);
        write_text(&mut out, &self.sanitized_name);
        write_uint(&mut out, 6);
        write_uint(&mut out, fixed.original_length);
        write_uint(&mut out, 7);
        write_uint(&mut out, fixed.transformed_length);
        write_uint(&mut out, 8);
        write_bytes(&mut out, &fixed.original_sha256);
        write_uint(&mut out, 9);
        write_bytes(&mut out, &fixed.transformed_sha256);
        write_uint(&mut out, 10);
        write_uint(&mut out, u64::from(self.compression.wire_id()));
        write_uint(&mut out, 11);
        encode_compression_params(&mut out, self.compression);
        write_uint(&mut out, 12);
        write_uint(&mut out, u64::from(self.fec.wire_id()));
        write_uint(&mut out, 13);
        encode_fec_params(&mut out, self.fec);
        write_uint(&mut out, 14);
        write_uint(&mut out, u64::from(fixed.block_size));
        write_uint(&mut out, 15);
        write_uint(&mut out, u64::from(fixed.symbol_size));
        write_uint(&mut out, 16);
        write_uint(&mut out, u64::from(fixed.block_count));
        write_uint(&mut out, 17);
        write_uint(&mut out, u64::from(fixed.final_block_len));
        if let Some(hint) = &self.mime_hint {
            write_uint(&mut out, 18);
            write_text(&mut out, hint);
        }
        if let Some(modified_at) = fixed.modified_at_unix_seconds {
            write_uint(&mut out, 19);
            write_int(&mut out, modified_at);
        }
        write_uint(&mut out, 20);
        write_bytes(&mut out, &fixed.source_fingerprint_hash);
        write_uint(&mut out, 21);
        write_bytes(&mut out, &fixed.resume_capability_hash);
        write_uint(&mut out, 22);
        write_uint(&mut out, u64::from(fixed.manifest_flags));

        Ok(out)
    }

    /// `SHA-256` over this manifest's exact deterministic plaintext bytes (`docs/19` §11:
    /// "`manifest_hash` is SHA-256 over the exact deterministic MANIFEST plaintext bytes").
    ///
    /// # Errors
    /// Returns an error if [`Self::validate`] fails.
    pub fn manifest_hash(&self) -> Result<[u8; 32], ManifestError> {
        use sha2::{Digest, Sha256};
        Ok(Sha256::digest(self.encode()?).into())
    }

    /// Decodes and validates a canonical `MANIFEST` payload.
    ///
    /// # Errors
    /// Returns [`ManifestError`] for any structural, ordering, or bounds violation.
    #[allow(
        clippy::too_many_lines,
        reason = "22 mandatory/optional flat fields plus two nested parameter maps; splitting would obscure the 1:1 key mapping"
    )]
    pub fn decode(bytes: &[u8]) -> Result<Self, ManifestError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut version = None;
        let mut batch_uuid = None;
        let mut stream_uuid = None;
        let mut stream_id = None;
        let mut sanitized_name = None;
        let mut original_length = None;
        let mut transformed_length = None;
        let mut original_sha256 = None;
        let mut transformed_sha256 = None;
        let mut compression_id: Option<u16> = None;
        let mut compression_params: Option<CompressionParams> = None;
        let mut fec_id: Option<u16> = None;
        let mut fec_params: Option<FecParams> = None;
        let mut block_size = None;
        let mut symbol_size = None;
        let mut block_count = None;
        let mut final_block_len = None;
        let mut mime_hint = None;
        let mut modified_at_unix_seconds = None;
        let mut source_fingerprint_hash = None;
        let mut resume_capability_hash = None;
        let mut manifest_flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => version = Some(read_u16(&mut reader, "manifest_version")?),
                2 => batch_uuid = Some(read_bytes16(&mut reader, "batch_uuid")?),
                3 => stream_uuid = Some(read_bytes16(&mut reader, "stream_uuid")?),
                4 => stream_id = Some(read_u32(&mut reader, "stream_id")?),
                5 => sanitized_name = Some(reader.read_text()?.to_owned()),
                6 => original_length = Some(reader.read_uint()?),
                7 => transformed_length = Some(reader.read_uint()?),
                8 => original_sha256 = Some(read_bytes32(&mut reader, "original_sha256")?),
                9 => transformed_sha256 = Some(read_bytes32(&mut reader, "transformed_sha256")?),
                10 => compression_id = Some(read_u16(&mut reader, "compression_id")?),
                11 => compression_params = Some(CompressionParams::decode(&mut reader)?),
                12 => fec_id = Some(read_u16(&mut reader, "fec_id")?),
                13 => fec_params = Some(FecParams::decode(&mut reader)?),
                14 => block_size = Some(read_u32(&mut reader, "block_size")?),
                15 => symbol_size = Some(read_u16(&mut reader, "symbol_size")?),
                16 => block_count = Some(read_u32(&mut reader, "block_count")?),
                17 => final_block_len = Some(read_u32(&mut reader, "final_block_len")?),
                18 => mime_hint = Some(reader.read_text()?.to_owned()),
                19 => modified_at_unix_seconds = Some(read_signed(&mut reader)?),
                20 => {
                    source_fingerprint_hash =
                        Some(read_bytes32(&mut reader, "source_fingerprint_hash")?);
                }
                21 => {
                    resume_capability_hash =
                        Some(read_bytes32(&mut reader, "resume_capability_hash")?);
                }
                22 => manifest_flags = Some(read_u32(&mut reader, "manifest_flags")?),
                other => {
                    return Err(ManifestError::UnknownKey {
                        context: "manifest",
                        key: other,
                    });
                }
            }
        }
        reader.expect_exhausted()?;

        // Checked in ascending key order so the reported `MissingKey` is always the lowest
        // absent key, regardless of which fields happen to be validated together (e.g. the
        // compression/FEC ID+parameter pairs).
        let Some(version) = version else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 1,
            });
        };
        if version != MANIFEST_VERSION {
            return Err(ManifestError::UnsupportedVersion(version));
        }
        let Some(batch_uuid) = batch_uuid else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 2,
            });
        };
        let Some(stream_uuid) = stream_uuid else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 3,
            });
        };
        let Some(stream_id) = stream_id else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 4,
            });
        };
        let Some(sanitized_name) = sanitized_name else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 5,
            });
        };
        let Some(original_length) = original_length else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 6,
            });
        };
        let Some(transformed_length) = transformed_length else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 7,
            });
        };
        let Some(original_sha256) = original_sha256 else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 8,
            });
        };
        let Some(transformed_sha256) = transformed_sha256 else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 9,
            });
        };
        let Some(compression_id) = compression_id else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 10,
            });
        };
        let Some(compression_params) = compression_params else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 11,
            });
        };
        let compression = match (compression_id, compression_params) {
            (0, CompressionParams::Empty) => CompressionSpec::None,
            (
                1,
                CompressionParams::Zstd {
                    level,
                    pledged_source_size,
                    checksum_enabled,
                },
            ) => CompressionSpec::Zstd {
                level,
                pledged_source_size,
                checksum_enabled,
            },
            (other, _) => return Err(ManifestError::UnknownId("compression", other)),
        };
        let Some(fec_id) = fec_id else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 12,
            });
        };
        let Some(fec_params) = fec_params else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 13,
            });
        };
        let fec = match (fec_id, fec_params) {
            (0, FecParams::Empty) => FecSpec::None,
            (
                1,
                FecParams::RaptorQ {
                    object_transfer_length,
                    symbol_size,
                    source_blocks,
                    sub_blocks,
                    symbol_alignment,
                },
            ) => FecSpec::RaptorQ {
                object_transfer_length,
                symbol_size,
                source_blocks,
                sub_blocks,
                symbol_alignment,
            },
            (other, _) => return Err(ManifestError::UnknownId("fec", other)),
        };
        let Some(block_size) = block_size else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 14,
            });
        };
        let Some(symbol_size) = symbol_size else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 15,
            });
        };
        let Some(block_count) = block_count else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 16,
            });
        };
        let Some(final_block_len) = final_block_len else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 17,
            });
        };
        let Some(source_fingerprint_hash) = source_fingerprint_hash else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 20,
            });
        };
        let Some(resume_capability_hash) = resume_capability_hash else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 21,
            });
        };
        let Some(manifest_flags) = manifest_flags else {
            return Err(ManifestError::MissingKey {
                context: "manifest",
                key: 22,
            });
        };

        let payload = Self {
            batch_uuid,
            stream_uuid,
            stream_id,
            sanitized_name,
            original_length,
            transformed_length,
            original_sha256,
            transformed_sha256,
            compression,
            fec,
            block_size,
            symbol_size,
            block_count,
            final_block_len,
            mime_hint,
            modified_at_unix_seconds,
            source_fingerprint_hash,
            resume_capability_hash,
            manifest_flags,
        };
        payload.validate()?;
        Ok(payload)
    }
}

enum CompressionParams {
    Empty,
    Zstd {
        level: i8,
        pledged_source_size: u64,
        checksum_enabled: bool,
    },
}

impl CompressionParams {
    fn decode(reader: &mut CborReader<'_>) -> Result<Self, ManifestError> {
        let entry_count = reader.read_map_header()?;
        if entry_count == 0 {
            return Ok(Self::Empty);
        }
        let mut level = None;
        let mut pledged_source_size = None;
        let mut checksum_enabled = None;
        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => level = Some(read_signed_i8(reader)?),
                2 => pledged_source_size = Some(reader.read_uint()?),
                3 => checksum_enabled = Some(read_bool(reader)?),
                other => {
                    return Err(ManifestError::UnknownKey {
                        context: "zstd_params",
                        key: other,
                    });
                }
            }
        }
        Ok(Self::Zstd {
            level: level.ok_or(ManifestError::MissingKey {
                context: "zstd_params",
                key: 1,
            })?,
            pledged_source_size: pledged_source_size.ok_or(ManifestError::MissingKey {
                context: "zstd_params",
                key: 2,
            })?,
            checksum_enabled: checksum_enabled.ok_or(ManifestError::MissingKey {
                context: "zstd_params",
                key: 3,
            })?,
        })
    }
}

fn encode_compression_params(out: &mut Vec<u8>, compression: CompressionSpec) {
    match compression {
        CompressionSpec::None => write_map_header(out, 0),
        CompressionSpec::Zstd {
            level,
            pledged_source_size,
            checksum_enabled,
        } => {
            write_map_header(out, 3);
            write_uint(out, 1);
            write_int(out, i64::from(level));
            write_uint(out, 2);
            write_uint(out, pledged_source_size);
            write_uint(out, 3);
            write_uint(out, u64::from(checksum_enabled));
        }
    }
}

enum FecParams {
    Empty,
    RaptorQ {
        object_transfer_length: u64,
        symbol_size: u16,
        source_blocks: u8,
        sub_blocks: u16,
        symbol_alignment: u8,
    },
}

impl FecParams {
    fn decode(reader: &mut CborReader<'_>) -> Result<Self, ManifestError> {
        let entry_count = reader.read_map_header()?;
        if entry_count == 0 {
            return Ok(Self::Empty);
        }
        let mut object_transfer_length = None;
        let mut symbol_size = None;
        let mut source_blocks = None;
        let mut sub_blocks = None;
        let mut symbol_alignment = None;
        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => object_transfer_length = Some(reader.read_uint()?),
                2 => symbol_size = Some(read_u16(reader, "raptorq_params.symbol_size")?),
                3 => source_blocks = Some(read_u8(reader, "raptorq_params.source_blocks")?),
                4 => sub_blocks = Some(read_u16(reader, "raptorq_params.sub_blocks")?),
                5 => symbol_alignment = Some(read_u8(reader, "raptorq_params.symbol_alignment")?),
                other => {
                    return Err(ManifestError::UnknownKey {
                        context: "raptorq_params",
                        key: other,
                    });
                }
            }
        }
        Ok(Self::RaptorQ {
            object_transfer_length: object_transfer_length.ok_or(ManifestError::MissingKey {
                context: "raptorq_params",
                key: 1,
            })?,
            symbol_size: symbol_size.ok_or(ManifestError::MissingKey {
                context: "raptorq_params",
                key: 2,
            })?,
            source_blocks: source_blocks.ok_or(ManifestError::MissingKey {
                context: "raptorq_params",
                key: 3,
            })?,
            sub_blocks: sub_blocks.ok_or(ManifestError::MissingKey {
                context: "raptorq_params",
                key: 4,
            })?,
            symbol_alignment: symbol_alignment.ok_or(ManifestError::MissingKey {
                context: "raptorq_params",
                key: 5,
            })?,
        })
    }
}

fn encode_fec_params(out: &mut Vec<u8>, fec: FecSpec) {
    match fec {
        FecSpec::None => write_map_header(out, 0),
        FecSpec::RaptorQ {
            object_transfer_length,
            symbol_size,
            source_blocks,
            sub_blocks,
            symbol_alignment,
        } => {
            write_map_header(out, 5);
            write_uint(out, 1);
            write_uint(out, object_transfer_length);
            write_uint(out, 2);
            write_uint(out, u64::from(symbol_size));
            write_uint(out, 3);
            write_uint(out, u64::from(source_blocks));
            write_uint(out, 4);
            write_uint(out, u64::from(sub_blocks));
            write_uint(out, 5);
            write_uint(out, u64::from(symbol_alignment));
        }
    }
}

fn read_signed(reader: &mut CborReader<'_>) -> Result<i64, ManifestError> {
    reader.read_int().map_err(ManifestError::from)
}

fn read_signed_i8(reader: &mut CborReader<'_>) -> Result<i8, ManifestError> {
    let value = read_signed(reader)?;
    i8::try_from(value).map_err(|_| ManifestError::FieldOutOfBounds {
        field: "zstd_params.level",
    })
}

fn read_bool(reader: &mut CborReader<'_>) -> Result<bool, ManifestError> {
    match reader.read_uint()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ManifestError::FieldOutOfBounds {
            field: "zstd_params.checksum_enabled",
        }),
    }
}

fn read_u8(reader: &mut CborReader<'_>, field: &'static str) -> Result<u8, ManifestError> {
    u8::try_from(reader.read_uint()?).map_err(|_| ManifestError::FieldOutOfBounds { field })
}

fn read_u16(reader: &mut CborReader<'_>, field: &'static str) -> Result<u16, ManifestError> {
    u16::try_from(reader.read_uint()?).map_err(|_| ManifestError::FieldOutOfBounds { field })
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, ManifestError> {
    u32::try_from(reader.read_uint()?).map_err(|_| ManifestError::FieldOutOfBounds { field })
}

fn read_bytes16(
    reader: &mut CborReader<'_>,
    field: &'static str,
) -> Result<[u8; 16], ManifestError> {
    <[u8; 16]>::try_from(reader.read_bytes()?)
        .map_err(|_| ManifestError::FieldOutOfBounds { field })
}

fn read_bytes32(
    reader: &mut CborReader<'_>,
    field: &'static str,
) -> Result<[u8; 32], ManifestError> {
    <[u8; 32]>::try_from(reader.read_bytes()?)
        .map_err(|_| ManifestError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{CompressionSpec, FecSpec, ManifestError, ManifestPayload};

    fn sample() -> ManifestPayload {
        ManifestPayload {
            batch_uuid: [1u8; 16],
            stream_uuid: [2u8; 16],
            stream_id: 7,
            sanitized_name: "report.csv".to_owned(),
            original_length: 1000,
            transformed_length: 1000,
            original_sha256: [3u8; 32],
            transformed_sha256: [3u8; 32],
            compression: CompressionSpec::None,
            fec: FecSpec::None,
            block_size: 256,
            symbol_size: 200,
            block_count: 4,
            final_block_len: 232,
            mime_hint: Some("text/csv".to_owned()),
            modified_at_unix_seconds: Some(-5),
            source_fingerprint_hash: [4u8; 32],
            resume_capability_hash: [5u8; 32],
            manifest_flags: 0,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let manifest = sample();
        let bytes = manifest.encode().expect("valid payload encodes");
        let decoded = ManifestPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, manifest);
    }

    #[test]
    fn zstd_and_raptorq_params_round_trip() {
        let mut manifest = sample();
        manifest.compression = CompressionSpec::Zstd {
            level: -3,
            pledged_source_size: 1000,
            checksum_enabled: true,
        };
        manifest.fec = FecSpec::RaptorQ {
            object_transfer_length: 1000,
            symbol_size: 200,
            source_blocks: 1,
            sub_blocks: 1,
            symbol_alignment: 4,
        };
        let bytes = manifest.encode().expect("valid payload encodes");
        let decoded = ManifestPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, manifest);
    }

    #[test]
    fn no_optional_fields_round_trips() {
        let mut manifest = sample();
        manifest.mime_hint = None;
        manifest.modified_at_unix_seconds = None;
        let bytes = manifest.encode().expect("valid payload encodes");
        let decoded = ManifestPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, manifest);
    }

    #[test]
    fn rejects_zero_stream_id() {
        let mut manifest = sample();
        manifest.stream_id = 0;
        assert!(matches!(
            manifest.validate(),
            Err(ManifestError::FieldOutOfBounds { field: "stream_id" })
        ));
    }

    #[test]
    fn rejects_inconsistent_block_count() {
        let mut manifest = sample();
        manifest.block_count = 999;
        assert_eq!(
            manifest.validate(),
            Err(ManifestError::InconsistentBlockCount)
        );
    }

    #[test]
    fn manifest_hash_is_deterministic_and_content_dependent() {
        let manifest = sample();
        let hash_1 = manifest.manifest_hash().expect("hashes");
        let hash_2 = manifest.manifest_hash().expect("hashes");
        assert_eq!(hash_1, hash_2);

        let mut different = sample();
        different.stream_id = 8;
        assert_ne!(different.manifest_hash().expect("hashes"), hash_1);
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            ManifestPayload::decode(&bytes),
            Err(ManifestError::MissingKey {
                context: "manifest",
                key: 1
            })
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::ManifestPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The MANIFEST decoder must never panic on arbitrary bytes, despite nested parameter maps.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let _ = ManifestPayload::decode(&bytes);
        }
    }
}
