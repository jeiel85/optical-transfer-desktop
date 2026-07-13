#![forbid(unsafe_code)]

//! Receive storage and crash-recovery boundary.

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
