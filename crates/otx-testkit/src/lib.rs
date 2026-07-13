#![forbid(unsafe_code)]

//! Deterministic test utilities.

use rand::Rng;
use rand_chacha::ChaCha8Rng;
use rand::SeedableRng;

use serde::{Serialize, Deserialize};

/// Fault model for a virtual optical channel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelFaults {
    pub drop_probability: f32,
    pub duplicate_probability: f32,
    pub corrupt_probability: f32,
    pub reorder_window: u16, // Maximum random jitter added to delay (ms) to cause reordering
    pub delay_min_ms: u64,
    pub delay_max_ms: u64,
}

impl Default for ChannelFaults {
    fn default() -> Self {
        Self {
            drop_probability: 0.0,
            duplicate_probability: 0.0,
            corrupt_probability: 0.0,
            reorder_window: 0,
            delay_min_ms: 0,
            delay_max_ms: 0,
        }
    }
}

/// A frame stored inside the virtual channel's transit queue.
#[derive(Debug, Clone)]
struct TransitFrame {
    pub data: Vec<u8>,
    pub delivery_time_ms: u64,
}

/// A lossy, deterministic virtual optical channel simulator.
pub struct VirtualChannel {
    faults: ChannelFaults,
    rng: ChaCha8Rng,
    current_time_ms: u64,
    queue: Vec<TransitFrame>,
    max_queue_size: usize,
}

impl VirtualChannel {
    /// Creates a new virtual channel simulator with the specified faults and a deterministic random seed.
    pub fn new(faults: ChannelFaults, seed: u64) -> Self {
        Self {
            faults,
            rng: ChaCha8Rng::seed_from_u64(seed),
            current_time_ms: 0,
            queue: Vec::new(),
            max_queue_size: 1000,
        }
    }

    /// Sets the maximum queue size before oldest frames are dropped.
    pub fn set_max_queue_size(&mut self, size: usize) {
        self.max_queue_size = size;
    }

    /// Enqueues a frame into the channel, applying configured drop, duplicate, corrupt, delay, and reorder faults.
    pub fn send(&mut self, frame: Vec<u8>) {
        if frame.is_empty() {
            return;
        }

        // Apply Drop
        if self.rng.gen_range(0.0..1.0f32) < self.faults.drop_probability {
            return;
        }

        // Apply Duplicate
        let mut copies = 1;
        if self.rng.gen_range(0.0..1.0f32) < self.faults.duplicate_probability {
            copies = 2;
        }

        for _ in 0..copies {
            let mut data = frame.clone();

            // Apply Corruption (flip a random byte in the serialized frame)
            if self.rng.gen_range(0.0..1.0f32) < self.faults.corrupt_probability && !data.is_empty() {
                let idx = self.rng.gen_range(0..data.len());
                data[idx] ^= 0xff; // Flip bits
            }

            // Calculate transmission delay and jitter
            let base_delay = if self.faults.delay_max_ms >= self.faults.delay_min_ms {
                self.rng.gen_range(self.faults.delay_min_ms..=self.faults.delay_max_ms)
            } else {
                self.faults.delay_min_ms
            };

            let jitter = if self.faults.reorder_window > 0 {
                self.rng.gen_range(0..=self.faults.reorder_window as u64)
            } else {
                0
            };

            let delivery_time = self.current_time_ms + base_delay + jitter;

            // Enforce queue size bounds
            if self.queue.len() >= self.max_queue_size {
                // Drop the oldest frame in queue to prevent memory growth
                self.queue.remove(0);
            }

            self.queue.push(TransitFrame {
                data,
                delivery_time_ms: delivery_time,
            });
        }
    }

    /// Advances the fake clock of the channel simulator by `ms` milliseconds.
    pub fn tick(&mut self, ms: u64) {
        self.current_time_ms += ms;
    }

    /// Retrieves all frames that are due for delivery at the current simulated time, sorted by delivery time.
    pub fn receive(&mut self) -> Vec<Vec<u8>> {
        // Partition queue into due and pending
        let mut due = Vec::new();
        let mut pending = Vec::new();

        for frame in self.queue.drain(..) {
            if frame.delivery_time_ms <= self.current_time_ms {
                due.push(frame);
            } else {
                pending.push(frame);
            }
        }

        self.queue = pending;

        // Sort due frames by delivery time to ensure deterministic ordering of delivery
        due.sort_by_key(|f| f.delivery_time_ms);

        due.into_iter().map(|f| f.data).collect()
    }

    /// Returns the current simulated virtual time in milliseconds.
    pub fn current_time_ms(&self) -> u64 {
        self.current_time_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_virtual_channel_deterministic_drop() {
        let faults = ChannelFaults {
            drop_probability: 0.5,
            ..Default::default()
        };

        // Seed 42 should give a deterministic drop sequence
        let mut ch = VirtualChannel::new(faults, 42);

        for i in 0..100 {
            ch.send(vec![i]);
        }

        ch.tick(10);
        let received = ch.receive();
        // Since drop is 50%, about half should arrive, and it must be exactly the same for seed 42
        assert!(received.len() > 30 && received.len() < 70);
        
        // Re-run with same seed should yield identical results
        let mut ch2 = VirtualChannel::new(faults, 42);
        for i in 0..100 {
            ch2.send(vec![i]);
        }
        ch2.tick(10);
        let received2 = ch2.receive();
        assert_eq!(received, received2);
    }

    #[test]
    fn test_virtual_channel_delay_and_reorder() {
        let faults = ChannelFaults {
            delay_min_ms: 10,
            delay_max_ms: 20,
            reorder_window: 10,
            ..Default::default()
        };

        let mut ch = VirtualChannel::new(faults, 100);

        ch.send(vec![1]);
        ch.send(vec![2]);
        ch.send(vec![3]);

        // At 0ms, none should be delivered
        assert!(ch.receive().is_empty());

        // Advance to 15ms, some might be ready
        ch.tick(15);
        let r1 = ch.receive();

        // Advance to 40ms, remaining must be delivered
        ch.tick(25);
        let r2 = ch.receive();

        assert_eq!(r1.len() + r2.len(), 3);
    }

    #[test]
    fn test_virtual_channel_corruption() {
        let faults = ChannelFaults {
            corrupt_probability: 1.0,
            ..Default::default()
        };
        let mut ch = VirtualChannel::new(faults, 7);
        let original = vec![1, 2, 3, 4, 5];
        ch.send(original.clone());
        ch.tick(1);
        let received = ch.receive();
        assert_eq!(received.len(), 1);
        assert_ne!(received[0], original); // Must be modified due to corruption
        assert_eq!(received[0].len(), original.len());
    }
}
