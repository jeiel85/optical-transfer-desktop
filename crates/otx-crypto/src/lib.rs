#![forbid(unsafe_code)]

//! Cryptographic boundary.
//!
//! Goal 4 adds approved `RustCrypto` dependencies and deterministic vectors. Do not add custom
//! cryptographic primitives here.

/// Direction used for independent traffic keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDirection {
    AtoB,
    BtoA,
}
