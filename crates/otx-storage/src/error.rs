//! Typed storage errors (`docs/14_CODING_STANDARDS.md` §2.3, `docs/15_API_CONTRACTS.md` §14).

use std::path::PathBuf;

use otx_protocol::BlockIndex;

/// Errors raised by journal, partial-file, and resume-secret operations.
///
/// Variants distinguish failure categories so callers (and the `STORAGE` error family in
/// `docs/15` §14) can react without parsing message strings.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// An I/O operation failed; the operation name and path are retained for diagnostics.
    #[error("I/O error during {operation} on {path:?}: {source}")]
    Io {
        /// Short description of the operation that failed, e.g. `"create partial file"`.
        operation: &'static str,
        /// Path the operation was acting on.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// A caller-supplied file name is not a safe single-component leaf name.
    #[error("unsafe file name rejected: {reason}")]
    UnsafeName {
        /// Why the name was rejected.
        reason: &'static str,
    },

    /// The journal file is shorter than the fixed header.
    #[error("journal is truncated")]
    JournalTruncated,

    /// The journal file does not start with the expected magic bytes.
    #[error("journal has an invalid magic value")]
    JournalBadMagic,

    /// The journal body failed its outer integrity checksum (`docs/06` §10).
    #[error("journal integrity checksum mismatch")]
    JournalChecksumMismatch,

    /// The journal declares a `format_version` this build does not support.
    #[error("unsupported journal format version {found}, expected {expected}")]
    JournalUnsupportedVersion {
        /// The version read from the journal.
        found: u16,
        /// The version this build writes and requires.
        expected: u16,
    },

    /// The CBOR body could not be decoded into a `TransferJournalV1`.
    #[error("journal CBOR decode failed: {0}")]
    JournalDecode(String),

    /// A journal value violates a structural invariant (bounds, ordering, uniqueness).
    #[error("journal failed an invariant check: {reason}")]
    JournalInvalid {
        /// Which invariant was violated.
        reason: &'static str,
    },

    /// A block index referenced by a caller exceeds the manifest's `block_count`.
    #[error("block index {index:?} out of bounds for block_count {block_count}")]
    BlockOutOfBounds {
        /// The out-of-bounds index.
        index: BlockIndex,
        /// The manifest's declared block count.
        block_count: u32,
    },

    /// The destination volume does not have enough free space for the declared transfer.
    #[error("destination has insufficient free space")]
    InsufficientSpace,

    /// The final digest computed at commit time did not match the manifest.
    #[error("digest mismatch during commit")]
    DigestMismatch,

    /// The final destination name could not be resolved under the selected `CollisionPolicy`.
    #[error("destination collision could not be resolved: {reason}")]
    DestinationCollision {
        /// Why the collision could not be resolved.
        reason: &'static str,
    },

    /// A `ResumeSecretStore` adapter failed; the message is redacted of secret material.
    #[error("resume secret store operation failed: {0}")]
    SecretStore(String),

    /// A resume secret reference did not resolve to a stored capability.
    #[error("resume secret not found")]
    SecretNotFound,
}
