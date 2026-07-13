#![forbid(unsafe_code)]

//! Forward-error-correction adapter boundary.

/// Negotiated FEC identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FecScheme {
    None,
    RaptorQ,
}
