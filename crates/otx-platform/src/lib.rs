// `docs/14_CODING_STANDARDS.md` §2.1 forbids `unsafe` by default but allows one audited native
// module for a crate that must wrap native code (here: Windows `SetThreadExecutionState` in
// `display_sleep`). `deny` (rather than `forbid`) is required so that module's local
// `#[allow(unsafe_code)]` can compile.
#![deny(unsafe_code)]

//! OS-level hardware-hardening primitives that don't fit any existing crate's domain
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 8: "Product UI and hardware hardening").
//!
//! The first primitive is [`DisplaySleepGuard`], an RAII guard that suppresses display and system
//! sleep for as long as it is held (Goal 8: "implement display-sleep suppression"). Other Goal-8
//! platform primitives that don't fit any existing crate's domain may join this crate later.
//!
//! See [`display_sleep`] for the implementation, its Windows/non-Windows platform-gating
//! rationale, and — importantly — an explicit accounting of what is and is not verified about it:
//! this crate's tests confirm the underlying OS call succeeds and that the guard's `Drop` logic
//! genuinely issues the correct release flags, but they cannot confirm that a real display and
//! system genuinely stay awake over an extended, human-monitored observation window. That
//! real-world behavioral check is out of scope for this crate/session.

pub mod display_sleep;
pub mod error;

pub use display_sleep::DisplaySleepGuard;
pub use error::PlatformError;
