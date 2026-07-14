#![forbid(unsafe_code)]

//! Deterministic test utilities.

pub mod channel;
pub mod secret_store;

pub use channel::{ChannelFaults, FakeClock, TimeRange, simulate};
pub use secret_store::InMemorySecretStore;
