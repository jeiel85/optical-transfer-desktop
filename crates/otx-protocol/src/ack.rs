//! Deterministic `ACK` (`0x22`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §13).
//!
//! ACK is replaceable state: a new ACK supersedes older ACK state for the streams it includes
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §12). This module only encodes/decodes one ACK frame's
//! bytes; rotation across successive frames when reports do not fit the budget is the sender's
//! job, not this codec's.

use crate::cbor::{
    CborError, CborReader, write_array_header, write_bytes, write_map_header, write_uint,
};

const MAX_STREAMS_PER_FRAME: usize = 64;
const MAX_ACTIVE_BLOCKS_PER_STREAM: usize = 16;
const MAX_MISSING_SOURCE_BITMAP_BYTES: usize = 512;
const MAX_PERMILLE: u16 = 1000;

/// Reverse-channel decode/link-quality metrics (`docs/19` §13 link report map).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkReport {
    /// Key 1: capture rate, frames per second ×100.
    pub capture_fps_x100: u16,
    /// Key 2: decode rate, frames per second ×100.
    pub decode_fps_x100: u16,
    /// Key 3: decode success rate in permille (0-1000).
    pub success_permille: u16,
    /// Key 4: median decode duration in microseconds.
    pub median_decode_us: u32,
    /// Key 5: estimated round-trip time in milliseconds.
    pub estimated_rtt_ms: u16,
    /// Key 6: requested optical profile ID; zero means none.
    pub requested_profile_id: u16,
    /// Key 7: receive queue depth.
    pub receive_queue_depth: u16,
    /// Key 8: thermal/load flag bits.
    pub thermal_load_flags: u32,
}

/// One active (not yet fully verified) block within a stream report (`docs/19` §13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveBlockReport {
    /// Key 1: block index.
    pub block_index: u32,
    /// Key 2: number of unique symbols received for this block so far.
    pub unique_symbol_count: u32,
    /// Key 3: decode state (0 collecting, 1 recoverable, 2 verified, 3 failed).
    pub decode_state: u8,
    /// Key 4: additional repair symbols requested for this block.
    pub requested_additional_repair_symbols: u16,
    /// Key 5: optional missing-source-symbol bitmap, max 512 bytes.
    pub missing_source_bitmap: Option<Vec<u8>>,
}

/// One stream's progress report within an ACK (`docs/19` §13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamReport {
    /// Key 1: nonzero stream ID.
    pub stream_id: u32,
    /// Key 2: highest contiguous completed block index; `0xFFFF_FFFF` means none yet.
    pub highest_contiguous_completed_block: u32,
    /// Key 3: active (in-progress) blocks, max 16 entries.
    pub active_blocks: Vec<ActiveBlockReport>,
    /// Key 4: total verified logical bytes for this stream.
    pub verified_logical_bytes: u64,
    /// Key 5: stream flag bits.
    pub stream_flags: u32,
}

/// Deterministic `ACK` payload (`docs/19` §13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckPayload {
    /// Key 1: monotonically increasing ACK epoch; stale epochs are ignored by the peer.
    pub ack_epoch: u32,
    /// Key 2: control sequence this ACK was generated in response to.
    pub reported_at_sequence: u32,
    /// Key 3: reverse-channel link-quality report.
    pub link: LinkReport,
    /// Key 4: per-stream progress reports, max 64 entries.
    pub streams: Vec<StreamReport>,
}

/// Errors validating or decoding an [`AckPayload`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AckError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A key outside the frame's declared map appeared.
    #[error("unknown ACK field key {key} in {context}")]
    UnknownKey {
        /// Which map the unknown key appeared in.
        context: &'static str,
        /// The unknown key.
        key: u64,
    },
    /// A mandatory key was absent.
    #[error("missing mandatory ACK field key {key} in {context}")]
    MissingKey {
        /// Which map the mandatory key was missing from.
        context: &'static str,
        /// The missing key.
        key: u64,
    },
}

impl LinkReport {
    const fn validate(&self) -> Result<(), AckError> {
        if self.success_permille > MAX_PERMILLE {
            return Err(AckError::FieldOutOfBounds {
                field: "link.success_permille",
            });
        }
        Ok(())
    }

    fn encode(&self, out: &mut Vec<u8>) {
        write_map_header(out, 8);
        write_uint(out, 1);
        write_uint(out, u64::from(self.capture_fps_x100));
        write_uint(out, 2);
        write_uint(out, u64::from(self.decode_fps_x100));
        write_uint(out, 3);
        write_uint(out, u64::from(self.success_permille));
        write_uint(out, 4);
        write_uint(out, u64::from(self.median_decode_us));
        write_uint(out, 5);
        write_uint(out, u64::from(self.estimated_rtt_ms));
        write_uint(out, 6);
        write_uint(out, u64::from(self.requested_profile_id));
        write_uint(out, 7);
        write_uint(out, u64::from(self.receive_queue_depth));
        write_uint(out, 8);
        write_uint(out, u64::from(self.thermal_load_flags));
    }

