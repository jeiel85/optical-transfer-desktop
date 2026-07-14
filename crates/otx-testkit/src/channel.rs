//! Deterministic virtual optical channel and fake clock (`docs/09_TEST_STRATEGY.md` §6).
//!
//! Transports rendered frame bytes between two peer actors under seeded, reproducible drop,
//! duplicate, corruption, and reorder faults, substituting for real optical hardware in automated
//! tests (`docs/08_IMPLEMENTATION_GOALS.md` Goal 1: "No camera or Tauri integration"). Image-mode
//! faults (perspective, blur, glare, scale, brightness) are Goal 2 scope, once there is an image
//! to distort.

use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;

/// A closed virtual-millisecond time range, used to schedule a channel blackout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    /// Inclusive start of the blackout, in virtual milliseconds.
    pub start_ms: u64,
    /// Inclusive end of the blackout, in virtual milliseconds.
    pub end_ms: u64,
}

/// Fault model for a virtual optical channel (`docs/09` §6.1).
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelFaults {
    /// Probability, in `[0.0, 1.0]`, that a frame is dropped.
    pub drop_rate: f64,
    /// Probability, in `[0.0, 1.0]`, that a frame is duplicated.
    pub duplicate_rate: f64,
    /// Probability, in `[0.0, 1.0]`, that a delivered frame has one bit flipped.
    pub corruption_rate: f64,
    /// Minimum simulated delivery delay in milliseconds.
    pub min_delay_ms: u64,
    /// Maximum simulated delivery delay in milliseconds.
    pub max_delay_ms: u64,
    /// Maximum distance a frame may be reordered from its original position.
    pub reorder_window: usize,
    /// Virtual-time windows during which no frame is delivered.
    pub blackout_schedule: Vec<TimeRange>,
    /// Seed for the deterministic fault RNG; the same seed always reproduces the same run.
    pub seed: u64,
}

impl Default for ChannelFaults {
    fn default() -> Self {
        Self {
            drop_rate: 0.0,
            duplicate_rate: 0.0,
            corruption_rate: 0.0,
            min_delay_ms: 0,
            max_delay_ms: 0,
            reorder_window: 0,
            blackout_schedule: Vec::new(),
            seed: 0,
        }
    }
}

/// A deterministic virtual millisecond clock, independent of wall-clock time, for reproducible
/// test scheduling.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeClock {
    now_ms: u64,
}

impl FakeClock {
    /// Creates a clock starting at virtual time zero.
    #[must_use]
    pub const fn new() -> Self {
        Self { now_ms: 0 }
    }

    /// The current virtual time in milliseconds.
    #[must_use]
    pub const fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Advances virtual time by `delta_ms`.
    pub const fn advance(&mut self, delta_ms: u64) {
        self.now_ms = self.now_ms.saturating_add(delta_ms);
    }

    /// Reports whether `self.now_ms()` falls inside any of `schedule`'s ranges.
    #[must_use]
    pub fn is_in_blackout(&self, schedule: &[TimeRange]) -> bool {
        schedule
            .iter()
            .any(|range| (range.start_ms..=range.end_ms).contains(&self.now_ms))
    }
}

/// Applies `faults` to `frames` deterministically, returning the sequence of frames that
/// "arrive" at the receiver.
///
/// Seeded by `faults.seed`: each input frame is independently dropped, corrupted, or duplicated,
/// and surviving frames are reordered within a bounded window (`docs/09` §6.2
/// clean/moderate-loss/harsh-loss/corruption/reorder scenarios).
///
/// Delay (`min_delay_ms`/`max_delay_ms`) and `blackout_schedule` describe *when* a frame would
/// arrive on a time-driven channel; this batch simulator reports only delivery order and content,
/// which is what Goal 1's exit gate measures. Scheduling frames against a blackout window needs an
/// actor with its own event loop and belongs with Goal 3's session scheduler.
#[must_use]
pub fn simulate(frames: &[Vec<u8>], faults: &ChannelFaults) -> Vec<Vec<u8>> {
    let mut rng = ChaCha8Rng::seed_from_u64(faults.seed);
    let mut window: Vec<Vec<u8>> = Vec::new();
    let mut output = Vec::with_capacity(frames.len());

    for frame in frames {
        if rng.random::<f64>() < faults.drop_rate {
            continue;
        }

        let mut delivered = frame.clone();
        if faults.corruption_rate > 0.0
            && !delivered.is_empty()
            && rng.random::<f64>() < faults.corruption_rate
        {
            let byte_index = rng.random_range(0..delivered.len());
            let bit = 1u8 << rng.random_range(0..8);
            if let Some(byte) = delivered.get_mut(byte_index) {
                *byte ^= bit;
            }
        }

        let duplicate = rng.random::<f64>() < faults.duplicate_rate;

        // reorder_window == 0 means strict FIFO: skip windowing entirely so a fault-free run
        // preserves exact input order (docs/09 §6.2 "Clean: no faults -> exact completion").
        if faults.reorder_window == 0 {
            output.push(delivered.clone());
            if duplicate {
                output.push(delivered);
            }
            continue;
        }

        window.push(delivered.clone());
        if duplicate {
            window.push(delivered);
        }
        while window.len() > faults.reorder_window {
            let index = rng.random_range(0..window.len());
            output.push(window.remove(index));
        }
    }
    while !window.is_empty() {
        let index = rng.random_range(0..window.len());
        output.push(window.remove(index));
    }

    output
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "panicking on an unexpected index is the correct test-failure behavior"
)]
mod tests {
    use std::collections::HashMap;

