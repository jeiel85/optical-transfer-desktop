#![forbid(unsafe_code)]

//! OTX session actor: state machine, role election, and link lifecycle
//! (`docs/02_SYSTEM_ARCHITECTURE.md` §2.3, `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §1, §6-7).
//!
//! This crate implements `docs/08_IMPLEMENTATION_GOALS.md` Goal 3's scope: role election,
//! provisional session identity, the control link (ACK/KEEPALIVE/FLOW payloads live in
//! `otx-protocol`), replay window, sequence allocation, a priority scheduler, RTT tracking, and
//! an adaptive profile/FPS controller. [`Session`]'s own state machine still uses
//! [`Session::confirm_established`] as a placeholder transition, per Goal 3's scoping ("derive
//! session ID without crypto traffic keys yet or use placeholder transcript object only within
//! this goal") — but [`secure_handshake`] now wires Goal 4's real `otx-crypto` (X25519, HKDF,
//! SAS, AEAD) alongside it: a caller derives [`SecureMaterial`], seals/opens real encrypted
//! `KEY_CONFIRM` frames with it, and only calls `Session`'s placeholder transition once that
//! real verification succeeds.
//!
//! Local verification status: every module here (state machine, role election, session ID
//! derivation, replay window, sequence allocation, priority/DRR scheduling, RTT tracking, the
//! adaptive profile controller, and the [`secure_handshake`] integration with real `otx-crypto`
//! primitives) is exercised by genuine unit tests — including a full simulated two-endpoint
//! handshake that asserts both sides compute the identical SAS and mutually verify encrypted
//! `KEY_CONFIRM` — and passes `cargo test`. Three exit-gate items are not claimed as verified
//! here: an actual one-hour bidirectional PING/ACK endurance run, the pairing/alignment UI
//! screen, and enforcing AEAD sealing/opening for every post-handshake frame type (only
//! `KEY_CONFIRM` is wired so far; `DATA`/`ACK`/`KEEPALIVE` sealing is Goal 5/6's orchestration
//! work once those frames are actually sent). The UI is Goal 8's job; this crate exposes
//! [`SessionSnapshot`] as the stable data contract that layer will consume.

pub mod handshake;
pub mod profile;
pub mod replay;
pub mod rtt;
pub mod scheduler;
pub mod secure_handshake;
pub mod snapshot;

pub use handshake::{HandshakeError, ProvisionalIdentity, Role};
pub use profile::{ProfileController, ProfileControllerConfig, ProfileDecision, QualitySample};
pub use replay::{ReplayError, ReplayWindow, SequenceAllocator, SequenceExhausted};
pub use rtt::RttTracker;
pub use scheduler::{DataScheduler, FrameClass, PriorityScheduler};
pub use secure_handshake::{SecureHandshakeError, SecureMaterial};
pub use snapshot::{RevisionCounter, SessionSnapshot};

use otx_protocol::{HelloPayload, SessionId};

/// High-level session lifecycle (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// No camera stream, no session key.
    Idle,
    /// Camera owned, no HELLO material exposed yet.
    CameraReady,
    /// Ephemeral secret exists; only HELLO may be sent.
    Advertising,
    /// Peer HELLO accepted; session ID (and, from Goal 4, keys) derived.
    Provisional,
    /// No file offer is accepted; waiting on out-of-band SAS confirmation.
    AwaitingUserConfirm,
    /// Local confirmation recorded; waiting for the peer's proof.
    Confirming,
    /// Encrypted control and data allowed.
    Established,
    /// Link quality has fallen below the recovery threshold.
    LinkDegraded,
    /// Keys retained temporarily; no new bulk frames scheduled.
    Suspended,
    /// No new application operations admitted.
    Closing,
    /// Secret material dropped; camera/display restored.
    Closed,
}

