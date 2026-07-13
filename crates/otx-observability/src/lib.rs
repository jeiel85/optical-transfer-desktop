#![forbid(unsafe_code)]

//! Structured observability contracts with privacy-safe defaults.

/// Link metrics that are safe to expose to the UI.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinkMetrics {
    pub capture_fps: f32,
    pub decode_fps: f32,
    pub unique_decode_ratio: f32,
    pub queue_depth: u16,
}
