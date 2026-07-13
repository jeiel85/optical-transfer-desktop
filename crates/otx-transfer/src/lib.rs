#![forbid(unsafe_code)]

//! Streaming transfer orchestration.

/// Direction of a logical transfer relative to the local endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDirection {
    /// The local endpoint is sending the transfer.
    Sending,
    /// The local endpoint is receiving the transfer.
    Receiving,
}
