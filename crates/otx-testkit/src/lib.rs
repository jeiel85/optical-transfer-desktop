#![forbid(unsafe_code)]

//! Deterministic test utilities.

pub mod secret_store;

pub use secret_store::InMemorySecretStore;

/// Fault model for a virtual optical channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelFaults {
    pub drop_probability: f32,
    pub duplicate_probability: f32,
    pub corrupt_probability: f32,
    pub reorder_window: u16,
}

impl Default for ChannelFaults {
    fn default() -> Self {
        Self {
            drop_probability: 0.0,
            duplicate_probability: 0.0,
            corrupt_probability: 0.0,
            reorder_window: 0,
        }
    }
}
