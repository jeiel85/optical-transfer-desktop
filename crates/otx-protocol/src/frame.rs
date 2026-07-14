//! OTX/1 fixed frame header, CRC-32 validation, and checked encode/decode
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §3, `docs/15_API_CONTRACTS.md` §3).
//!
//! CRC-32 here is the standard IEEE/zlib polynomial (matching
//! `test-vectors/generate_vectors.py`'s `zlib.crc32`), used only for fast structural corruption
//! rejection, never as a security mechanism (`docs/03` §3, `docs/14_CODING_STANDARDS.md` §11).
//! AEAD authentication of encrypted payloads is a separate step performed by `otx-crypto`.

use crate::{
    FIXED_HEADER_LEN, FrameSequence, FrameType, HARD_MAX_FRAME_BYTES, OTX_MAGIC, SessionId,
};

/// OTX/1 protocol major version this build speaks.
pub const PROTOCOL_VERSION_MAJOR: u8 = 1;
/// OTX/1 protocol minor version this build speaks.
pub const PROTOCOL_VERSION_MINOR: u8 = 0;
/// Byte length of the trailing frame CRC-32.
pub const FRAME_CRC_LEN: usize = 4;
/// Value the wire `header_len` field must equal (`docs/03` §3: "MUST equal 48 in OTX/1").
const HEADER_LEN_FIELD: u16 = 48;

/// Bit flags carried in the fixed header's `flags` byte (`docs/03` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameFlags(pub u8);

impl FrameFlags {
    /// Payload is AEAD protected.
    pub const ENCRYPTED: u8 = 0x01;
    /// Logical data has negotiated compression.
    pub const COMPRESSED: u8 = 0x02;
    /// Payload contains an FEC symbol.
    pub const FEC: u8 = 0x04;
    /// Final item in a logical sequence.
    pub const FINAL: u8 = 0x08;
    /// Sender intentionally repeated content.
    pub const RETRANSMIT: u8 = 0x10;
    /// Unknown frame may be ignored.
    pub const OPTIONAL: u8 = 0x20;
    /// Control scheduler should prioritize.
    pub const PRIORITY: u8 = 0x40;

    /// Reports whether every bit set in `flag` is also set in `self`.
    #[must_use]
    pub const fn contains(self, flag: u8) -> bool {
        self.0 & flag == flag
    }

    /// Returns `self` with `flag`'s bits set.
    #[must_use]
    pub const fn with(self, flag: u8) -> Self {
        Self(self.0 | flag)
    }
}

/// Decoded fixed 48-byte OTX/1 header (`docs/03` §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// Protocol major version; this build only accepts [`PROTOCOL_VERSION_MAJOR`].
    pub version_major: u8,
    /// Protocol minor version, informational for this build.
    pub version_minor: u8,
    /// Wire frame type.
    pub frame_type: FrameType,
    /// Flag bits.
    pub flags: FrameFlags,
    /// Zero during initial HELLO; the derived session identifier afterward.
    pub session_id: SessionId,
    /// Zero for the control stream, nonzero for a file stream.
    pub stream_id: u32,
    /// Monotonically increasing per-direction sequence number.
    pub sequence: FrameSequence,
    /// Latest peer control sequence this endpoint has processed, or zero.
    pub ack_sequence: FrameSequence,
    /// Payload length in bytes, excluding the header and final CRC.
    pub payload_len: u16,
}

/// A frame ready to encode: header fields plus its plaintext-or-ciphertext payload
/// (`docs/15_API_CONTRACTS.md` §3).
#[derive(Debug, Clone)]
pub struct OutboundFrame {
    /// Wire frame type.
    pub frame_type: FrameType,
    /// Flag bits to set.
    pub flags: FrameFlags,
    /// Session identifier (all-zero for pre-key HELLO).
    pub session_id: SessionId,
    /// Zero for the control stream, nonzero for a file stream.
    pub stream_id: u32,
    /// This direction's next sequence number.
    pub sequence: FrameSequence,
    /// Latest peer control sequence processed, or zero.
    pub ack_sequence: FrameSequence,
    /// Plaintext payload for unencrypted frames, or ciphertext-plus-tag for encrypted ones.
    pub payload: Vec<u8>,
}