    fn decode(reader: &mut CborReader<'_>) -> Result<Self, AckError> {
        let entry_count = reader.read_map_header()?;
        let mut capture_fps_x100 = None;
        let mut decode_fps_x100 = None;
        let mut success_permille = None;
        let mut median_decode_us = None;
        let mut estimated_rtt_ms = None;
        let mut requested_profile_id = None;
        let mut receive_queue_depth = None;
        let mut thermal_load_flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => capture_fps_x100 = Some(read_u16(reader, "link.capture_fps_x100")?),
                2 => decode_fps_x100 = Some(read_u16(reader, "link.decode_fps_x100")?),
                3 => success_permille = Some(read_u16(reader, "link.success_permille")?),
                4 => median_decode_us = Some(read_u32(reader, "link.median_decode_us")?),
                5 => estimated_rtt_ms = Some(read_u16(reader, "link.estimated_rtt_ms")?),
                6 => requested_profile_id = Some(read_u16(reader, "link.requested_profile_id")?),
                7 => receive_queue_depth = Some(read_u16(reader, "link.receive_queue_depth")?),
                8 => thermal_load_flags = Some(read_u32(reader, "link.thermal_load_flags")?),
                other => {
                    return Err(AckError::UnknownKey {
                        context: "link",
                        key: other,
                    });
                }
            }
        }

        let report = Self {
            capture_fps_x100: capture_fps_x100.ok_or(AckError::MissingKey {
                context: "link",
                key: 1,
            })?,
            decode_fps_x100: decode_fps_x100.ok_or(AckError::MissingKey {
                context: "link",
                key: 2,
            })?,
            success_permille: success_permille.ok_or(AckError::MissingKey {
                context: "link",
                key: 3,
            })?,
            median_decode_us: median_decode_us.ok_or(AckError::MissingKey {
                context: "link",
                key: 4,
            })?,
            estimated_rtt_ms: estimated_rtt_ms.ok_or(AckError::MissingKey {
                context: "link",
                key: 5,
            })?,
            requested_profile_id: requested_profile_id.ok_or(AckError::MissingKey {
                context: "link",
                key: 6,
            })?,
            receive_queue_depth: receive_queue_depth.ok_or(AckError::MissingKey {
                context: "link",
                key: 7,
            })?,
            thermal_load_flags: thermal_load_flags.ok_or(AckError::MissingKey {
                context: "link",
                key: 8,
            })?,
        };
        report.validate()?;
        Ok(report)
    }
}

impl ActiveBlockReport {
    fn encode(&self, out: &mut Vec<u8>) {
        let entry_count = 4 + usize::from(self.missing_source_bitmap.is_some());
        write_map_header(out, entry_count);
        write_uint(out, 1);
        write_uint(out, u64::from(self.block_index));
        write_uint(out, 2);
        write_uint(out, u64::from(self.unique_symbol_count));
        write_uint(out, 3);
        write_uint(out, u64::from(self.decode_state));
        write_uint(out, 4);
        write_uint(out, u64::from(self.requested_additional_repair_symbols));
        if let Some(bitmap) = &self.missing_source_bitmap {
            write_uint(out, 5);
            write_bytes(out, bitmap);
        }
    }

    fn decode(reader: &mut CborReader<'_>) -> Result<Self, AckError> {
        let entry_count = reader.read_map_header()?;
        let mut block_index = None;
        let mut unique_symbol_count = None;
        let mut decode_state = None;
        let mut requested_additional_repair_symbols = None;
        let mut missing_source_bitmap = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => block_index = Some(read_u32(reader, "active_block.block_index")?),
                2 => {
                    unique_symbol_count =
                        Some(read_u32(reader, "active_block.unique_symbol_count")?);
                }
                3 => decode_state = Some(read_u8(reader, "active_block.decode_state")?),
                4 => {
                    requested_additional_repair_symbols = Some(read_u16(
                        reader,
                        "active_block.requested_additional_repair_symbols",
                    )?);
                }
                5 => {
                    let bitmap = reader.read_bytes()?;
                    if bitmap.len() > MAX_MISSING_SOURCE_BITMAP_BYTES {
                        return Err(AckError::FieldOutOfBounds {
                            field: "active_block.missing_source_bitmap",
                        });
                    }
                    missing_source_bitmap = Some(bitmap.to_vec());
                }
                other => {
                    return Err(AckError::UnknownKey {
                        context: "active_block",
                        key: other,
                    });
                }
            }
        }

        Ok(Self {
            block_index: block_index.ok_or(AckError::MissingKey {
                context: "active_block",
                key: 1,
            })?,
            unique_symbol_count: unique_symbol_count.ok_or(AckError::MissingKey {
                context: "active_block",
                key: 2,
            })?,
            decode_state: decode_state.ok_or(AckError::MissingKey {
                context: "active_block",
                key: 3,
            })?,
            requested_additional_repair_symbols: requested_additional_repair_symbols.ok_or(
                AckError::MissingKey {
                    context: "active_block",
                    key: 4,
                },
            )?,
            missing_source_bitmap,
        })
    }
}