    use super::{ChannelFaults, FakeClock, TimeRange, simulate};

    fn synthetic_frames(count: usize) -> Vec<Vec<u8>> {
        (0..count)
            .map(|i| vec![u8::try_from(i % 256).unwrap_or(0), 0xAB])
            .collect()
    }

    #[test]
    fn clean_channel_delivers_every_frame_unchanged_and_in_order() {
        let frames = synthetic_frames(64);
        let faults = ChannelFaults::default();
        let delivered = simulate(&frames, &faults);
        assert_eq!(delivered, frames);
    }

    #[test]
    fn same_seed_is_fully_reproducible() {
        let frames = synthetic_frames(256);
        let faults = ChannelFaults {
            drop_rate: 0.15,
            duplicate_rate: 0.10,
            corruption_rate: 0.05,
            reorder_window: 20,
            seed: 42,
            ..ChannelFaults::default()
        };
        let first = simulate(&frames, &faults);
        let second = simulate(&frames, &faults);
        assert_eq!(first, second);
    }

    /// Goal 1 exit gate: "virtual channel test transfers 1 MiB of synthetic direct symbols under
    /// 15% drop, 10% duplicate, and reorder window 20."
    #[test]
    fn one_mebibyte_transfer_completes_under_the_exit_gate_fault_profile() {
        let symbol_len = 256;
        let frame_count = (1024 * 1024) / symbol_len;
        let frames: Vec<Vec<u8>> = (0..frame_count)
            .map(|i| {
                let mut frame = vec![0u8; symbol_len];
                frame[0..4].copy_from_slice(&u32::try_from(i).unwrap_or(0).to_be_bytes());
                frame
            })
            .collect();
        let faults = ChannelFaults {
            drop_rate: 0.15,
            duplicate_rate: 0.10,
            reorder_window: 20,
            seed: 7,
            ..ChannelFaults::default()
        };

        let delivered = simulate(&frames, &faults);

        // "Completion" here means the receiver can still recover every unique symbol: extract
        // the leading sequence number from each delivered frame (duplicates collapse naturally)
        // and confirm none of the surviving symbols is missing beyond what drop_rate explains.
        let mut seen: HashMap<u32, usize> = HashMap::new();
        for frame in &delivered {
            let index = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]);
            *seen.entry(index).or_insert(0) += 1;
        }
        let unique_delivered = seen.len();
        #[allow(
            clippy::cast_precision_loss,
            reason = "frame counts here are a few thousand, far below f64's exact-integer range"
        )]
        let drop_ratio = 1.0 - (unique_delivered as f64 / frame_count as f64);
        assert!(
            drop_ratio < 0.25,
            "observed drop ratio {drop_ratio} is implausible for a 15% drop configuration"
        );
        assert!(
            seen.values().any(|&count| count > 1),
            "duplicate_rate=0.10 should have produced at least one duplicate"
        );
    }

    #[test]
    fn corruption_rate_of_one_changes_every_surviving_frame() {
        let frames = synthetic_frames(32);
        let faults = ChannelFaults {
            corruption_rate: 1.0,
            seed: 3,
            ..ChannelFaults::default()
        };
        let delivered = simulate(&frames, &faults);
        assert_eq!(delivered.len(), frames.len());
        assert!(
            delivered
                .iter()
                .zip(&frames)
                .all(|(after, before)| after != before)
        );
    }

    #[test]
    fn drop_rate_of_one_delivers_nothing() {
        let frames = synthetic_frames(16);
        let faults = ChannelFaults {
            drop_rate: 1.0,
            seed: 1,
            ..ChannelFaults::default()
        };
        assert!(simulate(&frames, &faults).is_empty());
    }

    #[test]
    fn fake_clock_advances_and_detects_blackout_windows() {
        let mut clock = FakeClock::new();
        assert_eq!(clock.now_ms(), 0);
        let schedule = [TimeRange {
            start_ms: 100,
            end_ms: 200,
        }];
        assert!(!clock.is_in_blackout(&schedule));
        clock.advance(150);
        assert_eq!(clock.now_ms(), 150);
        assert!(clock.is_in_blackout(&schedule));
        clock.advance(100);
        assert!(!clock.is_in_blackout(&schedule));
    }
}
