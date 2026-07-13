#![forbid(unsafe_code)]

//! Forward-error-correction adapter boundary.

/// Negotiated FEC identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FecScheme {
    /// No forward error correction is applied.
    None,
    /// `RaptorQ` fountain-code forward error correction.
    RaptorQ,
}