impl StreamReport {
    const fn validate(&self) -> Result<(), AckError> {
        if self.stream_id == 0 {
            return Err(AckError::FieldOutOfBounds {
                field: "stream.stream_id",
            });
        }
        if self.active_blocks.len() > MAX_ACTIVE_BLOCKS_PER_STREAM {
            return Err(AckError::FieldOutOfBounds {
                field: "stream.active_blocks",
            });
        }
        Ok(())
    }

    fn encode(&self, out: &mut Vec<u8>) {
        write_map_header(out, 5);
        write_uint(out, 1);
        write_uint(out, u64::from(self.stream_id));
        write_uint(out, 2);
        write_uint(out, u64::from(self.highest_contiguous_completed_block));
        write_uint(out, 3);
        write_array_header(out, self.active_blocks.len());
        for block in &self.active_blocks {
            block.encode(out);
        }
        write_uint(out, 4);
        write_uint(out, self.verified_logical_bytes);
        write_uint(out, 5);
        write_uint(out, u64::from(self.stream_flags));
    }

    fn decode(reader: &mut CborReader<'_>) -> Result<Self, AckError> {
        let entry_count = reader.read_map_header()?;
        let mut stream_id = None;
        let mut highest_contiguous_completed_block = None;
        let mut active_blocks = None;
        let mut verified_logical_bytes = None;
        let mut stream_flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => stream_id = Some(read_u32(reader, "stream.stream_id")?),
                2 => {
                    highest_contiguous_completed_block = Some(read_u32(
                        reader,
                        "stream.highest_contiguous_completed_block",
                    )?);
                }
                3 => {
                    let len = reader.read_array_header()?;
                    if len > MAX_ACTIVE_BLOCKS_PER_STREAM {
                        return Err(AckError::FieldOutOfBounds {
                            field: "stream.active_blocks",
                        });
                    }
                    let mut blocks = Vec::with_capacity(len);
                    for _ in 0..len {
                        blocks.push(ActiveBlockReport::decode(reader)?);
                    }
                    active_blocks = Some(blocks);
                }
                4 => verified_logical_bytes = Some(reader.read_uint()?),
                5 => stream_flags = Some(read_u32(reader, "stream.stream_flags")?),
                other => {
                    return Err(AckError::UnknownKey {
                        context: "stream",
                        key: other,
                    });
                }
            }
        }

        let report = Self {
            stream_id: stream_id.ok_or(AckError::MissingKey {
                context: "stream",
                key: 1,
            })?,
            highest_contiguous_completed_block: highest_contiguous_completed_block.ok_or(
                AckError::MissingKey {
                    context: "stream",
                    key: 2,
                },
            )?,
            active_blocks: active_blocks.ok_or(AckError::MissingKey {
                context: "stream",
                key: 3,
            })?,
            verified_logical_bytes: verified_logical_bytes.ok_or(AckError::MissingKey {
                context: "stream",
                key: 4,
            })?,
            stream_flags: stream_flags.ok_or(AckError::MissingKey {
                context: "stream",
                key: 5,
            })?,
        };
        report.validate()?;
        Ok(report)
    }
}

