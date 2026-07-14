#![forbid(unsafe_code)]

//! Streaming transfer orchestration: outgoing block scheduling ([`FileSender`], Goal 5) and
//! incoming block reception ([`FileReceiver`], Goal 7).
//!
//! `docs/08_IMPLEMENTATION_GOALS.md` Goal 5 scope: both `FileSender` and `FileReceiver` are
//! externally driven schedulers with no internal "paused" state — the caller pausing means it
//! simply stops calling `pending_blocks`/`handle_incoming_frame`, and resuming means calling
//! again; cancellation uses the already-existing `ReceiveStorage::abort` (Goal 7). No new pause/
//! resume/cancel state was added here because none of the existing behavior needed it. The
//! transfer progress UI is Goal 8's job.
//!
//! Local verification status: `tests/streaming_transfer.rs` runs full `FileSender` →
//! `otx_testkit` virtual channel → `FileReceiver` transfers at 1 KiB, 1 MiB, 100 MiB, and
//! sparse-like file sizes under 20% drop / 10% duplicate rates, confirming the committed file
//! matches the source byte-for-byte, plus a simulated destination-disk-full failure that surfaces
//! as an error without committing a file. `otx-storage`'s path-traversal/unsafe-name corpus test
//! covers the exit gate's "path traversal corpus is rejected" separately.

/// Direction of a logical transfer relative to the local endpoint.
///
/// Defined in `otx-protocol` because `otx-storage` journals also need it without depending on
/// `otx-transfer`.
pub use otx_protocol::TransferDirection;

pub mod batch;
pub mod compression;
pub mod fec_block;
pub mod receiver;
pub mod sender;

pub use batch::{
    AcceptedStream, BatchCoordinator, BatchError, BatchProgress, ReceiverDecision, StreamState,
    build_batch_accept,
};
pub use compression::{CompressedSpool, CompressionError, CompressionSample, DecompressedOutput};
pub use fec_block::{FecBlockReceiver, FecBlockSender};
pub use receiver::{FileReceiver, FinSummary, IncomingBlockEvent, ReceiveOutcome, TransferError};
pub use sender::{FileSender, OutgoingBlock, SenderError};
