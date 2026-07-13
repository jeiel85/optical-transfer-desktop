#![forbid(unsafe_code)]

//! Streaming transfer orchestration.

/// Direction of a logical transfer relative to the local endpoint.
///
/// Defined in `otx-protocol` because `otx-storage` journals also need it without depending on
/// `otx-transfer`.
pub use otx_protocol::TransferDirection;

pub mod receiver;

pub use receiver::{FileReceiver, FinSummary, IncomingBlockEvent, ReceiveOutcome, TransferError};