/// Marks that a decoded frame passed structural CRC checks.
///
/// AEAD authentication of an `ENCRYPTED` frame's payload is a separate step performed by
/// `otx-crypto`, not this crate (`docs/15` §3: "It does not perform AEAD authentication").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityStatus {
    /// Header and frame CRC-32 both matched.
    CrcValid,
}

/// A frame decoded from the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFrame {
    /// Decoded fixed header.
    pub header: FrameHeader,
    /// Raw payload bytes (plaintext or ciphertext-plus-tag, per `header.flags`).
    pub payload: Vec<u8>,
    /// Structural integrity outcome.
    pub integrity: IntegrityStatus,
}

/// Negotiated bounds a decoder enforces (`docs/03` §3.1).
#[derive(Debug, Clone, Copy)]
pub struct FrameLimits {
    /// Negotiated maximum total frame size in bytes (header + payload + CRC).
    pub max_frame_bytes: usize,
}

impl FrameLimits {
    /// The hard implementation cap before any codec-specific negotiation
    /// (`docs/03` §3.1, [`HARD_MAX_FRAME_BYTES`]).
    #[must_use]
    pub const fn hard_cap() -> Self {
        Self {
            max_frame_bytes: HARD_MAX_FRAME_BYTES,
        }
    }

    /// The smaller of the negotiated bound and the hard implementation cap.
    #[must_use]
    pub const fn effective_max(self) -> usize {
        if self.max_frame_bytes < HARD_MAX_FRAME_BYTES {
            self.max_frame_bytes
        } else {
            HARD_MAX_FRAME_BYTES
        }
    }
}

/// Errors from encoding or decoding an OTX/1 frame (`docs/14_CODING_STANDARDS.md` §2.3).
#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum FrameError {
    /// Fewer bytes are present than the fixed header plus trailing CRC require.
    #[error("frame is shorter than the 48-byte fixed header plus trailing CRC")]
    Truncated,
    /// The first four bytes are not `OTX1`.
    #[error("frame does not start with the OTX1 magic bytes")]
    BadMagic,
    /// `version_major` is not one this build speaks.
    #[error("unsupported protocol version {major}.{minor}")]
    UnsupportedVersion {
        /// Wire `version_major` value.
        major: u8,
        /// Wire `version_minor` value.
        minor: u8,
    },
    /// The `frame_type` byte is not a known OTX/1 frame type.
    #[error("unknown frame type byte {0:#04x}")]
    InvalidFrameType(u8),
    /// The wire `header_len` field is not 48.
    #[error("header_len field is {actual}, must equal 48")]
    BadHeaderLen {
        /// The value actually present on the wire.
        actual: u16,
    },
    /// The reserved header bytes are nonzero.
    #[error("reserved header bytes are nonzero")]
    ReservedNonzero,
    /// The computed header CRC-32 does not match the wire value.
    #[error("header CRC-32 mismatch")]
    HeaderCrcMismatch,
    /// The computed frame CRC-32 does not match the wire value.
    #[error("frame CRC-32 mismatch")]
    FrameCrcMismatch,
    /// Bytes remain after the frame that `payload_len` does not account for.
    #[error("{extra} trailing byte(s) not accounted for by payload_len")]
    TrailingBytes {
        /// Count of unaccounted-for trailing bytes.
        extra: usize,
    },
    /// The encoded or wire frame size exceeds the negotiated/hard maximum.
    #[error("frame size {actual} exceeds the negotiated maximum {maximum}")]
    FrameTooLarge {
        /// The size that was rejected.
        actual: usize,
        /// The limit it was checked against.
        maximum: usize,
    },
    /// The payload is too large to fit the 16-bit `payload_len` field.
    #[error("payload of {actual} bytes does not fit the 16-bit payload_len field")]
    PayloadTooLarge {
        /// The payload length that did not fit.
        actual: usize,
    },
}

impl TryFrom<u8> for FrameType {
    type Error = FrameError;

