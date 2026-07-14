//! Deterministic `BATCH_OFFER` (`0x10`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §9).

use crate::cbor::{
    CborError, CborReader, write_array_header, write_bytes, write_map_header, write_text,
    write_uint,
};

const MAX_FILE_COUNT: usize = 1024;
const MAX_SENDER_NOTE_BYTES: usize = 256;
const MAX_DISPLAY_NAME_BYTES: usize = 255;
const MAX_MIME_HINT_BYTES: usize = 128;

/// One file's summary within a `BATCH_OFFER` (`docs/19` §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSummary {
    /// Key 1: stable stream identity.
    pub stream_uuid: [u8; 16],
    /// Key 2: sanitized display name, 1-255 UTF-8 bytes.
    pub sanitized_display_name: String,
    /// Key 3: original byte size.
    pub original_byte_size: u64,
    /// Key 4: optional MIME hint, max 128 ASCII bytes.
    pub mime_hint: Option<String>,
    /// Key 5: flag bits.
    pub flags: u32,
}

/// Deterministic `BATCH_OFFER` payload (`docs/19` §9). Excludes file content; may omit full
/// digests until `MANIFEST`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchOfferPayload {
    /// Key 1: batch identity.
    pub batch_uuid: [u8; 16],
    /// Key 3: total original bytes across every file.
    pub total_original_bytes: u64,
    /// Key 4: per-file summaries, 1-1024 entries; declared `file count` (key 2) is this length.
    pub files: Vec<FileSummary>,
    /// Key 5: optional sender note, max 256 UTF-8 bytes.
    pub sender_note: Option<String>,
    /// Key 6: policy flag bits.
    pub policy_flags: u32,
}

/// Errors validating or decoding a [`BatchOfferPayload`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BatchOfferError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The declared file count did not match the `files` array length, or the sum of per-file
    /// original byte sizes did not match `total_original_bytes` (`docs/19` §9: "must agree using
    /// checked arithmetic").
    #[error("file count/total byte sum did not agree with the files array")]
    Inconsistent,
    /// A key outside a frame's declared map appeared.
    #[error("unknown BATCH_OFFER field key {key} in {context}")]
    UnknownKey {
        /// Which map the unknown key appeared in.
        context: &'static str,
        /// The unknown key.
        key: u64,
    },
    /// A mandatory key was absent.
    #[error("missing mandatory BATCH_OFFER field key {key} in {context}")]
    MissingKey {
        /// Which map the mandatory key was missing from.
        context: &'static str,
        /// The missing key.
        key: u64,
    },
}

impl FileSummary {
    fn validate(&self) -> Result<(), BatchOfferError> {
        if self.sanitized_display_name.is_empty()
            || self.sanitized_display_name.len() > MAX_DISPLAY_NAME_BYTES
        {
            return Err(BatchOfferError::FieldOutOfBounds {
                field: "file.sanitized_display_name",
            });
        }
        if let Some(hint) = &self.mime_hint
            && (hint.len() > MAX_MIME_HINT_BYTES || !hint.is_ascii())
        {
            return Err(BatchOfferError::FieldOutOfBounds {
                field: "file.mime_hint",
            });
        }
        Ok(())
    }

    fn encode(&self, out: &mut Vec<u8>) {
        let entry_count = 4 + usize::from(self.mime_hint.is_some());
        write_map_header(out, entry_count);
        write_uint(out, 1);
        write_bytes(out, &self.stream_uuid);
        write_uint(out, 2);
        write_text(out, &self.sanitized_display_name);
        write_uint(out, 3);
        write_uint(out, self.original_byte_size);
        if let Some(hint) = &self.mime_hint {
            write_uint(out, 4);
            write_text(out, hint);
        }
        write_uint(out, 5);
        write_uint(out, u64::from(self.flags));
    }