/// Events driving [`SessionState`] transitions (`docs/06` §1 mermaid edges).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    /// The local camera stream was opened.
    CameraOpened,
    /// The local HELLO began being displayed.
    HelloDisplayed,
    /// A valid peer HELLO was accepted and role/session identity derived.
    PeerHelloReceived,
    /// The short authentication string is ready for user comparison.
    SasReady,
    /// The local user confirmed the SAS.
    LocalConfirm,
    /// The user rejected the SAS, or confirmation timed out.
    RejectOrTimeout,
    /// The peer's key-confirmation proof validated (a placeholder check before Goal 4's real
    /// encrypted `KEY_CONFIRM`).
    PeerKeyConfirmValid,
    /// Key confirmation failed authentication, or timed out.
    AuthFailureOrTimeout,
    /// Reported link quality fell below the recovery threshold.
    QualityBelowThreshold,
    /// Valid frames resumed, recovering link quality.
    ValidFramesRecovered,
    /// No valid peer frame arrived for five seconds (`docs/03_PROTOCOL_SPECIFICATION.md` §15).
    NoValidFrameFor5s,
    /// The link returned before the retention expiry elapsed.
    LinkReturned,
    /// Retention expired, or the session was cancelled while suspended.
    ExpiryOrCancel,
    /// The session was cancelled, hit a fatal error, or the application is exiting.
    CancelFatalOrExit,
    /// Outbound queues drained and keys were destroyed.
    QueuesDrained,
}

/// `event` is not a valid transition from the session's current state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("event {event:?} is not valid from state {state:?}")]
pub struct InvalidTransition {
    /// The state the session was in.
    pub state: SessionState,
    /// The event that was rejected.
    pub event: SessionEvent,
}

impl SessionState {
    /// Applies `event`, returning the resulting state.
    ///
    /// # Errors
    /// Returns [`InvalidTransition`] if `event` is not valid from `self`.
    pub const fn apply(self, event: SessionEvent) -> Result<Self, InvalidTransition> {
        use SessionEvent as E;
        match (self, event) {
            (Self::Idle, E::CameraOpened) => Ok(Self::CameraReady),
            (Self::CameraReady, E::HelloDisplayed) => Ok(Self::Advertising),
            (Self::Advertising, E::PeerHelloReceived) => Ok(Self::Provisional),
            (Self::Provisional, E::SasReady) => Ok(Self::AwaitingUserConfirm),
            (Self::AwaitingUserConfirm, E::LocalConfirm) => Ok(Self::Confirming),
            (Self::Confirming, E::PeerKeyConfirmValid)
            | (Self::LinkDegraded, E::ValidFramesRecovered)
            | (Self::Suspended, E::LinkReturned) => Ok(Self::Established),
            (Self::Established, E::QualityBelowThreshold) => Ok(Self::LinkDegraded),
            (Self::LinkDegraded, E::NoValidFrameFor5s) => Ok(Self::Suspended),
            (Self::AwaitingUserConfirm, E::RejectOrTimeout)
            | (Self::Confirming, E::AuthFailureOrTimeout)
            | (Self::Suspended, E::ExpiryOrCancel)
            | (Self::Established, E::CancelFatalOrExit) => Ok(Self::Closing),
            (Self::Closing, E::QueuesDrained) => Ok(Self::Closed),
            (state, event) => Err(InvalidTransition { state, event }),
        }
    }
}