    fn try_from(value: u8) -> Result<Self, FrameError> {
        match value {
            0x01 => Ok(Self::Hello),
            0x02 => Ok(Self::HelloAck),
            0x03 => Ok(Self::KeyConfirm),
            0x04 => Ok(Self::Calibrate),
            0x05 => Ok(Self::Keepalive),
            0x06 => Ok(Self::CapsUpdate),
            0x10 => Ok(Self::BatchOffer),
            0x11 => Ok(Self::BatchAccept),
            0x12 => Ok(Self::Manifest),
            0x20 => Ok(Self::Data),
            0x21 => Ok(Self::Repair),
            0x22 => Ok(Self::Ack),
            0x23 => Ok(Self::Flow),
            0x30 => Ok(Self::Fin),
            0x31 => Ok(Self::FinAck),
            0x32 => Ok(Self::Cancel),
            0x33 => Ok(Self::Error),
            0x34 => Ok(Self::ResumeOffer),
            0x35 => Ok(Self::ResumeAccept),
            other => Err(FrameError::InvalidFrameType(other)),
        }
    }
}

impl FrameType {
    /// The wire byte for this frame type.
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        self as u8
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

/// Encodes `frame` into wire bytes, computing both CRC-32 fields.
///
/// # Errors
///
/// Returns [`FrameError::PayloadTooLarge`] if the payload does not fit the 16-bit `payload_len`
/// field, or [`FrameError::FrameTooLarge`] if the encoded frame would exceed `limits`.
pub fn encode_frame(frame: &OutboundFrame, limits: FrameLimits) -> Result<Vec<u8>, FrameError> {
    let payload_len =
        u16::try_from(frame.payload.len()).map_err(|_| FrameError::PayloadTooLarge {
            actual: frame.payload.len(),
        })?;

    let maximum = limits.effective_max();
    let total_len = FIXED_HEADER_LEN
        .checked_add(frame.payload.len())
        .and_then(|n| n.checked_add(FRAME_CRC_LEN))
        .ok_or(FrameError::FrameTooLarge {
            actual: usize::MAX,
            maximum,
        })?;
    if total_len > maximum {
        return Err(FrameError::FrameTooLarge {
            actual: total_len,
            maximum,
        });
    }

    let mut bytes = Vec::with_capacity(total_len);
    bytes.extend_from_slice(&OTX_MAGIC);
    bytes.push(PROTOCOL_VERSION_MAJOR);
    bytes.push(PROTOCOL_VERSION_MINOR);
    bytes.push(frame.frame_type.to_byte());
    bytes.push(frame.flags.0);
    bytes.extend_from_slice(&frame.session_id.0);
    bytes.extend_from_slice(&frame.stream_id.to_be_bytes());
    bytes.extend_from_slice(&frame.sequence.0.to_be_bytes());
    bytes.extend_from_slice(&frame.ack_sequence.0.to_be_bytes());
    bytes.extend_from_slice(&payload_len.to_be_bytes());
    bytes.extend_from_slice(&HEADER_LEN_FIELD.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());

    let header_crc = crc32(&bytes);
    bytes.extend_from_slice(&header_crc.to_be_bytes());

    bytes.extend_from_slice(&frame.payload);

    let frame_crc = crc32(&bytes);
    bytes.extend_from_slice(&frame_crc.to_be_bytes());

    Ok(bytes)
}

/// Decodes and structurally validates one OTX/1 frame from `bytes`.
///
/// Rejects trailing bytes not accounted for by `payload_len` (`docs/03` §1). Does not perform
/// AEAD authentication; that is a later step for `ENCRYPTED` frames.
///
/// # Errors
///
/// See [`FrameError`] for the distinct rejection categories.
pub fn decode_frame(bytes: &[u8], limits: FrameLimits) -> Result<ParsedFrame, FrameError> {
    let maximum = limits.effective_max();
    if bytes.len() > maximum {
        return Err(FrameError::FrameTooLarge {
            actual: bytes.len(),
            maximum,
        });
    }
    if bytes.len() < FIXED_HEADER_LEN + FRAME_CRC_LEN {
        return Err(FrameError::Truncated);
    }

    let magic = bytes.get(0..4).ok_or(FrameError::Truncated)?;
    if magic != OTX_MAGIC {
        return Err(FrameError::BadMagic);
    }

    let version_major = *bytes.get(4).ok_or(FrameError::Truncated)?;
    let version_minor = *bytes.get(5).ok_or(FrameError::Truncated)?;
    if version_major != PROTOCOL_VERSION_MAJOR {
        return Err(FrameError::UnsupportedVersion {
            major: version_major,
            minor: version_minor,
        });
    }

    let frame_type = FrameType::try_from(*bytes.get(6).ok_or(FrameError::Truncated)?)?;
    let flags = FrameFlags(*bytes.get(7).ok_or(FrameError::Truncated)?);

    let session_id: [u8; 16] = bytes
        .get(8..24)
        .ok_or(FrameError::Truncated)?
        .try_into()
        .map_err(|_| FrameError::Truncated)?;
    let stream_id = read_u32(bytes, 24)?;
    let sequence = read_u32(bytes, 28)?;
    let ack_sequence = read_u32(bytes, 32)?;
    let payload_len = read_u16(bytes, 36)?;
    let header_len = read_u16(bytes, 38)?;
    if header_len != HEADER_LEN_FIELD {
        return Err(FrameError::BadHeaderLen { actual: header_len });
    }
    let reserved = read_u32(bytes, 40)?;
    if reserved != 0 {
        return Err(FrameError::ReservedNonzero);
    }

    let declared_header_crc = read_u32(bytes, 44)?;
    let header_bytes = bytes.get(0..44).ok_or(FrameError::Truncated)?;
    if crc32(header_bytes) != declared_header_crc {
        return Err(FrameError::HeaderCrcMismatch);
    }

    let payload_len_usize = usize::from(payload_len);
    let expected_total = FIXED_HEADER_LEN + payload_len_usize + FRAME_CRC_LEN;
    if bytes.len() < expected_total {
        return Err(FrameError::Truncated);
    }
    if bytes.len() > expected_total {
        return Err(FrameError::TrailingBytes {
            extra: bytes.len() - expected_total,
        });
    }

    let body_and_payload = bytes
        .get(..expected_total - FRAME_CRC_LEN)
        .ok_or(FrameError::Truncated)?;
    let declared_frame_crc = read_u32(bytes, expected_total - FRAME_CRC_LEN)?;
    if crc32(body_and_payload) != declared_frame_crc {
        return Err(FrameError::FrameCrcMismatch);
    }

    let payload = bytes
        .get(FIXED_HEADER_LEN..FIXED_HEADER_LEN + payload_len_usize)
        .ok_or(FrameError::Truncated)?
        .to_vec();

    Ok(ParsedFrame {
        header: FrameHeader {
            version_major,
            version_minor,
            frame_type,
            flags,
            session_id: SessionId(session_id),
            stream_id,
            sequence: FrameSequence(sequence),
            ack_sequence: FrameSequence(ack_sequence),
            payload_len,
        },
        payload,
        integrity: IntegrityStatus::CrcValid,
    })
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, FrameError> {
    let array: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or(FrameError::Truncated)?
        .try_into()
        .map_err(|_| FrameError::Truncated)?;
    Ok(u32::from_be_bytes(array))
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, FrameError> {
    let array: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or(FrameError::Truncated)?
        .try_into()
        .map_err(|_| FrameError::Truncated)?;
    Ok(u16::from_be_bytes(array))
}

/// Encodes and decodes OTX/1 frames (`docs/15_API_CONTRACTS.md` §3).
pub trait FrameCodec: Send + Sync {
    /// See [`encode_frame`].
    ///
    /// # Errors
    /// See [`encode_frame`].
    fn encode(&self, frame: &OutboundFrame, limits: FrameLimits) -> Result<Vec<u8>, FrameError>;

    /// See [`decode_frame`].
    ///
    /// # Errors
    /// See [`decode_frame`].
    fn decode(&self, bytes: &[u8], limits: FrameLimits) -> Result<ParsedFrame, FrameError>;
}

/// The stock OTX/1 frame codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Otx1FrameCodec;

impl FrameCodec for Otx1FrameCodec {
    fn encode(&self, frame: &OutboundFrame, limits: FrameLimits) -> Result<Vec<u8>, FrameError> {
        encode_frame(frame, limits)
    }

    fn decode(&self, bytes: &[u8], limits: FrameLimits) -> Result<ParsedFrame, FrameError> {
        decode_frame(bytes, limits)
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on an unexpected index/result is the correct test-failure behavior"
)]
mod tests {
    use super::{FrameError, FrameFlags, FrameLimits, OutboundFrame, decode_frame, encode_frame};
    use crate::{FrameSequence, FrameType, SessionId};

    fn sample_frame() -> OutboundFrame {
        OutboundFrame {
            frame_type: FrameType::Keepalive,
            flags: FrameFlags(0).with(FrameFlags::ENCRYPTED),
            session_id: SessionId([7u8; 16]),
            stream_id: 0,
            sequence: FrameSequence(42),
            ack_sequence: FrameSequence(41),
            payload: vec![0xAA; 20],
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let frame = sample_frame();
        let bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        assert_eq!(bytes.len(), 48 + frame.payload.len() + 4);

        let parsed = decode_frame(&bytes, FrameLimits::hard_cap()).expect("decode succeeds");
        assert_eq!(parsed.header.frame_type, frame.frame_type);
        assert_eq!(parsed.header.flags, frame.flags);
        assert_eq!(parsed.header.session_id, frame.session_id);
        assert_eq!(parsed.header.stream_id, frame.stream_id);
        assert_eq!(parsed.header.sequence, frame.sequence);
        assert_eq!(parsed.header.ack_sequence, frame.ack_sequence);
        assert_eq!(parsed.payload, frame.payload);
    }

    #[test]
    fn header_fields_are_big_endian() {
        let mut frame = sample_frame();
        frame.stream_id = 0x0102_0304;
        frame.sequence = FrameSequence(0x0506_0708);
        let bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        assert_eq!(&bytes[24..28], &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(&bytes[28..32], &[0x05, 0x06, 0x07, 0x08]);
    }

    #[test]
    fn rejects_truncated_frame() {
        let result = decode_frame(&[0u8; 10], FrameLimits::hard_cap());
        assert_eq!(result, Err(FrameError::Truncated));
    }

    #[test]
    fn rejects_bad_magic() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes[0] ^= 0xFF;
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::BadMagic)
        );
    }

    #[test]
    fn rejects_unsupported_version() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes[4] = 2;
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::UnsupportedVersion { major: 2, minor: 0 })
        );
    }

    #[test]
    fn rejects_invalid_frame_type() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes[6] = 0x99;
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::InvalidFrameType(0x99))
        );
    }

    #[test]
    fn rejects_bad_header_len() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes[38..40].copy_from_slice(&49u16.to_be_bytes());
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::BadHeaderLen { actual: 49 })
        );
    }

    #[test]
    fn rejects_nonzero_reserved_bytes() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes[40] = 1;
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::ReservedNonzero)
        );
    }

    #[test]
    fn rejects_header_crc_mismatch() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes[44] ^= 0xFF;
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::HeaderCrcMismatch)
        );
    }

    #[test]
    fn rejects_frame_crc_mismatch() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::FrameCrcMismatch)
        );
    }

    #[test]
    fn rejects_trailing_bytes() {
        let frame = sample_frame();
        let mut bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        bytes.push(0);
        assert_eq!(
            decode_frame(&bytes, FrameLimits::hard_cap()),
            Err(FrameError::TrailingBytes { extra: 1 })
        );
    }

    #[test]
    fn rejects_oversized_encode() {
        let mut frame = sample_frame();
        frame.payload = vec![0u8; 10_000];
        let limits = FrameLimits {
            max_frame_bytes: 512,
        };
        let result = encode_frame(&frame, limits);
        assert!(matches!(result, Err(FrameError::FrameTooLarge { .. })));
    }

    #[test]
    fn rejects_oversized_decode() {
        let frame = sample_frame();
        let bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        let limits = FrameLimits {
            max_frame_bytes: bytes.len() - 1,
        };
        let result = decode_frame(&bytes, limits);
        assert!(matches!(result, Err(FrameError::FrameTooLarge { .. })));
    }

    #[test]
    fn hard_cap_bounds_a_limit_larger_than_the_implementation_maximum() {
        let limits = FrameLimits {
            max_frame_bytes: usize::MAX,
        };
        assert_eq!(limits.effective_max(), crate::HARD_MAX_FRAME_BYTES);
    }

    #[test]
    fn zero_length_payload_round_trips() {
        let mut frame = sample_frame();
        frame.payload = Vec::new();
        let bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("encode succeeds");
        assert_eq!(bytes.len(), 48 + 4);
        let parsed = decode_frame(&bytes, FrameLimits::hard_cap()).expect("decode succeeds");
        assert!(parsed.payload.is_empty());
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on an unexpected result is the correct test-failure behavior"
)]
mod proptests {
    use proptest::prelude::*;

