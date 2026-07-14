//! Typed platform-primitive errors (`docs/14_CODING_STANDARDS.md` §2.3).

/// Errors raised by OS-level hardware-hardening primitives in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlatformError {
    /// The OS reported failure requesting display/system sleep suppression.
    ///
    /// On Windows this corresponds to `SetThreadExecutionState` returning `NULL` (zero): per the
    /// Win32 contract, "If the function fails, the return value is NULL."
    #[error("the OS reported failure requesting display/system sleep suppression")]
    ExecutionStateRequestFailed,
}
