//! End-to-end restart-resume integration test (GOAL 7 exit gate, docs/08 §"Goal 7").
//!
//! Exercises the full loop across `otx-protocol` + `otx-crypto` + `otx-storage` +
//! `otx-session::resume`: an original session checkpoints verified blocks to a journal and
//! stores a sender-side resume capability, the "process" is conceptually killed (no state is
//! reused — a brand-new session pair is established instead of touching the original one), and
//! a fresh SAS-confirmed session performs `RESUME_OFFER`/`RESUME_ACCEPT` reconciliation against
//! the on-disk journal.

use otx_crypto::{derive_resume_capability, generate_ephemeral_keypair, resume_capability_hash};
use otx_protocol::{HelloPayload, ResumeOperation};
use otx_session::resume::{
    decrypt_resume_accept, decrypt_resume_offer, encrypt_resume_accept, encrypt_resume_offer,
};
use otx_session::{Role, SessionManager, SessionState};
use otx_storage::{
    InMemorySecretStore, ResumeSecretStore, TransferJournalV1, build_offer_entry,
    compute_file_fingerprint, read_journal, reconcile_offer_entry, write_journal_atomic,
};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn dummy_hello(endpoint: u8, instance: u8, pub_key: [u8; 32]) -> HelloPayload {
    HelloPayload {
        endpoint_nonce: [endpoint; 16],
        ephemeral_public_key: pub_key,
        supported_versions: vec![(1, 0)],
        supported_codecs: vec![100],
        supported_compressions: vec![0],
        supported_fecs: vec![0],
        max_frame_bytes: 512,
        device_label: None,
        instance_nonce: [instance; 16],
        feature_flags: 0,
    }
}

/// Runs a full, instantaneous handshake to `Established` for a deterministic seed. Each call
/// produces a fresh independent session pair with its own ephemeral keys, session ID, and SAS —
/// exactly the "fresh secure pairing" restart-resume requires (docs/03 §16).
fn establish_session_pair(
    seed: u64,
) -> Result<(SessionManager, SessionManager), Box<dyn std::error::Error>> {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let (sec_a, pub_a) = generate_ephemeral_keypair(&mut rng);
    let (sec_b, pub_b) = generate_ephemeral_keypair(&mut rng);

    let mut mgr_a = SessionManager::new(dummy_hello(1, 10, pub_a.to_bytes()), sec_a);
    let mut mgr_b = SessionManager::new(dummy_hello(2, 20, pub_b.to_bytes()), sec_b);

    let hello_a = mgr_a.make_local_hello_frame();
    let ack_b = mgr_b
        .handle_rx_frame(&hello_a)?
        .ok_or("B did not respond to HELLO")?;
    let hello_b = mgr_b.make_local_hello_frame();
    let ack_a = mgr_a
        .handle_rx_frame(&hello_b)?
        .ok_or("A did not respond to HELLO")?;

    let confirm_a = mgr_a
        .handle_rx_frame(&ack_b)?
        .ok_or("A did not send KEY_CONFIRM")?;
    let confirm_b = mgr_b
        .handle_rx_frame(&ack_a)?
        .ok_or("B did not send KEY_CONFIRM")?;

    mgr_a.handle_rx_frame(&confirm_b)?;
    mgr_b.handle_rx_frame(&confirm_a)?;

    if mgr_a.state != SessionState::Established || mgr_b.state != SessionState::Established {
        return Err("handshake did not reach Established".into());
    }
    Ok((mgr_a, mgr_b))
}

struct ResumeFixture {
    work_dir: std::path::PathBuf,
    source_path: std::path::PathBuf,
    partial_path: std::path::PathBuf,
    journal_dir: std::path::PathBuf,
    manifest_hash: [u8; 32],
    stream_uuid: [u8; 16],
}

impl Drop for ResumeFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work_dir);
    }
}