    use super::{FrameFlags, FrameLimits, OutboundFrame, decode_frame, encode_frame};
    use crate::{FrameSequence, FrameType, SessionId};

    fn any_frame_type() -> impl Strategy<Value = FrameType> {
        prop_oneof![
            Just(FrameType::Hello),
            Just(FrameType::HelloAck),
            Just(FrameType::KeyConfirm),
            Just(FrameType::Calibrate),
            Just(FrameType::Keepalive),
            Just(FrameType::CapsUpdate),
            Just(FrameType::BatchOffer),
            Just(FrameType::BatchAccept),
            Just(FrameType::Manifest),
            Just(FrameType::Data),
            Just(FrameType::Repair),
            Just(FrameType::Ack),
            Just(FrameType::Flow),
            Just(FrameType::Fin),
            Just(FrameType::FinAck),
            Just(FrameType::Cancel),
            Just(FrameType::Error),
            Just(FrameType::ResumeOffer),
            Just(FrameType::ResumeAccept),
        ]
    }

    proptest! {
        #[test]
        fn parse_of_serialize_is_identity(
            frame_type in any_frame_type(),
            flags in any::<u8>(),
            session_id in prop::array::uniform16(any::<u8>()),
            stream_id in any::<u32>(),
            sequence in any::<u32>(),
            ack_sequence in any::<u32>(),
            payload in prop::collection::vec(any::<u8>(), 0..600),
        ) {
            let frame = OutboundFrame {
                frame_type,
                flags: FrameFlags(flags & 0x7F),
                session_id: SessionId(session_id),
                stream_id,
                sequence: FrameSequence(sequence),
                ack_sequence: FrameSequence(ack_sequence),
                payload,
            };
            let bytes = encode_frame(&frame, FrameLimits::hard_cap()).expect("valid frame encodes");
            prop_assert_eq!(bytes.len(), 48 + frame.payload.len() + 4);

            let parsed = decode_frame(&bytes, FrameLimits::hard_cap()).expect("valid frame decodes");
            prop_assert_eq!(parsed.header.frame_type, frame.frame_type);
            prop_assert_eq!(parsed.header.flags.0, frame.flags.0);
            prop_assert_eq!(parsed.header.session_id.0, frame.session_id.0);
            prop_assert_eq!(parsed.header.stream_id, frame.stream_id);
            prop_assert_eq!(parsed.header.sequence.0, frame.sequence.0);
            prop_assert_eq!(parsed.header.ack_sequence.0, frame.ack_sequence.0);
            prop_assert_eq!(parsed.payload, frame.payload);
        }
    }

    proptest! {
        // A stand-in for the cargo-fuzz/libFuzzer harness described in `docs/09_TEST_STRATEGY.md`
        // §5 (`fuzz_frame_parser`, "no panic... under at least 10 million fuzz-generated cases");
        // this sandbox has neither a nightly toolchain nor `cargo-fuzz` installed, so this runs a
        // much smaller but real, non-coverage-guided random sample instead of literally 10M cases.
        // Coverage-guided fuzzing for the configured CI duration remains a follow-up.
        #![proptest_config(ProptestConfig::with_cases(50_000))]

        /// The parser must never panic on arbitrary bytes, regardless of content.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let _ = decode_frame(&bytes, FrameLimits::hard_cap());
        }
    }
}
