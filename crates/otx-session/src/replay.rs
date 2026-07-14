//! Per-direction sequence allocation and replay-window rejection
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §3.2, `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §7
//! `DirectionState`).

use otx_protocol::FrameSequence;

/// Minimum replay window width (`docs/03` §3.2: "Receivers maintain a replay window of at least
/// 4096 sequence numbers").
pub const MIN_WINDOW_SIZE: u32 = 4096;

/// Safety margin before 32-bit sequence exhaustion at which new bulk work is refused
/// (`docs/03` §3.2: "implementations reserve a safety margin and refuse new bulk work near
/// exhaustion").
pub const SEQUENCE_EXHAUSTION_MARGIN: u32 = 1_000_000;

/// A sequence was rejected by a [`ReplayWindow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("sequence {0} was already seen or is outside the replay window")]
pub struct ReplayError(pub u32);

/// A sliding-window anti-replay guard for one direction's incoming sequence numbers
/// (`docs/03` §3.2).
#[derive(Debug, Clone)]
pub struct ReplayWindow {
    window_size: u32,
    highest_seen: Option<u32>,
    /// Bit `i` set means `highest_seen - i` was already accepted, for `i` in `0..window_size`.
    seen: Vec<u64>,
}

impl ReplayWindow {
    /// Creates a window at least [`MIN_WINDOW_SIZE`] sequence numbers wide.
    #[must_use]
    pub fn new(window_size: u32) -> Self {
        let window_size = window_size.max(MIN_WINDOW_SIZE);
        let words = usize::try_from(window_size.div_ceil(64))
            .unwrap_or(1)
            .max(1);
        Self {
            window_size,
            highest_seen: None,
            seen: vec![0u64; words],
        }
    }

    /// The highest sequence number accepted so far, if any.
    #[must_use]
    pub const fn highest_seen(&self) -> Option<u32> {
        self.highest_seen
    }

    /// Accepts `sequence` if it has not already been seen and lies within the window, updating
    /// window state.
    ///
    /// # Errors
    /// Returns [`ReplayError`] if `sequence` was already seen or is too old to be represented in
    /// the window.
    pub fn accept(&mut self, sequence: u32) -> Result<(), ReplayError> {
        let Some(highest) = self.highest_seen else {
            self.highest_seen = Some(sequence);
            Self::set_bit(&mut self.seen, 0);
            return Ok(());
        };

        if sequence > highest {
            let shift = sequence - highest;
            self.shift_left(shift);
            self.highest_seen = Some(sequence);
            Self::set_bit(&mut self.seen, 0);
            return Ok(());
        }

        let age = highest - sequence;
        if age >= self.window_size || self.is_seen(age) {
            return Err(ReplayError(sequence));
        }
        Self::set_bit(&mut self.seen, usize::try_from(age).unwrap_or(usize::MAX));
        Ok(())
    }

    fn is_seen(&self, age: u32) -> bool {
        let Ok(index) = usize::try_from(age) else {
            return false;
        };
        let word = index / 64;
        let bit = index % 64;
        self.seen.get(word).is_some_and(|w| w & (1u64 << bit) != 0)
    }

    fn set_bit(seen: &mut [u64], index: usize) {
        let word = index / 64;
        let bit = index % 64;
        if let Some(w) = seen.get_mut(word) {
            *w |= 1u64 << bit;
        }
    }

    /// Advances the window by `shift` positions: every existing "age" grows by `shift`, and ages
    /// that fall outside the window are dropped.
    fn shift_left(&mut self, shift: u32) {
        let total_bits = self.seen.len() * 64;
        let Ok(shift) = usize::try_from(shift) else {
            self.seen.iter_mut().for_each(|w| *w = 0);
            return;
        };
        if shift >= total_bits {
            self.seen.iter_mut().for_each(|w| *w = 0);
            return;
        }

        let mut shifted = vec![0u64; self.seen.len()];
        for old_index in 0..total_bits {
            let word = old_index / 64;
            let bit = old_index % 64;
            let was_set = self.seen.get(word).is_some_and(|w| w & (1u64 << bit) != 0);
            if !was_set {
                continue;
            }
            let new_index = old_index + shift;
            if new_index < total_bits {
                Self::set_bit(&mut shifted, new_index);
            }
        }
        self.seen = shifted;
    }
}

/// A sequence allocator was asked to allocate within the exhaustion safety margin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "direction sequence counter is within the exhaustion safety margin; the session must terminate"
)]
pub struct SequenceExhausted;

/// Allocates strictly increasing per-direction sequence numbers, refusing new work once within
/// [`SEQUENCE_EXHAUSTION_MARGIN`] of wraparound (`docs/03` §3.2).
#[derive(Debug, Clone, Copy)]
pub struct SequenceAllocator {
    next: u32,
}