    fn decode(reader: &mut CborReader<'_>) -> Result<Self, BatchOfferError> {
        let entry_count = reader.read_map_header()?;
        let mut stream_uuid = None;
        let mut sanitized_display_name = None;
        let mut original_byte_size = None;
        let mut mime_hint = None;
        let mut flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => {
                    let bytes = reader.read_bytes()?;
                    stream_uuid = Some(<[u8; 16]>::try_from(bytes).map_err(|_| {
                        BatchOfferError::FieldOutOfBounds {
                            field: "file.stream_uuid",
                        }
                    })?);
                }
                2 => sanitized_display_name = Some(reader.read_text()?.to_owned()),
                3 => original_byte_size = Some(reader.read_uint()?),
                4 => mime_hint = Some(reader.read_text()?.to_owned()),
                5 => flags = Some(read_u32(reader, "file.flags")?),
                other => {
                    return Err(BatchOfferError::UnknownKey {
                        context: "file",
                        key: other,
                    });
                }
            }
        }

        let summary = Self {
            stream_uuid: stream_uuid.ok_or(BatchOfferError::MissingKey {
                context: "file",
                key: 1,
            })?,
            sanitized_display_name: sanitized_display_name.ok_or(BatchOfferError::MissingKey {
                context: "file",
                key: 2,
            })?,
            original_byte_size: original_byte_size.ok_or(BatchOfferError::MissingKey {
                context: "file",
                key: 3,
            })?,
            mime_hint,
            flags: flags.ok_or(BatchOfferError::MissingKey {
                context: "file",
                key: 5,
            })?,
        };
        summary.validate()?;
        Ok(summary)
    }
}

impl BatchOfferPayload {
    /// Validates field bounds and checked cross-field arithmetic (`docs/19` §9).
    ///
    /// # Errors
    /// Returns [`BatchOfferError::FieldOutOfBounds`] or [`BatchOfferError::Inconsistent`].
    pub fn validate(&self) -> Result<(), BatchOfferError> {
        if self.files.is_empty() || self.files.len() > MAX_FILE_COUNT {
            return Err(BatchOfferError::FieldOutOfBounds { field: "files" });
        }
        if let Some(note) = &self.sender_note
            && note.len() > MAX_SENDER_NOTE_BYTES
        {
            return Err(BatchOfferError::FieldOutOfBounds {
                field: "sender_note",
            });
        }
        for file in &self.files {
            file.validate()?;
        }
        let mut sum: u64 = 0;
        for file in &self.files {
            sum = sum
                .checked_add(file.original_byte_size)
                .ok_or(BatchOfferError::Inconsistent)?;
        }
        if sum != self.total_original_bytes {
            return Err(BatchOfferError::Inconsistent);
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns an error if [`Self::validate`] fails.
    pub fn encode(&self) -> Result<Vec<u8>, BatchOfferError> {
        self.validate()?;
        let file_count = u16::try_from(self.files.len())
            .map_err(|_| BatchOfferError::FieldOutOfBounds { field: "files" })?;

        let mut out = Vec::new();
        // Mandatory keys 1, 2, 3, 4, 6, plus optional key 5.
        let entry_count = 5 + usize::from(self.sender_note.is_some());
        write_map_header(&mut out, entry_count);
        write_uint(&mut out, 1);
        write_bytes(&mut out, &self.batch_uuid);
        write_uint(&mut out, 2);
        write_uint(&mut out, u64::from(file_count));
        write_uint(&mut out, 3);
        write_uint(&mut out, self.total_original_bytes);
        write_uint(&mut out, 4);
        write_array_header(&mut out, self.files.len());
        for file in &self.files {
            file.encode(&mut out);
        }
        if let Some(note) = &self.sender_note {
            write_uint(&mut out, 5);
            write_text(&mut out, note);
        }
        write_uint(&mut out, 6);
        write_uint(&mut out, u64::from(self.policy_flags));

        Ok(out)
    }

    /// Decodes and validates a canonical `BATCH_OFFER` payload.
    ///
    /// # Errors
    /// Returns [`BatchOfferError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, BatchOfferError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut batch_uuid = None;
        let mut file_count: Option<u16> = None;
        let mut total_original_bytes = None;
        let mut files: Option<Vec<FileSummary>> = None;
        let mut sender_note = None;
        let mut policy_flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => {
                    let bytes = reader.read_bytes()?;
                    batch_uuid = Some(<[u8; 16]>::try_from(bytes).map_err(|_| {
                        BatchOfferError::FieldOutOfBounds {
                            field: "batch_uuid",
                        }
                    })?);
                }
                2 => {
                    file_count = Some(u16::try_from(reader.read_uint()?).map_err(|_| {
                        BatchOfferError::FieldOutOfBounds {
                            field: "file_count",
                        }
                    })?);
                }
                3 => total_original_bytes = Some(reader.read_uint()?),
                4 => {
                    let len = reader.read_array_header()?;
                    if len > MAX_FILE_COUNT {
                        return Err(BatchOfferError::FieldOutOfBounds { field: "files" });
                    }
                    let mut list = Vec::with_capacity(len);
                    for _ in 0..len {
                        list.push(FileSummary::decode(&mut reader)?);
                    }
                    files = Some(list);
                }
                5 => sender_note = Some(reader.read_text()?.to_owned()),
                6 => policy_flags = Some(read_u32(&mut reader, "policy_flags")?),
                other => {
                    return Err(BatchOfferError::UnknownKey {
                        context: "batch_offer",
                        key: other,
                    });
                }
            }
        }
        reader.expect_exhausted()?;

