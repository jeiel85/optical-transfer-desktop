#![forbid(unsafe_code)]

//! Camera abstraction boundary.

/// Stable application-level camera identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraId(pub String);

/// Requested capture format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraFormat {
    pub width: u32,
    pub height: u32,
    pub frames_per_second: u16,
}
