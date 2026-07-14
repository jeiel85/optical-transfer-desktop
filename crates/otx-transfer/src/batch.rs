//! Multi-file batch coordination.
//!
//! Turns a list of local files into a `BATCH_OFFER`, applies the peer's `BATCH_ACCEPT` decisions,
//! and tracks each accepted stream's lifecycle so an external scheduler can drive one
//! [`crate::FileSender`] per stream (`docs/08_IMPLEMENTATION_GOALS.md` Goal 6,
//! `docs/19_PAYLOAD_SCHEMAS.md` §9-10).
//!
//! Mirrors how [`crate::FileSender`]/[`crate::FileReceiver`] are externally driven schedulers
//! (`docs/02_SYSTEM_ARCHITECTURE.md` §2.4): [`BatchCoordinator`] never opens a `FileSender`
//! itself, it only tracks which streams are ready and reports their outcome as the caller drives
//! them. [`build_batch_accept`] is the symmetric receiver-side helper: a pure function from an
//! offer plus a per-file decision to the `BATCH_ACCEPT` response.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use otx_protocol::{
    BatchAcceptPayload, BatchOfferError, BatchOfferPayload, CollisionPolicy, FileDecision,
    FileSummary, OfferDecision,
};

/// Errors building a batch offer or applying its accept response.
#[derive(Debug, thiserror::Error)]
pub enum BatchError {
    /// An I/O operation failed statting a source file.
    #[error("I/O error reading batch source file {path:?}: {source}")]
    Io {
        /// The file that could not be statted.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// No source files were given.
    #[error("a batch must contain at least one file")]
    Empty,
    /// The accept response, or a lifecycle call, referenced a stream UUID this batch never
    /// offered.
    #[error("referenced a stream UUID this batch never offered")]
    UnknownStream,
    /// A lifecycle transition was requested from a state that does not allow it (for example,
    /// completing a stream that was never started).
    #[error("stream is in state {actual:?}, which cannot transition via this call")]
    WrongState {
        /// The stream's actual current state.
        actual: StreamState,
    },
    /// Building the underlying `BATCH_OFFER` payload failed.
    #[error(transparent)]
    Offer(#[from] BatchOfferError),
}

/// This stream's outcome within the batch, after the peer's `BATCH_ACCEPT` and any subsequent
/// transfer progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamState {
    /// Offered; the peer has not yet responded (or this coordinator hasn't applied the
    /// response).
    AwaitingAccept,
    /// The peer rejected this file.
    Rejected {
        /// The peer's rejection reason code, if given.
        reason_code: Option<u32>,
    },
    /// The peer skipped this file.
    Skipped,
    /// Accepted; not yet started.
    Pending {
        /// Collision policy the peer wants applied.
        collision_policy: CollisionPolicy,
        /// The receiver-resolved display name, if it renamed the file.
        resolved_display_name: Option<String>,
    },
    /// A `FileSender` is actively sending this stream.
    Sending,
    /// This stream finished successfully.
    Completed,
    /// This stream failed (I/O error, rejected `FIN`, and so on).
    Failed,
}

/// One accepted file, ready for an external scheduler to open a `FileSender` for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedStream {
    /// This stream's identity.
    pub stream_uuid: [u8; 16],
    /// The local source file to send.
    pub source_path: PathBuf,
    /// Collision policy the peer wants applied.
    pub collision_policy: CollisionPolicy,
    /// The receiver-resolved display name, if it renamed the file.
    pub resolved_display_name: Option<String>,
}

/// Aggregate counts across a batch's streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatchProgress {
    /// Total files offered.
    pub total: u32,
    /// Files the peer rejected.
    pub rejected: u32,
    /// Files the peer skipped.
    pub skipped: u32,
    /// Files accepted but not yet started.
    pub pending: u32,
    /// Files currently sending.
    pub sending: u32,
    /// Files that finished successfully.
    pub completed: u32,
    /// Files that failed.
    pub failed: u32,
}

struct StagedFile {
    source_path: PathBuf,
    state: StreamState,
}

/// Coordinates one multi-file batch: offer construction, accept-response application, and
/// per-stream lifecycle tracking.
pub struct BatchCoordinator {
    files: BTreeMap<[u8; 16], StagedFile>,
    order: Vec<[u8; 16]>,
}

