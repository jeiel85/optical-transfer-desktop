#![forbid(unsafe_code)]

//! OTX/1 binary protocol types.

/// Protocol magic bytes.
pub const OTX_MAGIC: [u8; 4] = *b"OTX1";
/// OTX/1 fixed header length in bytes.
pub const FIXED_HEADER_LEN: usize = 48;
/// Maximum implementation hard cap before codec-specific negotiation.
pub const HARD_MAX_FRAME_BYTES: usize = 4096;

/// A frame sequence number. Sequence zero is reserved for pre-key HELLO traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FrameSequence(pub u32);

/// Strong session identifier type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub [u8; 16]);

/// Identifies one file stream within a batch, stable across a restart-resume.
///
/// Used to name a receiver's partial file and journal (`docs/05_SECURITY_THREAT_MODEL.md` §8.2)
/// and to bind a resume capability to the stream it was derived for (`docs/03` §16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct StreamUuid(pub uuid::Uuid);

impl StreamUuid {
    /// Generates a new random stream identifier.
    #[must_use]
    pub fn new_random() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl core::fmt::Display for StreamUuid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

/// Direction of a logical transfer relative to the local endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TransferDirection {
    Sending,
    Receiving,
}

/// Zero-based index of a fixed-size block within a transformed stream (`docs/06` §5, §9).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BlockIndex(pub u32);

/// OTX/1 frame type values.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    Hello = 0x01,
    HelloAck = 0x02,
    KeyConfirm = 0x03,
    Calibrate = 0x04,
    Keepalive = 0x05,
    CapsUpdate = 0x06,
    BatchOffer = 0x10,
    BatchAccept = 0x11,
    Manifest = 0x12,
    Data = 0x20,
    Repair = 0x21,
    Ack = 0x22,
    Flow = 0x23,
    Fin = 0x30,
    FinAck = 0x31,
    Cancel = 0x32,
    Error = 0x33,
    ResumeOffer = 0x34,
    ResumeAccept = 0x35,
}
