#![forbid(unsafe_code)]

//! Camera abstraction boundary.

/// Stable application-level camera identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraId(pub String);

/// Requested capture format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraFormat {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Requested capture rate in frames per second.
    pub frames_per_second: u16,
}
