#![forbid(unsafe_code)]

//! OTX/1 binary protocol types.

pub mod ack;
pub mod batch_accept;
pub mod batch_offer;
pub mod calibrate;
pub mod caps_update;
pub mod cbor;
pub mod data_symbol;
pub mod fin;
pub mod fin_ack;
pub mod flow;
pub mod frame;
pub mod hello;
pub mod hello_ack;
pub mod keepalive;
pub mod manifest;

pub use ack::{AckError, AckPayload, ActiveBlockReport, LinkReport, StreamReport};
pub use batch_accept::{
    BatchAcceptError, BatchAcceptPayload, CollisionPolicy, FileDecision, OfferDecision,
};
pub use batch_offer::{BatchOfferError, BatchOfferPayload, FileSummary};
pub use calibrate::{CalibrateError, CalibratePayload, CalibrationPhase};
pub use caps_update::{CapsUpdateError, CapsUpdatePayload, CapsUpdateReason, CapsUpdateResponse};
pub use data_symbol::{DataSymbolError, DataSymbolPayload, FEC_SCHEME_NONE, FEC_SCHEME_RAPTORQ};
pub use fin::{FinError, FinPayload};
pub use fin_ack::{CompletionStatus, FinAckError, FinAckPayload};
pub use flow::{FlowError, FlowOperation, FlowPayload};
pub use frame::{
    FrameCodec, FrameError, FrameFlags, FrameHeader, FrameLimits, IntegrityStatus, Otx1FrameCodec,
    OutboundFrame, ParsedFrame, decode_frame, encode_frame,
};
pub use hello::{HelloError, HelloPayload, VersionPair};
pub use hello_ack::{HelloAckError, HelloAckPayload};
pub use keepalive::{KeepAliveError, KeepAlivePayload};
pub use manifest::{CompressionSpec, FecSpec, ManifestError, ManifestPayload};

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
    /// The local endpoint is sending the transfer.
    Sending,
    /// The local endpoint is receiving the transfer.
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
    /// Initial key-exchange offer.
    Hello = 0x01,
    /// Response to `Hello`.
    HelloAck = 0x02,
    /// Confirms derived key material.
    KeyConfirm = 0x03,
    /// Negotiates optical calibration parameters.
    Calibrate = 0x04,
    /// Keeps an idle session alive.
    Keepalive = 0x05,
    /// Announces updated endpoint capabilities.
    CapsUpdate = 0x06,
    /// Offers a batch of files for transfer.
    BatchOffer = 0x10,
    /// Accepts a previously offered batch.
    BatchAccept = 0x11,
    /// Describes the manifest of a batch.
    Manifest = 0x12,
    /// Carries a data payload chunk.
    Data = 0x20,
    /// Carries forward-error-correction repair data.
    Repair = 0x21,
    /// Acknowledges received data.
    Ack = 0x22,
    /// Carries flow-control data.
    Flow = 0x23,
    /// Signals normal completion of a transfer.
    Fin = 0x30,
    /// Acknowledges a `Fin`.
    FinAck = 0x31,
    /// Cancels an in-progress transfer.
    Cancel = 0x32,
    /// Carries an error report.
    Error = 0x33,
    /// Offers to resume an interrupted transfer.
    ResumeOffer = 0x34,
    /// Accepts a resume offer.
    ResumeAccept = 0x35,
}