impl BatchCoordinator {
    /// Stats every path in `source_paths` and builds the `BATCH_OFFER` payload to send, along
    /// with the coordinator that will interpret the peer's response.
    ///
    /// # Errors
    /// Returns [`BatchError::Empty`] if `source_paths` is empty, [`BatchError::Io`] if a file
    /// cannot be statted, or [`BatchError::Offer`] if the resulting payload fails validation.
    pub async fn offer(
        batch_uuid: [u8; 16],
        source_paths: &[PathBuf],
        sender_note: Option<String>,
        policy_flags: u32,
    ) -> Result<(BatchOfferPayload, Self), BatchError> {
        if source_paths.is_empty() {
            return Err(BatchError::Empty);
        }

        let mut files = BTreeMap::new();
        let mut order = Vec::with_capacity(source_paths.len());
        let mut summaries = Vec::with_capacity(source_paths.len());
        let mut total_original_bytes = 0u64;

        for path in source_paths {
            let metadata = tokio::fs::metadata(path)
                .await
                .map_err(|source| BatchError::Io {
                    path: path.clone(),
                    source,
                })?;
            let original_len = metadata.len();
            let stream_uuid = *otx_protocol::StreamUuid::new_random().0.as_bytes();
            let display_name = display_name_for(path);

            total_original_bytes = total_original_bytes.saturating_add(original_len);
            summaries.push(FileSummary {
                stream_uuid,
                sanitized_display_name: display_name,
                original_byte_size: original_len,
                mime_hint: None,
                flags: 0,
            });
            files.insert(
                stream_uuid,
                StagedFile {
                    source_path: path.clone(),
                    state: StreamState::AwaitingAccept,
                },
            );
            order.push(stream_uuid);
        }

        let offer_payload = BatchOfferPayload {
            batch_uuid,
            total_original_bytes,
            files: summaries,
            sender_note,
            policy_flags,
        };
        offer_payload.validate()?;

        Ok((offer_payload, Self { files, order }))
    }

    /// Applies the peer's `BATCH_ACCEPT`, moving every decided stream out of `AwaitingAccept` and
    /// returning the streams that became [`StreamState::Pending`] (ready for a `FileSender`), in
    /// offer order.
    ///
    /// # Errors
    /// Returns [`BatchError::UnknownStream`] if a decision names a stream this batch never
    /// offered.
    pub fn apply_accept(
        &mut self,
        accept: &BatchAcceptPayload,
    ) -> Result<Vec<AcceptedStream>, BatchError> {
        for decision in &accept.decisions {
            let staged = self
                .files
                .get_mut(&decision.stream_uuid)
                .ok_or(BatchError::UnknownStream)?;
            staged.state = state_from_decision(decision);
        }
        Ok(self.pending_streams())
    }

    /// Every stream currently in [`StreamState::Pending`], in offer order.
    #[must_use]
    pub fn pending_streams(&self) -> Vec<AcceptedStream> {
        self.order
            .iter()
            .filter_map(|stream_uuid| {
                let staged = self.files.get(stream_uuid)?;
                let StreamState::Pending {
                    collision_policy,
                    resolved_display_name,
                } = &staged.state
                else {
                    return None;
                };
                Some(AcceptedStream {
                    stream_uuid: *stream_uuid,
                    source_path: staged.source_path.clone(),
                    collision_policy: *collision_policy,
                    resolved_display_name: resolved_display_name.clone(),
                })
            })
            .collect()
    }

    /// This stream's current state, if it belongs to this batch.
    #[must_use]
    pub fn state_of(&self, stream_uuid: [u8; 16]) -> Option<&StreamState> {
        self.files.get(&stream_uuid).map(|staged| &staged.state)
    }

    /// Marks a [`StreamState::Pending`] stream as actively sending.
    ///
    /// # Errors
    /// Returns [`BatchError::UnknownStream`] or [`BatchError::WrongState`] if the stream is not
    /// currently `Pending`.
    pub fn mark_started(&mut self, stream_uuid: [u8; 16]) -> Result<(), BatchError> {
        self.transition(stream_uuid, |state| {
            matches!(state, StreamState::Pending { .. })
        })
        .map(|staged| staged.state = StreamState::Sending)
    }

    /// Marks a [`StreamState::Sending`] stream as completed.
    ///
    /// # Errors
    /// Returns [`BatchError::UnknownStream`] or [`BatchError::WrongState`] if the stream is not
    /// currently `Sending`.
    pub fn mark_completed(&mut self, stream_uuid: [u8; 16]) -> Result<(), BatchError> {
        self.transition(stream_uuid, |state| *state == StreamState::Sending)
            .map(|staged| staged.state = StreamState::Completed)
    }

