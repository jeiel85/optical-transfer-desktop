#![forbid(unsafe_code)]

//! OTX session state ownership.

/// High-level session lifecycle. Detailed transition guards belong in Goal 3 and Goal 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// No session activity has started.
    Idle,
    /// Searching for a peer to pair with.
    Discovering,
    /// Waiting for out-of-band SAS verification.
    AwaitingVerification,
    /// Session keys are confirmed and traffic may flow.
    Established,
    /// Session is paused but may resume.
    Suspended,
    /// Session is shutting down gracefully.
    Closing,
    /// Session has fully closed.
    Closed,
    /// Session ended due to an unrecoverable error.
    Failed,
}
