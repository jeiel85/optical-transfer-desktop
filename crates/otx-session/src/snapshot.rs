//! Immutable session snapshots exposed to the application/UI layer
//! (`docs/15_API_CONTRACTS.md` §10: "Revisions strictly increase within a process... Snapshots
//! are immutable values").

use otx_protocol::SessionId;

use crate::SessionState;
use crate::handshake::Role;

/// An immutable point-in-time view of session state, safe to hand to a UI layer.
///
/// Contains no secret material (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §6: `SessionCrypto`
/// is excluded from anything `Clone`/`Debug`-able that could leak toward a snapshot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSnapshot {
    /// Strictly increases within a process; the UI applies only snapshots with a greater
    /// revision than the last one it applied.
    pub revision: u64,
    /// Current session lifecycle state.
    pub state: SessionState,
    /// This endpoint's elected role, once role election has completed.
    pub local_role: Option<Role>,
    /// The derived provisional session identifier, once established.
    pub session_id: Option<SessionId>,
    /// The current adaptive optical profile tier (`docs/12_PERFORMANCE_TUNING.md`-style; `0` is
    /// least dense).
    pub current_profile_tier: u8,
    /// Most recent round-trip time estimate, in milliseconds.
    pub last_rtt_ms: Option<u16>,
    /// Most recent reported decode success rate, in permille (0-1000).
    pub success_permille: Option<u16>,
}

/// Issues strictly increasing revision numbers for [`SessionSnapshot`] (`docs/15` §10).
#[derive(Debug, Clone, Copy, Default)]
pub struct RevisionCounter(u64);

impl RevisionCounter {
    /// Creates a counter starting before revision one.
    #[must_use]
    pub const fn new() -> Self {
        Self(0)
    }

    /// Returns the next revision number, incrementing internal state.
    pub const fn next(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::RevisionCounter;

    #[test]
    fn revisions_strictly_increase() {
        let mut counter = RevisionCounter::new();
        let first = counter.next();
        let second = counter.next();
        let third = counter.next();
        assert!(first < second);
        assert!(second < third);
    }
}
