// `docs/14_CODING_STANDARDS.md` §2.1 forbids `unsafe` by default but allows one audited native
// module for a crate that must wrap native code (here: Windows DPAPI in `secret_store`). `deny`
// (rather than `forbid`) is required so that module's local `#[allow(unsafe_code)]` can compile.
#![deny(unsafe_code)]

//! Receive storage and crash-recovery boundary.

pub mod error;
pub mod fingerprint;
pub mod journal;
pub mod receive;
pub mod resume;
pub mod secret_store;

pub use error::StorageError;
pub use fingerprint::FileFingerprint;
pub use journal::{JOURNAL_FORMAT_VERSION, TransferJournalV1, read_journal, write_journal_atomic};
pub use receive::{
    AbortPolicy, AcceptedFile, CommittedFile, FilesystemReceiveStorage, PartialFile,
    ReceiveStorage, ResumeJournal, VerifiedFile, journal_path_for, partial_path_for, sha256_file,
    validate_leaf_filename,
};
pub use resume::{
    OfferEntry, PresentedResumeClaim, ReconcileDecision, StaleTransfer, build_offer_entry,
    discover_stale_transfers, reconcile_offer_entry,
};
pub use secret_store::{ResumeCapability, ResumeSecretStore, SecretRef, derive_resume_capability};

/// Collision policy selected before receive starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    /// Save the incoming file under a disambiguated name.
    Rename,
    /// Refuse the incoming file and leave the existing one untouched.
    Reject,
    /// Replace the existing file only after explicit user confirmation.
    ReplaceAfterConfirmation,
}
