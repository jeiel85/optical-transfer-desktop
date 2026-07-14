//! Wires `otx-crypto`'s real X25519/HKDF/SAS/AEAD primitives into the Goal 3 handshake.
//!
//! Replaces `Session::confirm_established`'s placeholder with genuine transcript-bound key
//! agreement and encrypted `KEY_CONFIRM` (`docs/08_IMPLEMENTATION_GOALS.md` Goal 4).
//!
//! Deliberately kept separate from [`crate::Session`]'s state machine (unchanged from Goal 3):
//! a caller derives [`SecureMaterial`] once role election completes, uses it to seal/open
//! `KEY_CONFIRM`, and only then calls `Session`'s existing `sas_ready`/`local_confirm`/
//! `confirm_established`/`auth_failure_or_timeout` transitions based on the outcome.

use otx_crypto::{
    ChannelError, DhError, EphemeralKeyPair, KeyConfirmError, KeyConfirmFields, KeyDirection,
    KeySchedule, KeyScheduleError, compute_sas,
};
use otx_protocol::{HelloError, HelloPayload};

use crate::handshake::Role;

/// Errors deriving or using [`SecureMaterial`].
#[derive(Debug, thiserror::Error)]
pub enum SecureHandshakeError {
    /// A HELLO payload failed to encode deterministically.
    #[error(transparent)]
    Hello(#[from] HelloError),
    /// X25519 key agreement failed.
    #[error(transparent)]
    Dh(#[from] DhError),
    /// HKDF key schedule derivation failed.
    #[error(transparent)]
    KeySchedule(#[from] KeyScheduleError),
    /// `KEY_CONFIRM` plaintext encoding/decoding failed.
    #[error(transparent)]
    KeyConfirm(#[from] KeyConfirmError),
    /// AEAD sealing or opening failed.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// The peer's `KEY_CONFIRM` authenticated correctly but its contents did not match this
    /// session (`docs/03_PROTOCOL_SPECIFICATION.md` §7.6): a transcript-hash, SAS, or role
    /// mismatch. Authenticated-but-wrong content like this must be treated the same as an
    /// authentication failure by the caller.
    #[error("peer KEY_CONFIRM content did not match this session's transcript, SAS, or role")]
    ContentMismatch,
}

/// Transcript-bound key material for one handshake, derived once both HELLOs and the peer's
/// ephemeral public key are known (`docs/03` §7.4-7.5).
pub struct SecureMaterial {
    transcript_hash: [u8; 32],
    key_schedule: KeySchedule,
    sas: u32,
}

impl SecureMaterial {
    /// Derives transcript hash, HKDF key schedule, and SAS from both HELLOs (deterministic CBOR
    /// bytes), the negotiated-capabilities transcript bytes (`docs/19_PAYLOAD_SCHEMAS.md` §4.1),
    /// this endpoint's ephemeral key pair, and the peer's ephemeral public key.
    ///
    /// # Errors
    /// See [`SecureHandshakeError`].
    pub fn derive(
        local_role: Role,
        local_ephemeral: &EphemeralKeyPair,
        peer_ephemeral_public: [u8; 32],
        local_hello: &HelloPayload,
        peer_hello: &HelloPayload,
        negotiated_capabilities: &[u8],
    ) -> Result<Self, SecureHandshakeError> {
        let local_bytes = local_hello.encode()?;
        let peer_bytes = peer_hello.encode()?;
        let (hello_a, hello_b) = match local_role {
            Role::RoleA => (local_bytes, peer_bytes),
            Role::RoleB => (peer_bytes, local_bytes),
        };

        let transcript_hash =
            otx_crypto::transcript_hash(&hello_a, &hello_b, negotiated_capabilities);
        let shared_secret = local_ephemeral.diffie_hellman(peer_ephemeral_public)?;
        let key_schedule = KeySchedule::derive(&shared_secret, &transcript_hash)?;
        let sas = compute_sas(key_schedule.confirm_key(), &transcript_hash);

        Ok(Self {
            transcript_hash,
            key_schedule,
            sas,
        })
    }

    /// The handshake transcript hash.
    #[must_use]
    pub const fn transcript_hash(&self) -> [u8; 32] {
        self.transcript_hash
    }

    /// The six-digit short authentication string integer, below 1,000,000 (`docs/03` §7.5). Use
    /// [`otx_crypto::format_sas`] to render it for display.
    #[must_use]
    pub const fn sas(&self) -> u32 {
        self.sas
    }

    /// Seals an arbitrary payload under this endpoint's outbound direction key.
    ///
    /// `docs/03` §3: "`KEY_CONFIRM` and all subsequent frames MUST be encrypted" — this is the
    /// general-purpose counterpart to [`seal_key_confirm`], for every frame type that follows
    /// `KEY_CONFIRM` once a session is established (batch/manifest/data/fin, and so on).
    ///
    /// # Errors
    /// See [`SecureHandshakeError::Channel`].
    pub fn seal(
        &self,
        local_role: Role,
        sequence: u32,
        header_aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, SecureHandshakeError> {
        let key = self
            .key_schedule
            .traffic_key(outbound_direction(local_role));
        let nonce_prefix = self
            .key_schedule
            .nonce_prefix(outbound_direction(local_role));
        Ok(otx_crypto::seal(
            key,
            nonce_prefix,
            sequence,
            header_aad,
            plaintext,
        )?)
    }

    /// Opens an arbitrary payload sealed under the peer's outbound (this endpoint's inbound)
    /// direction key. The general-purpose counterpart to [`open_peer_key_confirm`]; see
    /// [`Self::seal`].
    ///
    /// # Errors
    /// See [`SecureHandshakeError::Channel`].
    pub fn open(
        &self,
        local_role: Role,
        sequence: u32,
        header_aad: &[u8],
        ciphertext_and_tag: &[u8],
    ) -> Result<Vec<u8>, SecureHandshakeError> {
        let key = self.key_schedule.traffic_key(inbound_direction(local_role));
        let nonce_prefix = self
            .key_schedule
            .nonce_prefix(inbound_direction(local_role));
        Ok(otx_crypto::open(
            key,
            nonce_prefix,
            sequence,
            header_aad,
            ciphertext_and_tag,
        )?)
    }
}

const fn outbound_direction(local_role: Role) -> KeyDirection {
    match local_role {
        Role::RoleA => KeyDirection::AtoB,
        Role::RoleB => KeyDirection::BtoA,
    }
}

const fn inbound_direction(local_role: Role) -> KeyDirection {
    match local_role {
        Role::RoleA => KeyDirection::BtoA,
        Role::RoleB => KeyDirection::AtoB,
    }
}

/// Builds this endpoint's encrypted `KEY_CONFIRM` plaintext-then-ciphertext.
///
/// `docs/03` §7.6: seals `{transcript_hash, local_role, sas, policy_flags}` under this
/// endpoint's outbound direction key. The caller wraps the result in an
/// [`otx_protocol::OutboundFrame`] with the `ENCRYPTED` flag set, `frame_type:
/// FrameType::KeyConfirm`, and `sequence`.
///
/// # Errors
/// See [`SecureHandshakeError`].
pub fn seal_key_confirm(
    material: &SecureMaterial,
    local_role: Role,
    sequence: u32,
    header_aad: &[u8],
    policy_flags: u32,
) -> Result<Vec<u8>, SecureHandshakeError> {
    let fields = KeyConfirmFields {
        transcript_hash: material.transcript_hash,
        sender_role: local_role.wire_value(),
        confirmed_sas: material.sas,
        local_policy_flags: policy_flags,
    };
    let plaintext = fields.encode()?;
    let key = material
        .key_schedule
        .traffic_key(outbound_direction(local_role));
    let nonce_prefix = material
        .key_schedule
        .nonce_prefix(outbound_direction(local_role));
    Ok(otx_crypto::seal(
        key,
        nonce_prefix,
        sequence,
        header_aad,
        &plaintext,
    )?)
}

/// Opens and validates the peer's encrypted `KEY_CONFIRM`.
///
/// `docs/03` §7.6: authenticates under this endpoint's inbound direction key, then checks the
/// decoded transcript hash, SAS, and sender role all match this session.
///
/// # Errors
/// Returns [`SecureHandshakeError::Channel`] if AEAD authentication fails, or
/// [`SecureHandshakeError::ContentMismatch`] if authenticated content does not match this
/// session (a peer role equal to `local_role`, a different transcript hash, or a different SAS).
pub fn open_peer_key_confirm(
    material: &SecureMaterial,
    local_role: Role,
    sequence: u32,
    header_aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Result<KeyConfirmFields, SecureHandshakeError> {
    let key = material
        .key_schedule
        .traffic_key(inbound_direction(local_role));
    let nonce_prefix = material
        .key_schedule
        .nonce_prefix(inbound_direction(local_role));
    let plaintext = otx_crypto::open(key, nonce_prefix, sequence, header_aad, ciphertext_and_tag)?;
    let fields = KeyConfirmFields::decode(&plaintext)?;

    let peer_role_wire = local_role.opposite().wire_value();
    if fields.sender_role != peer_role_wire
        || fields.transcript_hash != material.transcript_hash
        || fields.confirmed_sas != material.sas
    {
        return Err(SecureHandshakeError::ContentMismatch);
    }
    Ok(fields)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use otx_protocol::{HelloPayload, VersionPair};

    use super::{SecureHandshakeError, SecureMaterial, open_peer_key_confirm, seal_key_confirm};
    use crate::handshake::{Role, establish_provisional_identity};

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

    const NEGOTIATED_CAPABILITIES: &[u8] = b"stand-in deterministic negotiated-capabilities bytes";

    /// Simulates both sides of a full Goal 3 + Goal 4 handshake: role election, provisional
    /// identity, secure material derivation, and a mutual encrypted `KEY_CONFIRM` exchange —
    /// exactly the exit-gate claim "both laptops show the same six-digit code for every
    /// successful pairing."
    #[test]
    fn both_endpoints_agree_on_sas_and_mutually_verify_key_confirm() {
        let alice_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([11u8; 32]);
        let bob_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([22u8; 32]);

        let alice_hello = hello_with([1u8; 16], alice_ephemeral.public_bytes(), [3u8; 16]);
        let bob_hello = hello_with([9u8; 16], bob_ephemeral.public_bytes(), [7u8; 16]);

        let alice_identity =
            establish_provisional_identity(&alice_hello, &bob_hello).expect("no collision");
        let bob_identity =
            establish_provisional_identity(&bob_hello, &alice_hello).expect("no collision");
        assert_eq!(alice_identity.local_role, Role::RoleA);
        assert_eq!(bob_identity.local_role, Role::RoleB);

        let alice_material = SecureMaterial::derive(
            alice_identity.local_role,
            &alice_ephemeral,
            bob_ephemeral.public_bytes(),
            &alice_hello,
            &bob_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");
        let bob_material = SecureMaterial::derive(
            bob_identity.local_role,
            &bob_ephemeral,
            alice_ephemeral.public_bytes(),
            &bob_hello,
            &alice_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");

        assert_eq!(
            alice_material.transcript_hash(),
            bob_material.transcript_hash()
        );
        assert_eq!(
            alice_material.sas(),
            bob_material.sas(),
            "both endpoints must display the same six-digit code"
        );

        let header_aad = b"stand-in 48-byte OTX/1 header bytes, only length matters not here....";

        let alice_confirm =
            seal_key_confirm(&alice_material, Role::RoleA, 1, header_aad, 0).expect("seals");
        let opened_by_bob =
            open_peer_key_confirm(&bob_material, Role::RoleB, 1, header_aad, &alice_confirm)
                .expect("bob verifies alice's KEY_CONFIRM");
        assert_eq!(opened_by_bob.sender_role, Role::RoleA.wire_value());

        let bob_confirm =
            seal_key_confirm(&bob_material, Role::RoleB, 1, header_aad, 0).expect("seals");
        let opened_by_alice =
            open_peer_key_confirm(&alice_material, Role::RoleA, 1, header_aad, &bob_confirm)
                .expect("alice verifies bob's KEY_CONFIRM");
        assert_eq!(opened_by_alice.sender_role, Role::RoleB.wire_value());
    }

    #[test]
    fn tampered_key_confirm_ciphertext_is_rejected() {
        let alice_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([11u8; 32]);
        let bob_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([22u8; 32]);
        let alice_hello = hello_with([1u8; 16], alice_ephemeral.public_bytes(), [3u8; 16]);
        let bob_hello = hello_with([9u8; 16], bob_ephemeral.public_bytes(), [7u8; 16]);

        let alice_material = SecureMaterial::derive(
            Role::RoleA,
            &alice_ephemeral,
            bob_ephemeral.public_bytes(),
            &alice_hello,
            &bob_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");
        let bob_material = SecureMaterial::derive(
            Role::RoleB,
            &bob_ephemeral,
            alice_ephemeral.public_bytes(),
            &bob_hello,
            &alice_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");

        let header_aad = b"stand-in header bytes...............................";
        let mut alice_confirm =
            seal_key_confirm(&alice_material, Role::RoleA, 1, header_aad, 0).expect("seals");
        alice_confirm[0] ^= 0x01;

        let result =
            open_peer_key_confirm(&bob_material, Role::RoleB, 1, header_aad, &alice_confirm);
        assert!(matches!(result, Err(SecureHandshakeError::Channel(_))));
    }

    #[test]
    fn key_confirm_from_a_different_session_does_not_verify() {
        let alice_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([11u8; 32]);
        let bob_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([22u8; 32]);
        let mallory_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([33u8; 32]);

        let alice_hello = hello_with([1u8; 16], alice_ephemeral.public_bytes(), [3u8; 16]);
        let bob_hello = hello_with([9u8; 16], bob_ephemeral.public_bytes(), [7u8; 16]);
        let mallory_hello = hello_with([50u8; 16], mallory_ephemeral.public_bytes(), [60u8; 16]);

        let alice_material = SecureMaterial::derive(
            Role::RoleA,
            &alice_ephemeral,
            bob_ephemeral.public_bytes(),
            &alice_hello,
            &bob_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");
        // Bob's material derived against a fresh session with Mallory instead of Alice.
        let bob_vs_mallory_material = SecureMaterial::derive(
            Role::RoleB,
            &bob_ephemeral,
            mallory_ephemeral.public_bytes(),
            &bob_hello,
            &mallory_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");

        let header_aad = b"stand-in header bytes...............................";
        let alice_confirm =
            seal_key_confirm(&alice_material, Role::RoleA, 1, header_aad, 0).expect("seals");

        let result = open_peer_key_confirm(
            &bob_vs_mallory_material,
            Role::RoleB,
            1,
            header_aad,
            &alice_confirm,
        );
        assert!(
            matches!(result, Err(SecureHandshakeError::Channel(_))),
            "a recorded KEY_CONFIRM must not verify against a fresh session's differently-derived keys"
        );
    }

    #[test]
    fn general_seal_and_open_round_trip_an_arbitrary_payload() {
        let alice_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([11u8; 32]);
        let bob_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([22u8; 32]);
        let alice_hello = hello_with([1u8; 16], alice_ephemeral.public_bytes(), [3u8; 16]);
        let bob_hello = hello_with([9u8; 16], bob_ephemeral.public_bytes(), [7u8; 16]);

        let alice_material = SecureMaterial::derive(
            Role::RoleA,
            &alice_ephemeral,
            bob_ephemeral.public_bytes(),
            &alice_hello,
            &bob_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");
        let bob_material = SecureMaterial::derive(
            Role::RoleB,
            &bob_ephemeral,
            alice_ephemeral.public_bytes(),
            &bob_hello,
            &alice_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");

        let header_aad = b"stand-in header bytes...............................";
        let plaintext = b"a BATCH_OFFER or MANIFEST or DATA frame's plaintext";

        let sealed = alice_material
            .seal(Role::RoleA, 5, header_aad, plaintext)
            .expect("seals");
        let opened = bob_material
            .open(Role::RoleB, 5, header_aad, &sealed)
            .expect("bob decrypts alice's frame with alice's outbound = bob's inbound key");
        assert_eq!(opened, plaintext);
    }

    #[test]
    fn general_open_rejects_tampered_ciphertext() {
        let alice_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([11u8; 32]);
        let bob_ephemeral = otx_crypto::EphemeralKeyPair::from_private_bytes([22u8; 32]);
        let alice_hello = hello_with([1u8; 16], alice_ephemeral.public_bytes(), [3u8; 16]);
        let bob_hello = hello_with([9u8; 16], bob_ephemeral.public_bytes(), [7u8; 16]);

        let alice_material = SecureMaterial::derive(
            Role::RoleA,
            &alice_ephemeral,
            bob_ephemeral.public_bytes(),
            &alice_hello,
            &bob_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");
        let bob_material = SecureMaterial::derive(
            Role::RoleB,
            &bob_ephemeral,
            alice_ephemeral.public_bytes(),
            &bob_hello,
            &alice_hello,
            NEGOTIATED_CAPABILITIES,
        )
        .expect("derives");

        let header_aad = b"stand-in header bytes...............................";
        let mut sealed = alice_material
            .seal(Role::RoleA, 5, header_aad, b"original plaintext")
            .expect("seals");
        sealed[0] ^= 0x01;

        let result = bob_material.open(Role::RoleB, 5, header_aad, &sealed);
        assert!(matches!(result, Err(SecureHandshakeError::Channel(_))));
    }
}
