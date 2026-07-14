//! Display/system sleep suppression (`docs/08_IMPLEMENTATION_GOALS.md` Goal 8: "implement
//! display-sleep suppression").
//!
//! [`DisplaySleepGuard`] is an RAII guard: constructing it (via [`DisplaySleepGuard::new`])
//! suppresses display and system sleep; dropping it releases that request again. On Windows this
//! wraps `SetThreadExecutionState` (Win32, `Win32_System_Power`); on every other target this crate
//! currently builds a no-op stand-in with the same API (see [`noop_impl`] below) rather than
//! gating the whole crate to `cfg(windows)`, matching the precedent in
//! `crates/otx-storage/src/journal.rs` (`sync_parent_dir_best_effort`), which gives every target a
//! working implementation of the same signature instead of compiling out the operation entirely.
//! This keeps a hypothetical non-Windows build of the rest of the workspace compiling even though
//! Windows is the only target this project actually builds and ships for today (this sandbox's
//! only installed toolchains, `x86_64-pc-windows-msvc` and `x86_64-pc-windows-gnu`, are both
//! Windows targets, so the non-Windows path below cannot be compiler-checked here).
//!
//! ## Verification scope (read before trusting this module in production)
//!
//! Genuinely verified here: constructing and dropping [`DisplaySleepGuard`] calls the real
//! `SetThreadExecutionState` FFI without erroring, and `Drop` genuinely runs and issues the
//! documented release call (`ES_CONTINUOUS` alone, clearing the flags a prior call set) with
//! exactly the flags construction requested — checked via an injectable backend seam
//! (`with_backend`) so the flag sequence is asserted directly rather than inferred.
//!
//! **Not** verified here, and out of scope for this crate/session: whether a real display
//! genuinely stays on and the system genuinely avoids sleep over an extended, human-monitored
//! observation window. `SetThreadExecutionState` only resets the OS's own idle timers; confirming
//! the real-world effect requires live hardware observation over real elapsed time, which an
//! automated test cannot perform.

#[cfg(windows)]
pub use windows_impl::DisplaySleepGuard;