    /// Marks a [`StreamState::Sending`] stream as failed.
    ///
    /// # Errors
    /// Returns [`BatchError::UnknownStream`] or [`BatchError::WrongState`] if the stream is not
    /// currently `Sending`.
    pub fn mark_failed(&mut self, stream_uuid: [u8; 16]) -> Result<(), BatchError> {
        self.transition(stream_uuid, |state| *state == StreamState::Sending)
            .map(|staged| staged.state = StreamState::Failed)
    }

    fn transition(
        &mut self,
        stream_uuid: [u8; 16],
        allowed: impl FnOnce(&StreamState) -> bool,
    ) -> Result<&mut StagedFile, BatchError> {
        let staged = self
            .files
            .get_mut(&stream_uuid)
            .ok_or(BatchError::UnknownStream)?;
        if !allowed(&staged.state) {
            return Err(BatchError::WrongState {
                actual: staged.state.clone(),
            });
        }
        Ok(staged)
    }

    /// Whether every stream has reached a terminal state (no stream is still `AwaitingAccept`,
    /// `Pending`, or `Sending`).
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.files.values().all(|staged| {
            matches!(
                staged.state,
                StreamState::Rejected { .. }
                    | StreamState::Skipped
                    | StreamState::Completed
                    | StreamState::Failed
            )
        })
    }

    /// Aggregate counts across every stream in this batch.
    #[must_use]
    pub fn progress(&self) -> BatchProgress {
        let mut progress = BatchProgress {
            total: u32::try_from(self.files.len()).unwrap_or(u32::MAX),
            ..BatchProgress::default()
        };
        for staged in self.files.values() {
            match &staged.state {
                StreamState::AwaitingAccept => {}
                StreamState::Rejected { .. } => progress.rejected += 1,
                StreamState::Skipped => progress.skipped += 1,
                StreamState::Pending { .. } => progress.pending += 1,
                StreamState::Sending => progress.sending += 1,
                StreamState::Completed => progress.completed += 1,
                StreamState::Failed => progress.failed += 1,
            }
        }
        progress
    }
}

fn state_from_decision(decision: &FileDecision) -> StreamState {
    match decision.decision {
        OfferDecision::Reject => StreamState::Rejected {
            reason_code: decision.rejection_reason_code,
        },
        OfferDecision::Skip => StreamState::Skipped,
        OfferDecision::Accept => StreamState::Pending {
            collision_policy: decision.collision_policy,
            resolved_display_name: decision.resolved_display_name.clone(),
        },
    }
}

