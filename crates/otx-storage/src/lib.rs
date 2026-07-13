#![forbid(unsafe_code)]

//! Receive storage and crash-recovery boundary.

/// Collision policy selected before receive starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    Rename,
    Reject,
    ReplaceAfterConfirmation,
}
