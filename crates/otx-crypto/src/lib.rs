#![forbid(unsafe_code)]

//! Cryptographic boundary: X25519 key agreement, transcript hashing, HKDF key schedule,
//! ChaCha20-Poly1305 sealing/opening, the short authentication string, and `KEY_CONFIRM`
//! plaintext framing (`docs/02_SYSTEM_ARCHITECTURE.md` §2.2, `docs/03_PROTOCOL_SPECIFICATION.md`
//! §7).
//!
//! Only approved `RustCrypto`/`dalek` dependencies are used; no custom cryptographic primitives.
//! This crate accepts serialized header bytes as AEAD associated data and does not understand
//! files, sessions, or roles beyond [`KeyDirection`] (`docs/02` §2.2).
//!
//! Local verification status: every module here (X25519 exchange, transcript hashing, HKDF key
//! schedule, SAS, AEAD seal/open, and `KEY_CONFIRM` framing) is checked byte-for-byte against
//! `test-vectors/handshake-vector-001.json` and `test-vectors/frame-vector-002-key-confirm.json`
//! — vectors generated independently of this Rust code (`test-vectors/README.md`) — plus
//! wrong-key/modified-header/modified-ciphertext/modified-tag/cross-session-replay tests, and
//! passes `cargo test`. Not verified here: running this suite under sanitizers
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 4 exit gate: "security test suite passes under
//! sanitizers where applicable") needs a nightly Rust toolchain, unavailable in this sandbox
//! (the same pre-existing limitation noted for `cargo-fuzz` elsewhere in this project).

pub mod channel;
pub mod dh;
pub mod key_confirm;
pub mod sas;
pub mod schedule;
pub mod transcript;

pub use channel::{ChannelError, build_nonce, open, seal};
pub use dh::{DhError, EphemeralKeyPair};
pub use key_confirm::{KeyConfirmError, KeyConfirmFields};
pub use sas::{compute_sas, format_sas};
pub use schedule::{KeySchedule, KeyScheduleError};
pub use transcript::transcript_hash;

/// Direction used for independent traffic keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDirection {
    /// Key used for traffic from endpoint A to endpoint B.
    AtoB,
    /// Key used for traffic from endpoint B to endpoint A.
    BtoA,
}
