//! Round-trip-time tracking via `KEEPALIVE` ping/pong (`docs/19_PAYLOAD_SCHEMAS.md` §7:
//! "Monotonic values are used only for RTT/diagnostics").

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Tracks outstanding `KEEPALIVE` pings and computes round-trip time from their echoes.
#[derive(Debug)]
pub struct RttTracker {
    outstanding: HashMap<u32, Instant>,
    last_rtt: Option<Duration>,
    smoothed_rtt: Option<Duration>,
}

impl Default for RttTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl RttTracker {
    /// Creates a tracker with no outstanding pings and no RTT sample yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            outstanding: HashMap::new(),
            last_rtt: None,
            smoothed_rtt: None,
        }
    }

    /// Records that a ping with `ping_id` was sent at `now`.
    pub fn record_ping_sent(&mut self, ping_id: u32, now: Instant) {
        self.outstanding.insert(ping_id, now);
    }

    /// Records the peer's echo of `echoed_ping_id` (a `KEEPALIVE`'s key-3 field), computing and
    /// recording an RTT sample if this ping is still outstanding. Returns the freshly computed
    /// RTT, if any.
    pub fn record_echo_received(&mut self, echoed_ping_id: u32, now: Instant) -> Option<Duration> {
        let sent_at = self.outstanding.remove(&echoed_ping_id)?;
        let rtt = now.saturating_duration_since(sent_at);
        self.last_rtt = Some(rtt);
        self.smoothed_rtt = Some(
            self.smoothed_rtt
                .map_or(rtt, |prev| exponential_smooth(prev, rtt)),
        );
        Some(rtt)
    }

    /// Drops outstanding pings sent more than `max_age` before `now` (they will never be
    /// meaningfully echoed).
    pub fn prune_older_than(&mut self, now: Instant, max_age: Duration) {
        self.outstanding
            .retain(|_, sent_at| now.saturating_duration_since(*sent_at) <= max_age);
    }

    /// The most recent single RTT sample.
    #[must_use]
    pub const fn last_rtt(&self) -> Option<Duration> {
        self.last_rtt
    }

    /// An exponentially weighted moving average of RTT samples (TCP-SRTT-style smoothing).
    #[must_use]
    pub const fn smoothed_rtt(&self) -> Option<Duration> {
        self.smoothed_rtt
    }

    /// Number of pings sent but not yet echoed.
    #[must_use]
    pub fn outstanding_count(&self) -> usize {
        self.outstanding.len()
    }
}

/// TCP-SRTT-style smoothing: `smoothed = (7 * prev + 1 * sample) / 8`.
fn exponential_smooth(prev: Duration, sample: Duration) -> Duration {
    let prev_nanos = u64::try_from(prev.as_nanos()).unwrap_or(u64::MAX);
    let sample_nanos = u64::try_from(sample.as_nanos()).unwrap_or(u64::MAX);
    let smoothed_nanos = prev_nanos / 8 * 7 + sample_nanos / 8;
    Duration::from_nanos(smoothed_nanos)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use std::time::{Duration, Instant};

    use super::RttTracker;

    #[test]
    fn round_trip_produces_the_elapsed_duration() {
        let t0 = Instant::now();
        let mut tracker = RttTracker::new();
        tracker.record_ping_sent(1, t0);
        let rtt = tracker.record_echo_received(1, t0 + Duration::from_millis(80));
        assert_eq!(rtt, Some(Duration::from_millis(80)));
        assert_eq!(tracker.last_rtt(), Some(Duration::from_millis(80)));
    }

    #[test]
    fn echo_of_an_unknown_ping_id_is_ignored() {
        let mut tracker = RttTracker::new();
        assert_eq!(tracker.record_echo_received(999, Instant::now()), None);
        assert_eq!(tracker.last_rtt(), None);
    }

    #[test]
    fn duplicate_echo_of_the_same_ping_id_only_counts_once() {
        let t0 = Instant::now();
        let mut tracker = RttTracker::new();
        tracker.record_ping_sent(1, t0);
        tracker
            .record_echo_received(1, t0 + Duration::from_millis(50))
            .expect("first echo");
        assert_eq!(
            tracker.record_echo_received(1, t0 + Duration::from_millis(200)),
            None,
            "the ping is no longer outstanding after its first echo"
        );
    }

    #[test]
    fn smoothed_rtt_moves_toward_new_samples_without_jumping_to_them() {
        let t0 = Instant::now();
        let mut tracker = RttTracker::new();
        tracker.record_ping_sent(1, t0);
        tracker
            .record_echo_received(1, t0 + Duration::from_millis(100))
            .expect("first sample");
        assert_eq!(tracker.smoothed_rtt(), Some(Duration::from_millis(100)));

        tracker.record_ping_sent(2, t0);
        tracker
            .record_echo_received(2, t0 + Duration::from_millis(200))
            .expect("second sample");
        let smoothed = tracker.smoothed_rtt().expect("smoothed value present");
        assert!(
            smoothed > Duration::from_millis(100) && smoothed < Duration::from_millis(200),
            "expected smoothed RTT between the two raw samples, got {smoothed:?}"
        );
    }

    #[test]
    fn pruning_drops_stale_outstanding_pings() {
        let t0 = Instant::now();
        let mut tracker = RttTracker::new();
        tracker.record_ping_sent(1, t0);
        tracker.prune_older_than(t0 + Duration::from_secs(10), Duration::from_secs(5));
        assert_eq!(tracker.outstanding_count(), 0);
        assert_eq!(
            tracker.record_echo_received(1, t0 + Duration::from_secs(11)),
            None
        );
    }
}
