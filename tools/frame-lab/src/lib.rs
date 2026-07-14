#![forbid(unsafe_code)]

//! Pure loss/duplicate/decode-rate metrics for the `frame-lab` CLI's `decode-dir` command
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2 exit gate: "counter gaps, duplicates, and decode
//! rate are measured").
//!
//! Split into its own library target so [`compute_metrics`] stays unit-testable independent of
//! `otx-codec-qr`'s native ZXing-C++ dependency (see `src/main.rs`'s module doc for why that
//! dependency currently blocks `cargo test` linking in this sandbox).

use std::collections::HashSet;

/// Loss/duplicate/decode-rate metrics for one `decode-dir` run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Metrics {
    /// Number of image files considered.
    pub total_images: usize,
    /// Number of images from which a QR symbol was decoded.
    pub qr_decoded: usize,
    /// Number of decoded symbols that were also valid, CRC-checked OTX/1 `Data` frames.
    pub crc_valid_counters: usize,
    /// Number of distinct counter values observed.
    pub unique_counters: usize,
    /// Number of counter observations that repeated an already-seen value.
    pub duplicate_counters: usize,
    /// Number of missing integers strictly between the lowest and highest counter observed.
    pub gap_count: u64,
}

/// Computes [`Metrics`] from the counters successfully decoded out of `total_images` image
/// files, of which `qr_decoded` produced a QR symbol at all.
#[must_use]
pub fn compute_metrics(total_images: usize, qr_decoded: usize, counters: &[u32]) -> Metrics {
    let mut seen = HashSet::with_capacity(counters.len());
    let mut duplicate_counters = 0usize;
    for &counter in counters {
        if !seen.insert(counter) {
            duplicate_counters += 1;
        }
    }
    let gap_count = seen
        .iter()
        .min()
        .zip(seen.iter().max())
        .map_or(0, |(&min, &max)| {
            let span = u64::from(max) - u64::from(min) + 1;
            span - u64::try_from(seen.len()).unwrap_or(0)
        });

    Metrics {
        total_images,
        qr_decoded,
        crc_valid_counters: counters.len(),
        unique_counters: seen.len(),
        duplicate_counters,
        gap_count,
    }
}

#[cfg(test)]
mod tests {
    use super::compute_metrics;

    #[test]
    fn reports_no_gaps_or_duplicates_for_a_clean_sequence() {
        let counters: Vec<u32> = (10..20).collect();
        let metrics = compute_metrics(10, 10, &counters);
        assert_eq!(metrics.unique_counters, 10);
        assert_eq!(metrics.duplicate_counters, 0);
        assert_eq!(metrics.gap_count, 0);
    }

    #[test]
    fn counts_gaps_and_duplicates() {
        // Sequence 0..10 with 3 and 7 missing, and 5 duplicated.
        let counters: Vec<u32> = vec![0, 1, 2, 4, 5, 5, 6, 8, 9];
        let metrics = compute_metrics(9, 9, &counters);
        assert_eq!(metrics.unique_counters, 8);
        assert_eq!(metrics.duplicate_counters, 1);
        assert_eq!(metrics.gap_count, 2);
    }

    #[test]
    fn on_no_decodes_reports_zero_everything() {
        let metrics = compute_metrics(5, 0, &[]);
        assert_eq!(metrics.unique_counters, 0);
        assert_eq!(metrics.gap_count, 0);
    }

    #[test]
    fn single_counter_has_no_gap() {
        let metrics = compute_metrics(1, 1, &[42]);
        assert_eq!(metrics.unique_counters, 1);
        assert_eq!(metrics.gap_count, 0);
    }
}