impl AckPayload {
    /// Validates field bounds (`docs/19` §13), including nested link/stream/block reports.
    ///
    /// # Errors
    /// Returns [`AckError::FieldOutOfBounds`] naming the first violated field.
    pub fn validate(&self) -> Result<(), AckError> {
        self.link.validate()?;
        if self.streams.len() > MAX_STREAMS_PER_FRAME {
            return Err(AckError::FieldOutOfBounds { field: "streams" });
        }
        for stream in &self.streams {
            stream.validate()?;
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns [`AckError::FieldOutOfBounds`] if a field fails [`Self::validate`].
    pub fn encode(&self) -> Result<Vec<u8>, AckError> {
        self.validate()?;

        let mut out = Vec::new();
        write_map_header(&mut out, 4);
        write_uint(&mut out, 1);
        write_uint(&mut out, u64::from(self.ack_epoch));
        write_uint(&mut out, 2);
        write_uint(&mut out, u64::from(self.reported_at_sequence));
        write_uint(&mut out, 3);
        self.link.encode(&mut out);
        write_uint(&mut out, 4);
        write_array_header(&mut out, self.streams.len());
        for stream in &self.streams {
            stream.encode(&mut out);
        }

        Ok(out)
    }

    /// Decodes and validates a canonical `ACK` payload.
    ///
    /// # Errors
    /// Returns [`AckError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, AckError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut ack_epoch = None;
        let mut reported_at_sequence = None;
        let mut link = None;
        let mut streams = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => ack_epoch = Some(read_u32(&mut reader, "ack_epoch")?),
                2 => reported_at_sequence = Some(read_u32(&mut reader, "reported_at_sequence")?),
                3 => link = Some(LinkReport::decode(&mut reader)?),
                4 => {
                    let len = reader.read_array_header()?;
                    if len > MAX_STREAMS_PER_FRAME {
                        return Err(AckError::FieldOutOfBounds { field: "streams" });
                    }
                    let mut list = Vec::with_capacity(len);
                    for _ in 0..len {
                        list.push(StreamReport::decode(&mut reader)?);
                    }
                    streams = Some(list);
                }
                other => {
                    return Err(AckError::UnknownKey {
                        context: "ack",
                        key: other,
                    });
                }
            }
        }
        reader.expect_exhausted()?;

        let payload = Self {
            ack_epoch: ack_epoch.ok_or(AckError::MissingKey {
                context: "ack",
                key: 1,
            })?,
            reported_at_sequence: reported_at_sequence.ok_or(AckError::MissingKey {
                context: "ack",
                key: 2,
            })?,
            link: link.ok_or(AckError::MissingKey {
                context: "ack",
                key: 3,
            })?,
            streams: streams.ok_or(AckError::MissingKey {
                context: "ack",
                key: 4,
            })?,
        };
        payload.validate()?;
        Ok(payload)
    }
}

fn read_u8(reader: &mut CborReader<'_>, field: &'static str) -> Result<u8, AckError> {
    u8::try_from(reader.read_uint()?).map_err(|_| AckError::FieldOutOfBounds { field })
}

fn read_u16(reader: &mut CborReader<'_>, field: &'static str) -> Result<u16, AckError> {
    u16::try_from(reader.read_uint()?).map_err(|_| AckError::FieldOutOfBounds { field })
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, AckError> {
    u32::try_from(reader.read_uint()?).map_err(|_| AckError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{AckError, AckPayload, ActiveBlockReport, LinkReport, StreamReport};

    fn sample_link() -> LinkReport {
        LinkReport {
            capture_fps_x100: 3000,
            decode_fps_x100: 2800,
            success_permille: 950,
            median_decode_us: 4200,
            estimated_rtt_ms: 80,
            requested_profile_id: 0,
            receive_queue_depth: 2,
            thermal_load_flags: 0,
        }
    }

    fn sample() -> AckPayload {
        AckPayload {
            ack_epoch: 1,
            reported_at_sequence: 10,
            link: sample_link(),
            streams: vec![StreamReport {
                stream_id: 7,
                highest_contiguous_completed_block: 3,
                active_blocks: vec![ActiveBlockReport {
                    block_index: 4,
                    unique_symbol_count: 12,
                    decode_state: 1,
                    requested_additional_repair_symbols: 2,
                    missing_source_bitmap: Some(vec![0xAB, 0xCD]),
                }],
                verified_logical_bytes: 1_048_576,
                stream_flags: 0,
            }],
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let ack = sample();
        let bytes = ack.encode().expect("valid payload encodes");
        let decoded = AckPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, ack);
    }

    #[test]
    fn empty_streams_round_trips() {
        let mut ack = sample();
        ack.streams.clear();
        let bytes = ack.encode().expect("valid payload encodes");
        let decoded = AckPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, ack);
    }

    #[test]
    fn no_missing_source_bitmap_round_trips() {
        let mut ack = sample();
        ack.streams[0].active_blocks[0].missing_source_bitmap = None;
        let bytes = ack.encode().expect("valid payload encodes");
        let decoded = AckPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, ack);
    }

    #[test]
    fn rejects_zero_stream_id() {
        let mut ack = sample();
        ack.streams[0].stream_id = 0;
        assert!(matches!(
            ack.validate(),
            Err(AckError::FieldOutOfBounds {
                field: "stream.stream_id"
            })
        ));
    }

    #[test]
    fn rejects_success_permille_over_bound() {
        let mut ack = sample();
        ack.link.success_permille = 1001;
        assert!(matches!(
            ack.validate(),
            Err(AckError::FieldOutOfBounds {
                field: "link.success_permille"
            })
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            AckPayload::decode(&bytes),
            Err(AckError::MissingKey {
                context: "ack",
                key: 1
            })
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::AckPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The ACK decoder must never panic on arbitrary bytes, despite its nested maps/arrays.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let _ = AckPayload::decode(&bytes);
        }
    }
}
