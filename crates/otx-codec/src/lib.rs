#![forbid(unsafe_code)]

//! Codec-independent optical symbol contracts.

/// Identifier for a negotiated optical codec.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CodecId(pub String);

/// Initial profile metadata. Goal 2 adds rendering and decoding traits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodecProfile {
    pub profile_id: u16,
    pub max_frame_bytes: u16,
    pub quiet_zone_modules: u8,
    pub minimum_hold_ms: u16,
    pub maximum_target_fps: u16,
}
