//! Outbound frame priority scheduling and per-stream deficit round robin.
//!
//! `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §12, `docs/03_PROTOCOL_SPECIFICATION.md` §13: "A
//! sender MUST prioritize `FLOW`, `ERROR`, `CANCEL`, ACK, and KEEPALIVE over bulk data".

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

/// Outbound frame scheduling priority classes (`docs/06` §12), ordered highest-priority first by
/// [`FrameClass::priority_rank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameClass {
    /// Immediate next frame: session-fatal control (e.g. `ERROR` at session scope, `CANCEL`).
    FatalControl,
    /// Immediate, ideally deduplicated: `ACK`, `FLOW`, `KEY_CONFIRM`.
    AckFlowKey,
    /// Deadline-based: `KEEPALIVE`.
    Keepalive,
    /// High priority: `MANIFEST`, `FIN`.
    ManifestFin,
    /// Normal-high: retransmitted or repair symbols.
    RetransmitRepair,
    /// Normal: systematic (non-repair) data symbols.
    SystematicData,
    /// State-specific: diagnostics and calibration traffic.
    DiagnosticCalibration,
}

/// Number of distinct [`FrameClass`] priority tiers.
const CLASS_COUNT: usize = 7;

impl FrameClass {
    /// This class's priority rank; `0` is served first.
    #[must_use]
    pub const fn priority_rank(self) -> usize {
        match self {
            Self::FatalControl => 0,
            Self::AckFlowKey => 1,
            Self::Keepalive => 2,
            Self::ManifestFin => 3,
            Self::RetransmitRepair => 4,
            Self::SystematicData => 5,
            Self::DiagnosticCalibration => 6,
        }
    }
}

/// A strict-priority multi-queue: [`Self::pop_next`] always drains a higher-priority
/// [`FrameClass`] completely before touching a lower one, and is FIFO within a class
/// (`docs/06` §12).
#[derive(Debug)]
pub struct PriorityScheduler<T> {
    queues: [VecDeque<T>; CLASS_COUNT],
}

impl<T> Default for PriorityScheduler<T> {
    fn default() -> Self {
        Self {
            queues: [const { VecDeque::new() }; CLASS_COUNT],
        }
    }
}

impl<T> PriorityScheduler<T> {
    /// Creates an empty scheduler.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues `item` under `class`.
    pub fn push(&mut self, class: FrameClass, item: T) {
        if let Some(queue) = self.queues.get_mut(class.priority_rank()) {
            queue.push_back(item);
        }
    }

    /// Removes and returns the next item to send: the oldest item in the highest-priority
    /// nonempty class.
    pub fn pop_next(&mut self) -> Option<T> {
        self.queues.iter_mut().find_map(VecDeque::pop_front)
    }

    /// Whether every class is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queues.iter().all(VecDeque::is_empty)
    }

    /// Total number of items enqueued across every class.
    #[must_use]
    pub fn len(&self) -> usize {
        self.queues.iter().map(VecDeque::len).sum()
    }
}

/// Deficit-round-robin scheduler selecting which stream's systematic-data quantum runs next.
///
/// Weighted by plaintext symbol bytes (`docs/06` §12). A stream marked paused receives no bulk
/// quantum until resumed.
#[derive(Debug)]
pub struct DataScheduler<K> {
    rotation: VecDeque<K>,
    deficits: HashMap<K, i64>,
    paused: HashSet<K>,
    quantum_bytes: u64,
}

impl<K: Eq + Hash + Clone> DataScheduler<K> {
    /// Creates a scheduler granting up to `quantum_bytes` of deficit per stream per round.
    #[must_use]
    pub fn new(quantum_bytes: u64) -> Self {
        Self {
            rotation: VecDeque::new(),
            deficits: HashMap::new(),
            paused: HashSet::new(),
            quantum_bytes,
        }
    }

    /// Adds `key` to the rotation, if not already present.
    pub fn add_stream(&mut self, key: K) {
        if !self.rotation.contains(&key) {
            self.deficits.insert(key.clone(), 0);
            self.rotation.push_back(key);
        }
    }

    /// Removes `key` from the rotation entirely.
    pub fn remove_stream(&mut self, key: &K) {
        self.rotation.retain(|item| item != key);
        self.deficits.remove(key);
        self.paused.remove(key);
    }

    /// Sets whether `key` is paused. A paused stream receives no bulk quantum.
    pub fn set_paused(&mut self, key: K, paused: bool) {
        if paused {
            self.paused.insert(key);
        } else {
            self.paused.remove(&key);
        }
    }

