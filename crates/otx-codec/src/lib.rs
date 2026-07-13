#![forbid(unsafe_code)]

//! Codec-independent optical symbol contracts.

/// Identifier for a negotiated optical codec.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CodecId(pub String);

/// Initial profile metadata. Goal 2 adds rendering and decoding traits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodecProfile {
    /// Numeric identifier negotiated between endpoints for this profile.
    pub profile_id: u16,
    /// Maximum payload size in bytes for a single frame under this profile.
    pub max_frame_bytes: u16,
    /// Width of the quiet zone border, in codec modules.
    pub quiet_zone_modules: u8,
    /// Minimum time a frame must be held on screen, in milliseconds.
    pub minimum_hold_ms: u16,
    /// Maximum target frames-per-second for this profile.
    pub maximum_target_fps: u16,
}
