//! Simultaneous HELLO role election and provisional session identity
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §7.2-7.3).
//!
//! `docs/08_IMPLEMENTATION_GOALS.md` Goal 3 scopes this to session ID derivation "without crypto
//! traffic keys yet"; the transcript hash, X25519 shared secret, and HKDF key schedule
//! (`docs/03` §7.4 onward) are Goal 4's job.

use otx_protocol::{HelloError, HelloPayload, SessionId};
use sha2::{Digest, Sha256};

/// Domain separation prefix for session ID derivation (`docs/03` §7.3).
const SESSION_ID_DOMAIN: &[u8] = b"OTX/1 session";

/// Role assigned during simultaneous handshake role election (`docs/19_PAYLOAD_SCHEMAS.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The lexicographically smaller `(endpoint_nonce, ephemeral_public_key, instance_nonce)`
    /// identity tuple.
    RoleA,
    /// The lexicographically larger identity tuple.
    RoleB,
}

impl Role {
    /// The wire value for this role (`docs/19` §2.1).
    #[must_use]
    pub const fn wire_value(self) -> u8 {
        match self {
            Self::RoleA => 0,
            Self::RoleB => 1,
        }
    }

    /// The other role.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::RoleA => Self::RoleB,
            Self::RoleB => Self::RoleA,
        }
    }
}

/// Errors from role election or session ID derivation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HandshakeError {
    /// Both endpoints generated an identical HELLO identity tuple
    /// (`docs/03` §7.2: `ERR_NONCE_COLLISION`). Both sides must regenerate HELLO material.
    #[error("both endpoints generated identical HELLO identity tuples; regenerate and retry")]
    NonceCollision,
    /// A HELLO payload failed to encode deterministically.
    #[error(transparent)]
    Hello(#[from] HelloError),
}

const fn identity_tuple(hello: &HelloPayload) -> ([u8; 16], [u8; 32], [u8; 16]) {
    (
        hello.endpoint_nonce,
        hello.ephemeral_public_key,
        hello.instance_nonce,
    )
}

/// Compares `local` and `peer` HELLO identity tuples and elects the local endpoint's role
/// (`docs/03` §7.2).
///
/// # Errors
/// Returns [`HandshakeError::NonceCollision`] if the tuples are identical.
pub fn elect_local_role(local: &HelloPayload, peer: &HelloPayload) -> Result<Role, HandshakeError> {
    let local_tuple = identity_tuple(local);
    let peer_tuple = identity_tuple(peer);
    match local_tuple.cmp(&peer_tuple) {
        core::cmp::Ordering::Less => Ok(Role::RoleA),
        core::cmp::Ordering::Greater => Ok(Role::RoleB),
        core::cmp::Ordering::Equal => Err(HandshakeError::NonceCollision),
    }
}

/// Derives the provisional session identifier from both endpoints' deterministic HELLO bytes,
/// ordered by role (`docs/03` §7.3): `SHA-256("OTX/1 session" || H_A || H_B)[0..16]`.
///
/// `local_role` must be the value [`elect_local_role`] returned for this `(local, peer)` pair.
///
/// # Errors
/// Returns [`HandshakeError::Hello`] if either payload fails to encode deterministically.
pub fn derive_session_id(
    local: &HelloPayload,
    peer: &HelloPayload,
    local_role: Role,
) -> Result<SessionId, HandshakeError> {
    let local_bytes = local.encode()?;
    let peer_bytes = peer.encode()?;
    let (h_a, h_b) = match local_role {
        Role::RoleA => (local_bytes, peer_bytes),
        Role::RoleB => (peer_bytes, local_bytes),
    };

    let mut hasher = Sha256::new();
    hasher.update(SESSION_ID_DOMAIN);
    hasher.update(&h_a);
    hasher.update(&h_b);
    let digest = hasher.finalize();

    let mut id = [0u8; 16];
    for (dst, src) in id.iter_mut().zip(digest.iter()) {
        *dst = *src;
    }
    Ok(SessionId(id))
}

/// The outcome of successfully processing a peer HELLO: elected role and derived session ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProvisionalIdentity {
    /// This endpoint's elected role.
    pub local_role: Role,
    /// The derived provisional session identifier.
    pub session_id: SessionId,
}

/// Elects the local role and derives the session ID in one step
/// (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §1: `Advertising --> Provisional`).
///
/// # Errors
/// Returns [`HandshakeError`] on a nonce collision or HELLO encoding failure.
pub fn establish_provisional_identity(
    local: &HelloPayload,
    peer: &HelloPayload,
) -> Result<ProvisionalIdentity, HandshakeError> {
    let local_role = elect_local_role(local, peer)?;
    let session_id = derive_session_id(local, peer, local_role)?;
    Ok(ProvisionalIdentity {
        local_role,
        session_id,
    })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use otx_protocol::{HelloPayload, VersionPair};

    use super::{
        HandshakeError, Role, derive_session_id, elect_local_role, establish_provisional_identity,
    };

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
    fn smaller_tuple_becomes_role_a() {
        let smaller = hello_with([0u8; 16], [0u8; 32], [0u8; 16]);
        let larger = hello_with([1u8; 16], [0u8; 32], [0u8; 16]);
        assert_eq!(elect_local_role(&smaller, &larger), Ok(Role::RoleA));
        assert_eq!(elect_local_role(&larger, &smaller), Ok(Role::RoleB));
    }

    #[test]
    fn identical_tuples_are_a_collision() {
        let hello = hello_with([5u8; 16], [6u8; 32], [7u8; 16]);
        let same = hello_with([5u8; 16], [6u8; 32], [7u8; 16]);
        assert_eq!(
            elect_local_role(&hello, &same),
            Err(HandshakeError::NonceCollision)
        );
    }

    #[test]
    fn both_endpoints_derive_the_same_session_id() {
        let alice = hello_with([1u8; 16], [10u8; 32], [20u8; 16]);
        let bob = hello_with([2u8; 16], [11u8; 32], [21u8; 16]);

        let alice_identity = establish_provisional_identity(&alice, &bob).expect("no collision");
        let bob_identity = establish_provisional_identity(&bob, &alice).expect("no collision");

        assert_eq!(alice_identity.local_role, Role::RoleA);
        assert_eq!(bob_identity.local_role, Role::RoleB);
        assert_eq!(alice_identity.session_id, bob_identity.session_id);
    }

    #[test]
    fn session_id_is_stable_for_the_same_inputs() {
        let alice = hello_with([1u8; 16], [10u8; 32], [20u8; 16]);
        let bob = hello_with([2u8; 16], [11u8; 32], [21u8; 16]);
        let first = derive_session_id(&alice, &bob, Role::RoleA).expect("encodes");
        let second = derive_session_id(&alice, &bob, Role::RoleA).expect("encodes");
        assert_eq!(first, second);
    }

    #[test]
    fn different_role_ordering_changes_the_session_id() {
        // Swapping which HELLO is treated as H_A vs H_B must change the derived ID, since the
        // hash input byte order differs.
        let alice = hello_with([1u8; 16], [10u8; 32], [20u8; 16]);
        let bob = hello_with([2u8; 16], [11u8; 32], [21u8; 16]);
        let as_a = derive_session_id(&alice, &bob, Role::RoleA).expect("encodes");
        let as_b = derive_session_id(&alice, &bob, Role::RoleB).expect("encodes");
        assert_ne!(as_a, as_b);
    }
}