/// Sets up a source file, a "verified so far" partial file, and a checkpointed journal that
/// records the first `verified_len` bytes as confirmed against a capability derived from
/// `orig_resume_binding_key`. Returns the fixture and the `SecretRef` string the sender would
/// hold in its `ResumeSecretStore`.
fn build_checkpointed_fixture(
    label: &str,
    orig_resume_binding_key: &[u8; 32],
    verified_len: usize,
    sender_store: &InMemorySecretStore,
) -> Result<(ResumeFixture, String), Box<dyn std::error::Error>> {
    let work_dir =
        std::env::temp_dir().join(format!("otx_resume_e2e_{label}_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&work_dir)?;

    let full_data = vec![0x5A_u8; 8192];
    let source_path = work_dir.join("source.bin");
    std::fs::write(&source_path, &full_data)?;

    let partial_path = work_dir.join("partial.bin");
    std::fs::write(&partial_path, &full_data[..verified_len])?;

    let manifest_hash = [0x77_u8; 32];
    let stream_uuid = [0x22_u8; 16];

    let capability =
        derive_resume_capability(orig_resume_binding_key, &stream_uuid, &manifest_hash);
    let secret_ref = sender_store.put(&capability)?;

    let source_fp = compute_file_fingerprint(&source_path)?;
    let partial_fp = compute_file_fingerprint(&partial_path)?;

    let journal = TransferJournalV1 {
        journal_id: uuid::Uuid::new_v4(),
        created_at_unix_ms: 1_700_000_000_000,
        updated_at_unix_ms: 1_700_000_100_000,
        manifest_hash,
        source_fingerprint: source_fp,
        partial_fingerprint: partial_fp,
        verified_blocks: vec![0, 1, 2, 3],
        verified_transformed_bytes: u64::try_from(verified_len)?,
        resume_capability_hash: resume_capability_hash(&capability),
        resume_secret_ref: Some(secret_ref.0.clone()),
    };

    let journal_dir = work_dir.join("journal");
    write_journal_atomic(&journal_dir, &journal)?;

    Ok((
        ResumeFixture {
            work_dir,
            source_path,
            partial_path,
            journal_dir,
            manifest_hash,
            stream_uuid,
        },
        secret_ref.0,
    ))
}

/// Runs the fresh-session `RESUME_OFFER` → `RESUME_ACCEPT` exchange and returns the receiver's
/// decision as observed by the sender (proving both sides agree).
fn run_resume_handshake(
    fixture: &ResumeFixture,
    sender_store: &InMemorySecretStore,
    secret_ref: &str,
    fresh_a: &SessionManager,
    fresh_b: &SessionManager,
) -> Result<otx_protocol::ResumeDecision, Box<dyn std::error::Error>> {
    let derived_a = fresh_a
        .derived_keys
        .as_ref()
        .ok_or("A has no derived keys")?;
    let derived_b = fresh_b
        .derived_keys
        .as_ref()
        .ok_or("B has no derived keys")?;
    let session_id = fresh_a.session_id.ok_or("A has no session id")?;

    // --- Sender (A) side: reload capability, build offer from current on-disk source state ---
    let capability = sender_store.get(&otx_storage::SecretRef(secret_ref.to_string()))?;
    let journal_for_offer = read_journal(&fixture.journal_dir)?;
    let current_source_fp = compute_file_fingerprint(&fixture.source_path)?;
    let entry = build_offer_entry(
        &journal_for_offer,
        fixture.stream_uuid,
        &capability,
        &current_source_fp,
        ResumeOperation::ContinueSend,
    );
    let offer_payload = otx_protocol::ResumeOfferPayload {
        resume_epoch: 1,
        entries: vec![entry],
        sender_flags: 0,
    };
    let offer_frame = encrypt_resume_offer(derived_a, Role::A, session_id, 2, &offer_payload)?;

    // --- Receiver (B) side: open, reconcile against local journal + fresh partial fingerprint ---
    let opened_offer = decrypt_resume_offer(&offer_frame, derived_b, Role::B)?;
    let received_entry = opened_offer.entries.first().ok_or("offer had no entries")?;
    let journal_for_reconcile = read_journal(&fixture.journal_dir)?;
    let presented_capability =
        otx_crypto::ResumeCapability::from_bytes(received_entry.resume_capability);
    let current_partial_fp = compute_file_fingerprint(&fixture.partial_path)?;
    let decision = reconcile_offer_entry(
        &journal_for_reconcile,
        received_entry,
        &presented_capability,
        &current_partial_fp,
    );

    let accept_payload = otx_protocol::ResumeAcceptPayload {
        resume_epoch: 1,
        decisions: vec![decision],
        receiver_flags: 0,
    };
    let accept_frame = encrypt_resume_accept(derived_b, Role::B, session_id, 2, &accept_payload)?;

    // --- Sender (A) side: observe the receiver's decision ---
    let opened_accept = decrypt_resume_accept(&accept_frame, derived_a, Role::A)?;
    let observed_decision = opened_accept
        .decisions
        .into_iter()
        .next()
        .ok_or("accept had no decisions")?;
    Ok(observed_decision)
}

#[test]
fn test_kill_restart_repair_resume_accepts_matching_state() -> TestResult {
    // 1. Original session: derive the sender's resume_binding_key.
    let (orig_a, orig_b) = establish_session_pair(1)?;
    let orig_resume_binding_key = orig_a
        .derived_keys
        .as_ref()
        .ok_or("no derived keys")?
        .resume_binding_key;

    // 2. Checkpoint several verified blocks to the journal, as if the receiver had just
    //    committed them before an interruption ("kill receiver after multiple verified blocks").
    let sender_store = InMemorySecretStore::default();
    let (fixture, secret_ref) =
        build_checkpointed_fixture("accept", &orig_resume_binding_key, 4096, &sender_store)?;

    // 3. "Kill": the original session objects are never touched again. Establishing a
    //    completely independent fresh pair proves no traffic-key reuse across restart.
    drop(orig_a);
    drop(orig_b);
    let (fresh_a, fresh_b) = establish_session_pair(2)?;
    assert_ne!(
        fresh_a
            .derived_keys
            .as_ref()
            .ok_or("no derived keys")?
            .key_a_to_b,
        orig_resume_binding_key,
        "fresh session must not reuse prior key material"
    );

    // 4. Fresh RESUME_OFFER/RESUME_ACCEPT exchange, reconciled against the on-disk journal.
    let decision = run_resume_handshake(&fixture, &sender_store, &secret_ref, &fresh_a, &fresh_b)?;

    assert_eq!(decision.decision, otx_protocol::ResumeDecisionKind::Accept);
    assert_eq!(decision.verified_transformed_bytes, 4096);
    assert_eq!(
        decision.reconciled_completed_ranges,
        vec![otx_protocol::BlockRange { start: 0, count: 4 }]
    );
    assert_eq!(decision.error_code, None);
    Ok(())
}

#[test]
fn test_resume_refuses_when_source_file_modified_since_journal() -> TestResult {
    let (orig_a, orig_b) = establish_session_pair(11)?;
    let orig_resume_binding_key = orig_a
        .derived_keys
        .as_ref()
        .ok_or("no derived keys")?
        .resume_binding_key;
    drop(orig_a);
    drop(orig_b);

    let sender_store = InMemorySecretStore::default();
    let (fixture, secret_ref) =
        build_checkpointed_fixture("source-mod", &orig_resume_binding_key, 4096, &sender_store)?;

    // Source file changes after the journal was created (e.g. user edited it).
    std::fs::write(&fixture.source_path, vec![0x11_u8; 8192])?;

    let (fresh_a, fresh_b) = establish_session_pair(12)?;
    let decision = run_resume_handshake(&fixture, &sender_store, &secret_ref, &fresh_a, &fresh_b)?;

    assert_eq!(
        decision.decision,
        otx_protocol::ResumeDecisionKind::RestartZero
    );
    assert!(decision.reconciled_completed_ranges.is_empty());
    Ok(())
}

#[test]
fn test_resume_refuses_when_partial_file_modified_since_checkpoint() -> TestResult {
    let (orig_a, orig_b) = establish_session_pair(21)?;
    let orig_resume_binding_key = orig_a
        .derived_keys
        .as_ref()
        .ok_or("no derived keys")?
        .resume_binding_key;
    drop(orig_a);
    drop(orig_b);

    let sender_store = InMemorySecretStore::default();
    let (fixture, secret_ref) =
        build_checkpointed_fixture("partial-mod", &orig_resume_binding_key, 4096, &sender_store)?;

    // Partial file is corrupted/tampered after the last checkpoint.
    std::fs::write(&fixture.partial_path, vec![0xEE_u8; 4096])?;

    let (fresh_a, fresh_b) = establish_session_pair(22)?;
    let decision = run_resume_handshake(&fixture, &sender_store, &secret_ref, &fresh_a, &fresh_b)?;

    assert_eq!(
        decision.decision,
        otx_protocol::ResumeDecisionKind::RestartZero
    );
    Ok(())
}

#[test]
fn test_resume_rejects_wrong_capability_without_state_confusion() -> TestResult {
    let (orig_a, orig_b) = establish_session_pair(31)?;
    let orig_resume_binding_key = orig_a
        .derived_keys
        .as_ref()
        .ok_or("no derived keys")?
        .resume_binding_key;
    drop(orig_a);
    drop(orig_b);

    let sender_store = InMemorySecretStore::default();
    let (fixture, _secret_ref) =
        build_checkpointed_fixture("wrong-cap", &orig_resume_binding_key, 4096, &sender_store)?;

    // A different journal_binding_key produces a capability that will not match the stored hash.
    let wrong_capability =
        derive_resume_capability(&[0x99_u8; 32], &fixture.stream_uuid, &fixture.manifest_hash);
    let wrong_ref = sender_store.put(&wrong_capability)?;

    let (fresh_a, fresh_b) = establish_session_pair(32)?;
    let decision = run_resume_handshake(&fixture, &sender_store, &wrong_ref.0, &fresh_a, &fresh_b)?;

    assert_eq!(decision.decision, otx_protocol::ResumeDecisionKind::Reject);
    assert_eq!(decision.error_code, Some(0x0017));
    assert!(decision.reconciled_completed_ranges.is_empty());
    Ok(())
}

#[test]
fn test_journal_crash_during_replacement_survives_restart_and_resume() -> TestResult {
    let (orig_a, orig_b) = establish_session_pair(41)?;
    let orig_resume_binding_key = orig_a
        .derived_keys
        .as_ref()
        .ok_or("no derived keys")?
        .resume_binding_key;
    drop(orig_a);
    drop(orig_b);

    let sender_store = InMemorySecretStore::default();
    let (fixture, secret_ref) = build_checkpointed_fixture(
        "crash-replace",
        &orig_resume_binding_key,
        4096,
        &sender_store,
    )?;

    // Simulate a crash mid-checkpoint: a newer journal's bytes reach a temp file but the
    // rename that would replace journal.cbor never happens.
    let stale_update = TransferJournalV1 {
        verified_blocks: vec![0, 1, 2, 3, 4, 5, 6, 7],
        updated_at_unix_ms: 1_700_000_200_000,
        ..read_journal(&fixture.journal_dir)?
    };
    let tmp_path = fixture
        .journal_dir
        .join(format!("journal.cbor.tmp-{}", uuid::Uuid::new_v4()));
    std::fs::write(&tmp_path, stale_update.to_cbor()?)?;

    // Restart and resume must observe the last fully-committed (old) journal, not the
    // half-written one, and must still complete successfully.
    let (fresh_a, fresh_b) = establish_session_pair(42)?;
    let decision = run_resume_handshake(&fixture, &sender_store, &secret_ref, &fresh_a, &fresh_b)?;

    assert_eq!(decision.decision, otx_protocol::ResumeDecisionKind::Accept);
    assert_eq!(decision.verified_transformed_bytes, 4096);
    Ok(())
}