impl SequenceAllocator {
    /// Starts allocation at sequence one, per `docs/03` §3.2: "The first encrypted frame in a
    /// direction uses sequence one" (sequence zero is reserved for pre-key HELLO frames).
    #[must_use]
    pub const fn starting_at_one() -> Self {
        Self { next: 1 }
    }

    /// The next sequence number that would be allocated, without allocating it.
    #[must_use]
    pub const fn peek_next(&self) -> u32 {
        self.next
    }

    /// Allocates and returns the next sequence number.
    ///
    /// # Errors
    /// Returns [`SequenceExhausted`] once allocating would enter the exhaustion safety margin.
    pub const fn allocate(&mut self) -> Result<FrameSequence, SequenceExhausted> {
        if self.next >= u32::MAX - SEQUENCE_EXHAUSTION_MARGIN {
            return Err(SequenceExhausted);
        }
        let sequence = self.next;
        self.next += 1;
        Ok(FrameSequence(sequence))
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{MIN_WINDOW_SIZE, ReplayError, ReplayWindow, SequenceAllocator, SequenceExhausted};

    #[test]
    fn first_sequence_is_always_accepted() {
        let mut window = ReplayWindow::new(MIN_WINDOW_SIZE);
        assert_eq!(window.accept(1), Ok(()));
        assert_eq!(window.highest_seen(), Some(1));
    }

    #[test]
    fn strictly_increasing_sequences_are_all_accepted() {
        let mut window = ReplayWindow::new(MIN_WINDOW_SIZE);
        for sequence in 1..=1000u32 {
            assert_eq!(window.accept(sequence), Ok(()));
        }
        assert_eq!(window.highest_seen(), Some(1000));
    }

    #[test]
    fn duplicate_sequence_is_rejected() {
        let mut window = ReplayWindow::new(MIN_WINDOW_SIZE);
        window.accept(10).expect("first delivery accepted");
        assert_eq!(window.accept(10), Err(ReplayError(10)));
    }

    #[test]
    fn out_of_order_within_window_is_accepted_once() {
        let mut window = ReplayWindow::new(MIN_WINDOW_SIZE);
        window.accept(100).expect("first delivery accepted");
        window.accept(90).expect("reordered but within window");
        assert_eq!(
            window.accept(90),
            Err(ReplayError(90)),
            "replays of the reordered frame must still be rejected"
        );
    }

    #[test]
    fn sequence_far_older_than_the_window_is_rejected() {
        let mut window = ReplayWindow::new(MIN_WINDOW_SIZE);
        window.accept(10_000).expect("first delivery accepted");
        assert_eq!(window.accept(1), Err(ReplayError(1)));
    }

    #[test]
    fn window_slides_forward_and_still_rejects_recent_replays() {
        let mut window = ReplayWindow::new(MIN_WINDOW_SIZE);
        window.accept(1).expect("first delivery accepted");
        window.accept(2).expect("advance");
        window
            .accept(MIN_WINDOW_SIZE + 500)
            .expect("large forward jump");
        // Sequence 2 is now far outside the window (jump exceeded the window size).
        assert_eq!(window.accept(2), Err(ReplayError(2)));
        // A sequence recently within range of the new highest is still tracked correctly.
        let recent = MIN_WINDOW_SIZE + 500 - 10;
        window.accept(recent).expect("within window of new highest");
        assert_eq!(window.accept(recent), Err(ReplayError(recent)));
    }

    #[test]
    fn requested_window_size_is_never_smaller_than_the_minimum() {
        let window = ReplayWindow::new(10);
        // Constructing with a tiny requested size must still track back this far.
        let mut window = window;
        window.accept(MIN_WINDOW_SIZE).expect("first");
        let old = MIN_WINDOW_SIZE - 1;
        window
            .accept(old)
            .expect("still within the enforced minimum window");
    }

    #[test]
    fn sequence_allocator_starts_at_one_and_increments() {
        let mut allocator = SequenceAllocator::starting_at_one();
        assert_eq!(allocator.peek_next(), 1);
        assert_eq!(allocator.allocate().expect("allocates").0, 1);
        assert_eq!(allocator.allocate().expect("allocates").0, 2);
    }

    #[test]
    fn sequence_allocator_refuses_within_the_exhaustion_margin() {
        let mut allocator = SequenceAllocator {
            next: u32::MAX - super::SEQUENCE_EXHAUSTION_MARGIN,
        };
        assert_eq!(allocator.allocate(), Err(SequenceExhausted));
    }
}