#[cfg(not(windows))]
pub use noop_impl::DisplaySleepGuard;

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "docs/14 §2.1: the one audited native-code module wrapping Windows SetThreadExecutionState"
)]
mod windows_impl {
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE,
        SetThreadExecutionState,
    };

    use crate::PlatformError;

    /// Flags requested for as long as a [`DisplaySleepGuard`] is alive: keep the display on
    /// (`ES_DISPLAY_REQUIRED`) and the system out of sleep (`ES_SYSTEM_REQUIRED`), with
    /// `ES_CONTINUOUS` so the request stays in effect "until the next call that uses
    /// `ES_CONTINUOUS` and one of the other state flags is cleared" (Win32
    /// `SetThreadExecutionState` docs).
    const ACQUIRE_FLAGS: EXECUTION_STATE =
        EXECUTION_STATE(ES_CONTINUOUS.0 | ES_DISPLAY_REQUIRED.0 | ES_SYSTEM_REQUIRED.0);

    /// Calling again with only `ES_CONTINUOUS` clears whichever flags a previous call set. This is
    /// the documented release idiom: the Win32 reference page's own away-mode example disables a
    /// prior request with exactly `SetThreadExecutionState(ES_CONTINUOUS)`.
    const RELEASE_FLAGS: EXECUTION_STATE = ES_CONTINUOUS;

    /// The narrow, audited unsafe call site. Isolated so [`DisplaySleepGuard`] itself — and every
    /// test below except the one that deliberately exercises the live OS call — never needs
    /// `unsafe`.
    ///
    /// # Safety invariants upheld by this module
    ///
    /// `SetThreadExecutionState` takes no pointers and has no aliasing or lifetime requirements;
    /// its only real contract is the documented flag-combination rule that `ES_USER_PRESENT` must
    /// never be combined with other flags (per Win32 docs, doing so fails the call). Neither
    /// [`ACQUIRE_FLAGS`] nor [`RELEASE_FLAGS`] ever sets `ES_USER_PRESENT`.
    fn call_set_thread_execution_state(flags: EXECUTION_STATE) -> EXECUTION_STATE {
        // SAFETY: see module doc above.
        unsafe { SetThreadExecutionState(flags) }
    }

    /// RAII guard that suppresses display and system sleep for as long as it is held.
    ///
    /// Construction issues [`ACQUIRE_FLAGS`]; [`Drop`] issues [`RELEASE_FLAGS`]. See the
    /// [module documentation][super] for exactly what is and is not verified about this type.
    pub struct DisplaySleepGuard {
        set_state: fn(EXECUTION_STATE) -> EXECUTION_STATE,
    }

    impl DisplaySleepGuard {
        /// Suppresses display and system sleep for as long as the returned guard stays alive.
        ///
        /// # Errors
        ///
        /// Returns [`PlatformError::ExecutionStateRequestFailed`] if `SetThreadExecutionState`
        /// reports failure (a `NULL`/zero return).
        pub fn new() -> Result<Self, PlatformError> {
            Self::with_backend(call_set_thread_execution_state)
        }

        /// Constructs a guard against an injectable backend, so tests can assert the exact flag
        /// sequence a guard's lifecycle issues without repeatedly invoking the live OS API.
        fn with_backend(
            set_state: fn(EXECUTION_STATE) -> EXECUTION_STATE,
        ) -> Result<Self, PlatformError> {
            let previous = set_state(ACQUIRE_FLAGS);
            if previous == EXECUTION_STATE(0) {
                return Err(PlatformError::ExecutionStateRequestFailed);
            }
            Ok(Self { set_state })
        }
    }

    impl Drop for DisplaySleepGuard {
        fn drop(&mut self) {
            // The release call's own success/failure cannot be acted on from `drop`; there is no
            // sensible recovery, and the OS clears the request on process exit regardless.
            let _ = (self.set_state)(RELEASE_FLAGS);
        }
    }

    #[cfg(test)]
    #[allow(
        clippy::indexing_slicing,
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    mod tests {
        use std::cell::RefCell;

        use super::{ACQUIRE_FLAGS, DisplaySleepGuard, RELEASE_FLAGS};
        use windows::Win32::System::Power::EXECUTION_STATE;

        thread_local! {
            static CALLS: RefCell<Vec<EXECUTION_STATE>> = const { RefCell::new(Vec::new()) };
        }

        /// Fake backend: records every requested flag value and always reports success (a
        /// nonzero "previous state"), so tests can assert the exact acquire/release sequence
        /// without touching the live OS API.
        fn fake_set_state(flags: EXECUTION_STATE) -> EXECUTION_STATE {
            CALLS.with(|calls| calls.borrow_mut().push(flags));
            EXECUTION_STATE(1)
        }

        fn always_fails(_flags: EXECUTION_STATE) -> EXECUTION_STATE {
            EXECUTION_STATE(0)
        }

        #[test]
        fn guard_acquires_on_construction_and_releases_on_drop() {
            CALLS.with(|calls| calls.borrow_mut().clear());

            let guard = DisplaySleepGuard::with_backend(fake_set_state)
                .expect("fake backend always reports success");
            CALLS.with(|calls| assert_eq!(*calls.borrow(), vec![ACQUIRE_FLAGS]));

            drop(guard);
            CALLS.with(|calls| {
                assert_eq!(*calls.borrow(), vec![ACQUIRE_FLAGS, RELEASE_FLAGS]);
            });
        }

        #[test]
        fn construction_reports_failure_when_the_os_call_fails() {
            let result = DisplaySleepGuard::with_backend(always_fails);
            assert!(result.is_err());
        }

        #[test]
        fn real_os_call_succeeds_constructing_and_dropping_a_guard() {
            // Exercises the actual unsafe FFI call end-to-end: confirms
            // `SetThreadExecutionState` really reports success on this machine, and that `Drop`
            // really runs (observed indirectly: this does not panic or hang). This does NOT
            // confirm the display/system actually stayed awake; see the module doc's
            // "Verification scope" section.
            let guard = DisplaySleepGuard::new()
                .expect("SetThreadExecutionState should succeed on a live desktop session");
            drop(guard);
        }
    }
}

#[cfg(not(windows))]
mod noop_impl {
    use crate::PlatformError;

    /// Non-Windows stand-in for `DisplaySleepGuard`.
    ///
    /// This crate only implements real sleep suppression on Windows today (the sole target this
    /// project builds and ships for). This stub gives every other target the same public API so a
    /// hypothetical non-Windows build of the rest of the workspace keeps compiling; it suppresses
    /// nothing and construction always succeeds. Not compiler-checked in this sandbox: both
    /// installed toolchains here only target Windows (`x86_64-pc-windows-msvc` and
    /// `x86_64-pc-windows-gnu`).
    #[derive(Debug)]
    pub struct DisplaySleepGuard;

    impl DisplaySleepGuard {
        /// Always succeeds; suppresses nothing on this target. See the module documentation.
        ///
        /// # Errors
        ///
        /// Never returns an error on this target.
        #[allow(
            clippy::unnecessary_wraps,
            reason = "matches the fallible Windows-backed constructor's signature so callers do not need cfg(windows) of their own"
        )]
        pub const fn new() -> Result<Self, PlatformError> {
            Ok(Self)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::DisplaySleepGuard;

        #[test]
        fn construction_and_drop_always_succeed() {
            let guard = DisplaySleepGuard::new();
            assert!(guard.is_ok());
        }
    }
}
