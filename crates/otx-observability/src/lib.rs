#![forbid(unsafe_code)]

//! Structured observability contracts with privacy-safe defaults.

pub mod error;

pub use error::{ErrorCode, PublicError, Recoverability, SuggestedAction};

/// Link metrics that are safe to expose to the UI.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinkMetrics {
    /// Camera capture rate in frames per second.
    pub capture_fps: f32,
    /// Successful decode rate in frames per second.
    pub decode_fps: f32,
    /// Ratio of unique frames decoded to total frames decoded.
    pub unique_decode_ratio: f32,
    /// Number of frames currently buffered in the decode queue.
    pub queue_depth: u16,
}