/// Errors from [`Session`] operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    /// The requested state transition is not valid from the current state.
    #[error(transparent)]
    InvalidTransition(#[from] InvalidTransition),
    /// A peer HELLO was presented before this endpoint had displayed its own.
    #[error("no local HELLO has been recorded yet")]
    NoLocalHello,
    /// Role election or session ID derivation failed.
    #[error(transparent)]
    Handshake(#[from] HandshakeError),
    /// A frame's header carried a session identifier other than this session's derived ID
    /// (`docs/03_PROTOCOL_SPECIFICATION.md` §17: `ERR_SESSION_MISMATCH`).
    #[error("frame session identifier does not match this session")]
    SessionMismatch,
}

/// The session actor: owns lifecycle state and provisional handshake identity
/// (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §6 `Session` aggregate, scoped to what Goal 3
/// covers).
#[derive(Debug)]
pub struct Session {
    state: SessionState,
    local_hello: Option<HelloPayload>,
    peer_hello: Option<HelloPayload>,
    identity: Option<ProvisionalIdentity>,
    revision: RevisionCounter,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// Creates a new session in [`SessionState::Idle`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: SessionState::Idle,
            local_hello: None,
            peer_hello: None,
            identity: None,
            revision: RevisionCounter::new(),
        }
    }

    /// The current lifecycle state.
    #[must_use]
    pub const fn state(&self) -> SessionState {
        self.state
    }

    /// The derived provisional identity, once role election has completed.
    #[must_use]
    pub const fn identity(&self) -> Option<ProvisionalIdentity> {
        self.identity
    }

    /// Records that the local camera stream was opened (`Idle` → `CameraReady`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Idle`.
    pub fn camera_opened(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::CameraOpened)?;
        Ok(())
    }

    /// Begins displaying `local_hello` (`CameraReady` → `Advertising`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `CameraReady`.
    pub fn begin_advertising(&mut self, local_hello: HelloPayload) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::HelloDisplayed)?;
        self.local_hello = Some(local_hello);
        Ok(())
    }

    /// Accepts a decoded peer HELLO, electing this endpoint's role and deriving the provisional
    /// session identifier (`Advertising` → `Provisional`).
    ///
    /// # Errors
    /// Returns [`SessionError::NoLocalHello`] if [`Self::begin_advertising`] has not run yet,
    /// [`SessionError::Handshake`] on a nonce collision, or
    /// [`SessionError::InvalidTransition`] if not currently `Advertising`.
    pub fn receive_peer_hello(
        &mut self,
        peer_hello: HelloPayload,
    ) -> Result<ProvisionalIdentity, SessionError> {
        let local = self
            .local_hello
            .as_ref()
            .ok_or(SessionError::NoLocalHello)?;
        let identity = handshake::establish_provisional_identity(local, &peer_hello)?;
        self.state = self.state.apply(SessionEvent::PeerHelloReceived)?;
        self.peer_hello = Some(peer_hello);
        self.identity = Some(identity);
        Ok(identity)
    }

    /// Records that the short authentication string is ready for user comparison
    /// (`Provisional` → `AwaitingUserConfirm`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Provisional`.
    pub fn sas_ready(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::SasReady)?;
        Ok(())
    }

    /// Records local user confirmation of the SAS (`AwaitingUserConfirm` → `Confirming`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `AwaitingUserConfirm`.
    pub fn local_confirm(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::LocalConfirm)?;
        Ok(())
    }

    /// Records a user rejection or confirmation timeout (`AwaitingUserConfirm` → `Closing`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `AwaitingUserConfirm`.
    pub fn reject_or_timeout(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::RejectOrTimeout)?;
        Ok(())
    }

    /// Records that the peer's key-confirmation proof validated (`Confirming` → `Established`).
    /// Within Goal 3's scope this stands in for Goal 4's real encrypted `KEY_CONFIRM` check.
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Confirming`.
    pub fn confirm_established(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::PeerKeyConfirmValid)?;
        Ok(())
    }

    /// Records an authentication failure or confirmation timeout (`Confirming` → `Closing`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Confirming`.
    pub fn auth_failure_or_timeout(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::AuthFailureOrTimeout)?;
        Ok(())
    }

    /// Records that reported link quality fell below the recovery threshold
    /// (`Established` → `LinkDegraded`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Established`.
    pub fn quality_below_threshold(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::QualityBelowThreshold)?;
        Ok(())
    }

    /// Records that valid frames resumed, recovering link quality
    /// (`LinkDegraded` → `Established`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `LinkDegraded`.
    pub fn valid_frames_recovered(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::ValidFramesRecovered)?;
        Ok(())
    }

    /// Records that no valid peer frame arrived for five seconds
    /// (`LinkDegraded` → `Suspended`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `LinkDegraded`.
    pub fn no_valid_frame_for_5s(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::NoValidFrameFor5s)?;
        Ok(())
    }

    /// Records that the link returned before retention expiry (`Suspended` → `Established`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Suspended`.
    pub fn link_returned(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::LinkReturned)?;
        Ok(())
    }

    /// Records retention expiry or cancellation while suspended (`Suspended` → `Closing`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Suspended`.
    pub fn expiry_or_cancel(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::ExpiryOrCancel)?;
        Ok(())
    }

    /// Records cancellation, a fatal error, or application exit (`Established` → `Closing`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Established`.
    pub fn cancel_fatal_or_exit(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::CancelFatalOrExit)?;
        Ok(())
    }

    /// Records that outbound queues drained and keys were destroyed (`Closing` → `Closed`).
    ///
    /// # Errors
    /// Returns [`SessionError::InvalidTransition`] if not currently `Closing`.
    pub fn queues_drained(&mut self) -> Result<(), SessionError> {
        self.state = self.state.apply(SessionEvent::QueuesDrained)?;
        Ok(())
    }

    /// Rejects a frame whose header carries a session identifier other than this session's
    /// derived ID (`docs/03_PROTOCOL_SPECIFICATION.md` §17: `ERR_SESSION_MISMATCH`).
    ///
    /// # Errors
    /// Returns [`SessionError::SessionMismatch`] if `frame_session_id` differs from this
    /// session's derived ID, or if no session ID has been derived yet.
    pub fn validate_session_id(&self, frame_session_id: SessionId) -> Result<(), SessionError> {
        match self.identity {
            Some(identity) if identity.session_id == frame_session_id => Ok(()),
            _ => Err(SessionError::SessionMismatch),
        }
    }

    /// Produces an immutable snapshot of current session state with a freshly incremented
    /// revision (`docs/15_API_CONTRACTS.md` §10).
    pub fn snapshot(&mut self) -> SessionSnapshot {
        SessionSnapshot {
            revision: self.revision.next(),
            state: self.state,
            local_role: self.identity.map(|identity| identity.local_role),
            session_id: self.identity.map(|identity| identity.session_id),
            current_profile_tier: 0,
            last_rtt_ms: None,
            success_permille: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use otx_protocol::{HelloPayload, VersionPair};

    use super::{Session, SessionError, SessionEvent, SessionState};

    fn hello_with(
        endpoint_nonce: [u8; 16],
        ephemeral_public_key: [u8; 32],
        instance_nonce: [u8; 16],
    ) -> HelloPayload {
        HelloPayload {
            endpoint_nonce,
            ephemeral_public_key,
            supported_versions: vec![VersionPair { major: 1, minor: 0 }],
            supported_profiles: vec![0x0102],
            supported_compression: vec![0],
            supported_fec: vec![0],
            max_frame_bytes: 512,
            device_label: None,
            instance_nonce,
            feature_flags: 0,
            implementation_version: None,
        }
    }

    #[test]
    fn invalid_transition_is_rejected() {
        assert_eq!(
            SessionState::Idle.apply(SessionEvent::PeerHelloReceived),
            Err(super::InvalidTransition {
                state: SessionState::Idle,
                event: SessionEvent::PeerHelloReceived
            })
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn happy_path_reaches_established() {
        let mut session = Session::new();
        session.camera_opened().expect("Idle -> CameraReady");
        session
            .begin_advertising(hello_with([1u8; 16], [2u8; 32], [3u8; 16]))
            .expect("CameraReady -> Advertising");
        session
            .receive_peer_hello(hello_with([9u8; 16], [8u8; 32], [7u8; 16]))
            .expect("Advertising -> Provisional");
        session
            .sas_ready()
            .expect("Provisional -> AwaitingUserConfirm");
        session
            .local_confirm()
            .expect("AwaitingUserConfirm -> Confirming");
        session
            .confirm_established()
            .expect("Confirming -> Established");
        assert_eq!(session.state(), SessionState::Established);
        assert!(session.identity().is_some());
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn reject_path_from_awaiting_confirm_reaches_closing() {
        let mut session = Session::new();
        session.camera_opened().expect("ok");
        session
            .begin_advertising(hello_with([1u8; 16], [2u8; 32], [3u8; 16]))
            .expect("ok");
        session
            .receive_peer_hello(hello_with([9u8; 16], [8u8; 32], [7u8; 16]))
            .expect("ok");
        session.sas_ready().expect("ok");
        session
            .reject_or_timeout()
            .expect("AwaitingUserConfirm -> Closing");
        assert_eq!(session.state(), SessionState::Closing);
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn link_degraded_recovery_cycle() {
        let mut session = Session::new();
        session.camera_opened().expect("ok");
        session
            .begin_advertising(hello_with([1u8; 16], [2u8; 32], [3u8; 16]))
            .expect("ok");
        session
            .receive_peer_hello(hello_with([9u8; 16], [8u8; 32], [7u8; 16]))
            .expect("ok");
        session.sas_ready().expect("ok");
        session.local_confirm().expect("ok");
        session.confirm_established().expect("ok");

        session
            .quality_below_threshold()
            .expect("Established -> LinkDegraded");
        assert_eq!(session.state(), SessionState::LinkDegraded);
        session
            .valid_frames_recovered()
            .expect("LinkDegraded -> Established");
        assert_eq!(session.state(), SessionState::Established);

        session.quality_below_threshold().expect("ok");
        session
            .no_valid_frame_for_5s()
            .expect("LinkDegraded -> Suspended");
        assert_eq!(session.state(), SessionState::Suspended);
        session.link_returned().expect("Suspended -> Established");
        assert_eq!(session.state(), SessionState::Established);
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn receive_peer_hello_without_local_hello_first_is_rejected() {
        let mut session = Session::new();
        session.camera_opened().expect("ok");
        let result = session.receive_peer_hello(hello_with([9u8; 16], [8u8; 32], [7u8; 16]));
        assert!(
            matches!(result, Err(SessionError::NoLocalHello)),
            "a local HELLO must be recorded via begin_advertising before a peer HELLO can be processed"
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn nonce_collision_is_surfaced_and_does_not_advance_state() {
        let mut session = Session::new();
        session.camera_opened().expect("ok");
        let identical = hello_with([4u8; 16], [5u8; 32], [6u8; 16]);
        session.begin_advertising(identical.clone()).expect("ok");
        let result = session.receive_peer_hello(identical);
        assert!(matches!(result, Err(SessionError::Handshake(_))));
        assert_eq!(
            session.state(),
            SessionState::Advertising,
            "a collision must not advance the state machine"
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn wrong_session_frames_are_rejected() {
        use otx_protocol::SessionId;

        let mut session = Session::new();
        session.camera_opened().expect("ok");
        session
            .begin_advertising(hello_with([1u8; 16], [2u8; 32], [3u8; 16]))
            .expect("ok");
        let identity = session
            .receive_peer_hello(hello_with([9u8; 16], [8u8; 32], [7u8; 16]))
            .expect("ok");

        assert_eq!(session.validate_session_id(identity.session_id), Ok(()));
        assert_eq!(
            session.validate_session_id(SessionId([0xFFu8; 16])),
            Err(SessionError::SessionMismatch)
        );
    }

    #[test]
    fn session_id_validation_before_identity_is_derived_is_a_mismatch() {
        let session = Session::new();
        assert_eq!(
            session.validate_session_id(otx_protocol::SessionId([0u8; 16])),
            Err(SessionError::SessionMismatch)
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn snapshot_revisions_strictly_increase_and_reflect_identity() {
        let mut session = Session::new();
        let first = session.snapshot();
        assert_eq!(first.state, SessionState::Idle);
        assert_eq!(first.local_role, None);

        session.camera_opened().expect("ok");
        session
            .begin_advertising(hello_with([1u8; 16], [2u8; 32], [3u8; 16]))
            .expect("ok");
        session
            .receive_peer_hello(hello_with([9u8; 16], [8u8; 32], [7u8; 16]))
            .expect("ok");

        let second = session.snapshot();
        assert!(second.revision > first.revision);
        assert_eq!(second.state, SessionState::Provisional);
        assert!(second.local_role.is_some());
        assert!(second.session_id.is_some());
    }
}
