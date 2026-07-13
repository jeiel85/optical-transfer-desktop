#![forbid(unsafe_code)]

//! OTX session state ownership.

/// High-level session lifecycle. Detailed transition guards belong in Goal 3 and Goal 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Discovering,
    AwaitingVerification,
    Established,
    Suspended,
    Closing,
    Closed,
    Failed,
}