        // Checked in ascending key order so the reported `MissingKey` is always the lowest
        // absent key, regardless of which fields happen to be stored outside the struct literal.
        let Some(batch_uuid) = batch_uuid else {
            return Err(BatchOfferError::MissingKey {
                context: "batch_offer",
                key: 1,
            });
        };
        let Some(file_count) = file_count else {
            return Err(BatchOfferError::MissingKey {
                context: "batch_offer",
                key: 2,
            });
        };
        let Some(total_original_bytes) = total_original_bytes else {
            return Err(BatchOfferError::MissingKey {
                context: "batch_offer",
                key: 3,
            });
        };
        let Some(files) = files else {
            return Err(BatchOfferError::MissingKey {
                context: "batch_offer",
                key: 4,
            });
        };
        let Some(policy_flags) = policy_flags else {
            return Err(BatchOfferError::MissingKey {
                context: "batch_offer",
                key: 6,
            });
        };

        if usize::from(file_count) != files.len() {
            return Err(BatchOfferError::Inconsistent);
        }

        let payload = Self {
            batch_uuid,
            total_original_bytes,
            files,
            sender_note,
            policy_flags,
        };
        payload.validate()?;
        Ok(payload)
    }
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, BatchOfferError> {
    u32::try_from(reader.read_uint()?).map_err(|_| BatchOfferError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{BatchOfferError, BatchOfferPayload, FileSummary};

    fn sample() -> BatchOfferPayload {
        BatchOfferPayload {
            batch_uuid: [1u8; 16],
            total_original_bytes: 300,
            files: vec![
                FileSummary {
                    stream_uuid: [2u8; 16],
                    sanitized_display_name: "a.txt".to_owned(),
                    original_byte_size: 100,
                    mime_hint: Some("text/plain".to_owned()),
                    flags: 0,
                },
                FileSummary {
                    stream_uuid: [3u8; 16],
                    sanitized_display_name: "b.bin".to_owned(),
                    original_byte_size: 200,
                    mime_hint: None,
                    flags: 0,
                },
            ],
            sender_note: Some("here are your files".to_owned()),
            policy_flags: 0,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let offer = sample();
        let bytes = offer.encode().expect("valid payload encodes");
        let decoded = BatchOfferPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, offer);
    }

    #[test]
    fn no_sender_note_round_trips() {
        let mut offer = sample();
        offer.sender_note = None;
        let bytes = offer.encode().expect("valid payload encodes");
        let decoded = BatchOfferPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, offer);
    }

    #[test]
    fn rejects_mismatched_total_bytes() {
        let mut offer = sample();
        offer.total_original_bytes = 999;
        assert_eq!(offer.validate(), Err(BatchOfferError::Inconsistent));
    }

    #[test]
    fn rejects_empty_files() {
        let mut offer = sample();
        offer.files.clear();
        assert!(matches!(
            offer.validate(),
            Err(BatchOfferError::FieldOutOfBounds { field: "files" })
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            BatchOfferPayload::decode(&bytes),
            Err(BatchOfferError::MissingKey {
                context: "batch_offer",
                key: 1
            })
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::BatchOfferPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The BATCH_OFFER decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let _ = BatchOfferPayload::decode(&bytes);
        }
    }
}