fn display_name_for(path: &Path) -> String {
    path.file_name().map_or_else(
        || "file".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The receiver's decision for one offered file (`docs/19` §10 offer-decision registry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiverDecision {
    /// Accept this file.
    Accept {
        /// Collision policy to apply if a file with the resolved name already exists.
        collision_policy: CollisionPolicy,
        /// The name to save the file under, if different from the sender's offered name.
        resolved_display_name: Option<String>,
    },
    /// Reject this file.
    Reject {
        /// An optional stable reason code (`docs/19` error-code registry).
        reason_code: Option<u32>,
    },
    /// Skip this file (neither accepted nor rejected as an error).
    Skip,
}

/// Builds the `BATCH_ACCEPT` payload responding to `offer`, applying `decide` to every offered
/// file in order (`docs/19` §10).
///
/// Pure and synchronous: this is the receiver-side counterpart of [`BatchCoordinator::offer`],
/// but unlike the sender side it does no I/O of its own — the decision (accept/reject/skip,
/// disk-space checks, and so on) is the caller's policy.
pub fn build_batch_accept(
    offer: &BatchOfferPayload,
    receiver_free_bytes: Option<u64>,
    response_flags: u32,
    mut decide: impl FnMut(&FileSummary) -> ReceiverDecision,
) -> BatchAcceptPayload {
    let decisions = offer
        .files
        .iter()
        .map(|file| decision_for(file, decide(file)))
        .collect();

    BatchAcceptPayload {
        batch_uuid: offer.batch_uuid,
        decisions,
        receiver_free_bytes,
        response_flags,
    }
}

fn decision_for(file: &FileSummary, choice: ReceiverDecision) -> FileDecision {
    let (decision, collision_policy, resolved_display_name, rejection_reason_code) = match choice {
        ReceiverDecision::Accept {
            collision_policy,
            resolved_display_name,
        } => (
            OfferDecision::Accept,
            collision_policy,
            resolved_display_name,
            None,
        ),
        ReceiverDecision::Reject { reason_code } => (
            OfferDecision::Reject,
            CollisionPolicy::Reject,
            None,
            reason_code,
        ),
        ReceiverDecision::Skip => (OfferDecision::Skip, CollisionPolicy::Reject, None, None),
    };
    FileDecision {
        stream_uuid: file.stream_uuid,
        decision,
        collision_policy,
        resolved_display_name,
        rejection_reason_code,
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{
        BatchCoordinator, BatchError, BatchProgress, ReceiverDecision, StreamState,
        build_batch_accept,
    };
    use otx_protocol::{BatchAcceptPayload, CollisionPolicy, FileDecision, OfferDecision};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    async fn write_files(
        dir: &std::path::Path,
        sizes: &[usize],
    ) -> Result<Vec<std::path::PathBuf>, std::io::Error> {
        let mut paths = Vec::new();
        for (i, len) in sizes.iter().enumerate() {
            let path = dir.join(format!("file-{i}.bin"));
            tokio::fs::write(&path, vec![0x11u8; *len]).await?;
            paths.push(path);
        }
        Ok(paths)
    }

    #[tokio::test]
    async fn offer_builds_a_consistent_payload() -> TestResult {
        let dir = tempfile::tempdir()?;
        let paths = write_files(dir.path(), &[10, 20, 30]).await?;

        let (offer, _coordinator) =
            BatchCoordinator::offer([1u8; 16], &paths, Some("hi".to_owned()), 0).await?;

        assert_eq!(offer.batch_uuid, [1u8; 16]);
        assert_eq!(offer.files.len(), 3);
        assert_eq!(offer.total_original_bytes, 60);
        offer.validate()?;
        Ok(())
    }

    #[tokio::test]
    async fn offer_rejects_an_empty_file_list() -> TestResult {
        let result = BatchCoordinator::offer([1u8; 16], &[], None, 0).await;
        assert!(matches!(result, Err(BatchError::Empty)));
        Ok(())
    }

    #[tokio::test]
    async fn offer_rejects_a_missing_source_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("does-not-exist.bin");
        let result = BatchCoordinator::offer([1u8; 16], &[missing], None, 0).await;
        assert!(matches!(result, Err(BatchError::Io { .. })));
        Ok(())
    }

    #[tokio::test]
    async fn apply_accept_transitions_each_stream_by_decision() -> TestResult {
        let dir = tempfile::tempdir()?;
        let paths = write_files(dir.path(), &[10, 20, 30]).await?;
        let (offer, mut coordinator) = BatchCoordinator::offer([1u8; 16], &paths, None, 0).await?;

        let accept = BatchAcceptPayload {
            batch_uuid: offer.batch_uuid,
            decisions: vec![
                FileDecision {
                    stream_uuid: offer.files[0].stream_uuid,
                    decision: OfferDecision::Accept,
                    collision_policy: CollisionPolicy::Rename,
                    resolved_display_name: Some("renamed.bin".to_owned()),
                    rejection_reason_code: None,
                },
                FileDecision {
                    stream_uuid: offer.files[1].stream_uuid,
                    decision: OfferDecision::Reject,
                    collision_policy: CollisionPolicy::Reject,
                    resolved_display_name: None,
                    rejection_reason_code: Some(7),
                },
                FileDecision {
                    stream_uuid: offer.files[2].stream_uuid,
                    decision: OfferDecision::Skip,
                    collision_policy: CollisionPolicy::Reject,
                    resolved_display_name: None,
                    rejection_reason_code: None,
                },
            ],
            receiver_free_bytes: Some(1_000_000),
            response_flags: 0,
        };

        let pending = coordinator.apply_accept(&accept)?;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].stream_uuid, offer.files[0].stream_uuid);
        assert_eq!(pending[0].source_path, paths[0]);
        assert_eq!(pending[0].collision_policy, CollisionPolicy::Rename);
        assert_eq!(
            pending[0].resolved_display_name.as_deref(),
            Some("renamed.bin")
        );

        assert!(matches!(
            coordinator.state_of(offer.files[0].stream_uuid),
            Some(StreamState::Pending { .. })
        ));
        assert!(matches!(
            coordinator.state_of(offer.files[1].stream_uuid),
            Some(StreamState::Rejected {
                reason_code: Some(7)
            })
        ));
        assert!(matches!(
            coordinator.state_of(offer.files[2].stream_uuid),
            Some(StreamState::Skipped)
        ));
        assert!(!coordinator.is_complete());
        Ok(())
    }

    #[tokio::test]
    async fn apply_accept_rejects_an_unknown_stream() -> TestResult {
        let dir = tempfile::tempdir()?;
        let paths = write_files(dir.path(), &[10]).await?;
        let (offer, mut coordinator) = BatchCoordinator::offer([1u8; 16], &paths, None, 0).await?;

        let accept = BatchAcceptPayload {
            batch_uuid: offer.batch_uuid,
            decisions: vec![FileDecision {
                stream_uuid: [0xFFu8; 16],
                decision: OfferDecision::Accept,
                collision_policy: CollisionPolicy::Reject,
                resolved_display_name: None,
                rejection_reason_code: None,
            }],
            receiver_free_bytes: None,
            response_flags: 0,
        };

        assert!(matches!(
            coordinator.apply_accept(&accept),
            Err(BatchError::UnknownStream)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn lifecycle_transitions_reach_completion_and_reject_wrong_states() -> TestResult {
        let dir = tempfile::tempdir()?;
        let paths = write_files(dir.path(), &[10, 20]).await?;
        let (offer, mut coordinator) = BatchCoordinator::offer([1u8; 16], &paths, None, 0).await?;

        let accept = BatchAcceptPayload {
            batch_uuid: offer.batch_uuid,
            decisions: vec![
                FileDecision {
                    stream_uuid: offer.files[0].stream_uuid,
                    decision: OfferDecision::Accept,
                    collision_policy: CollisionPolicy::Reject,
                    resolved_display_name: None,
                    rejection_reason_code: None,
                },
                FileDecision {
                    stream_uuid: offer.files[1].stream_uuid,
                    decision: OfferDecision::Accept,
                    collision_policy: CollisionPolicy::Reject,
                    resolved_display_name: None,
                    rejection_reason_code: None,
                },
            ],
            receiver_free_bytes: None,
            response_flags: 0,
        };
        coordinator.apply_accept(&accept)?;

        let first = offer.files[0].stream_uuid;
        let second = offer.files[1].stream_uuid;

        // Completing before starting is not allowed.
        assert!(matches!(
            coordinator.mark_completed(first),
            Err(BatchError::WrongState { .. })
        ));

        coordinator.mark_started(first)?;
        coordinator.mark_completed(first)?;
        coordinator.mark_started(second)?;
        coordinator.mark_failed(second)?;

        assert!(coordinator.is_complete());
        assert_eq!(
            coordinator.progress(),
            BatchProgress {
                total: 2,
                completed: 1,
                failed: 1,
                ..BatchProgress::default()
            }
        );
        Ok(())
    }

    #[test]
    fn build_batch_accept_applies_decisions_in_offer_order() {
        let offer = otx_protocol::BatchOfferPayload {
            batch_uuid: [1u8; 16],
            total_original_bytes: 30,
            files: vec![
                otx_protocol::FileSummary {
                    stream_uuid: [2u8; 16],
                    sanitized_display_name: "a.txt".to_owned(),
                    original_byte_size: 10,
                    mime_hint: None,
                    flags: 0,
                },
                otx_protocol::FileSummary {
                    stream_uuid: [3u8; 16],
                    sanitized_display_name: "b.txt".to_owned(),
                    original_byte_size: 20,
                    mime_hint: None,
                    flags: 0,
                },
            ],
            sender_note: None,
            policy_flags: 0,
        };

        let accept = build_batch_accept(&offer, Some(500), 0, |file| {
            if file.stream_uuid == [2u8; 16] {
                ReceiverDecision::Accept {
                    collision_policy: CollisionPolicy::Rename,
                    resolved_display_name: None,
                }
            } else {
                ReceiverDecision::Reject {
                    reason_code: Some(1),
                }
            }
        });

        accept.validate().expect("built payload is valid");
        let bytes = accept.encode().expect("valid payload encodes");
        let decoded = BatchAcceptPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, accept);

        assert_eq!(accept.decisions.len(), 2);
        assert_eq!(accept.decisions[0].stream_uuid, [2u8; 16]);
        assert_eq!(accept.decisions[0].decision, OfferDecision::Accept);
        assert_eq!(accept.decisions[1].stream_uuid, [3u8; 16]);
        assert_eq!(accept.decisions[1].decision, OfferDecision::Reject);
    }
}
