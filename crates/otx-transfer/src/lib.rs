#![forbid(unsafe_code)]

//! Streaming transfer orchestration.

/// Direction of a logical transfer relative to the local endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDirection {
    Sending,
    Receiving,
}