    /// Advances rotation and grants the next eligible stream up to its accumulated deficit,
    /// bounded by `pending_bytes(key)`. Returns `None` if no unpaused stream has pending bytes.
    pub fn next_grant(&mut self, pending_bytes: impl Fn(&K) -> u64) -> Option<(K, u64)> {
        let rotations = self.rotation.len();
        for _ in 0..rotations {
            let key = self.rotation.pop_front()?;
            self.rotation.push_back(key.clone());
            if self.paused.contains(&key) {
                continue;
            }
            let pending = pending_bytes(&key);
            if pending == 0 {
                continue;
            }
            let deficit = self.deficits.entry(key.clone()).or_insert(0);
            *deficit += i64::try_from(self.quantum_bytes).unwrap_or(i64::MAX);
            let pending_signed = i64::try_from(pending).unwrap_or(i64::MAX);
            let grant = (*deficit).min(pending_signed);
            if grant <= 0 {
                continue;
            }
            *deficit -= grant;
            return Some((key, u64::try_from(grant).unwrap_or(0)));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{DataScheduler, FrameClass, PriorityScheduler};

    #[test]
    fn higher_priority_class_always_drains_first() {
        let mut scheduler = PriorityScheduler::new();
        scheduler.push(FrameClass::SystematicData, "data-1");
        scheduler.push(FrameClass::SystematicData, "data-2");
        scheduler.push(FrameClass::AckFlowKey, "ack-1");
        scheduler.push(FrameClass::FatalControl, "cancel-1");
        scheduler.push(FrameClass::AckFlowKey, "flow-1");

        assert_eq!(scheduler.pop_next(), Some("cancel-1"));
        assert_eq!(scheduler.pop_next(), Some("ack-1"));
        assert_eq!(scheduler.pop_next(), Some("flow-1"));
        assert_eq!(scheduler.pop_next(), Some("data-1"));
        assert_eq!(scheduler.pop_next(), Some("data-2"));
        assert_eq!(scheduler.pop_next(), None);
    }

    #[test]
    fn bulk_pressure_never_delays_control_class_items() {
        let mut scheduler = PriorityScheduler::new();
        for i in 0..1000 {
            scheduler.push(FrameClass::SystematicData, i);
        }
        scheduler.push(FrameClass::Keepalive, 9999);
        assert_eq!(
            scheduler.pop_next(),
            Some(9999),
            "keepalive must be served before any queued bulk data"
        );
    }

    #[test]
    fn is_empty_and_len_track_pushes_and_pops() {
        let mut scheduler = PriorityScheduler::new();
        assert!(scheduler.is_empty());
        scheduler.push(FrameClass::ManifestFin, 1);
        assert_eq!(scheduler.len(), 1);
        assert!(!scheduler.is_empty());
        scheduler.pop_next();
        assert!(scheduler.is_empty());
    }

    #[test]
    fn data_scheduler_gives_equal_streams_roughly_equal_grants() {
        let mut scheduler = DataScheduler::new(1000);
        scheduler.add_stream("a");
        scheduler.add_stream("b");

        let mut totals = std::collections::HashMap::new();
        for _ in 0..20 {
            if let Some((key, bytes)) = scheduler.next_grant(|_| 10_000) {
                *totals.entry(key).or_insert(0u64) += bytes;
            }
        }

        let a = *totals.get("a").unwrap_or(&0);
        let b = *totals.get("b").unwrap_or(&0);
        let diff = a.abs_diff(b);
        assert!(
            diff <= 1000,
            "expected roughly fair allocation between equal streams, got a={a} b={b}"
        );
    }

    #[test]
    fn paused_stream_receives_no_grant() {
        let mut scheduler = DataScheduler::new(1000);
        scheduler.add_stream("a");
        scheduler.add_stream("b");
        scheduler.set_paused("a", true);

        for _ in 0..5 {
            let grant = scheduler.next_grant(|_| 5000);
            assert_eq!(
                grant.map(|(key, _)| key),
                Some("b"),
                "only the unpaused stream should ever be granted"
            );
        }
    }

    #[test]
    fn stream_with_no_pending_bytes_is_skipped() {
        let mut scheduler = DataScheduler::new(1000);
        scheduler.add_stream("empty");
        scheduler.add_stream("full");

        let grant = scheduler.next_grant(|key| if *key == "empty" { 0 } else { 500 });
        assert_eq!(grant, Some(("full", 500)));
    }

    #[test]
    fn removed_stream_never_receives_a_grant_again() {
        let mut scheduler = DataScheduler::new(1000);
        scheduler.add_stream("a");
        scheduler.remove_stream(&"a");
        assert_eq!(scheduler.next_grant(|_| 5000), None);
    }
}
