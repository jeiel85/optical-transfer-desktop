//! Adaptive optical-profile/target-FPS controller with asymmetric hysteresis.
//!
//! `docs/08_IMPLEMENTATION_GOALS.md` Goal 3 exit gate: "profile downgrade occurs under induced
//! blur/loss and upgrade only after stability window".
//!
//! Decoupled from wire types (`AckPayload`/`CalibratePayload`) so it stays testable with
//! synthetic samples: the caller extracts `success_permille`/`blur_score_permille` from whichever
//! frame arrived (`docs/19_PAYLOAD_SCHEMAS.md` §6, §13) and feeds them in as a [`QualitySample`].

use std::time::{Duration, Instant};

/// A link-quality sample feeding the adaptive controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualitySample {
    /// Decode success rate in permille (0-1000).
    pub success_permille: u16,
    /// Blur score in permille (0-1000), when available (only `CALIBRATE` reports carry this).
    pub blur_score_permille: Option<u16>,
}

/// Threshold configuration for [`ProfileController`].
#[derive(Debug, Clone, Copy)]
pub struct ProfileControllerConfig {
    /// Success rate below which the profile downgrades immediately.
    pub downgrade_success_permille: u16,
    /// Blur score at or above which the profile downgrades immediately.
    pub downgrade_blur_permille: u16,
    /// Success rate a sample must meet or exceed to count toward the upgrade stability window.
    pub upgrade_success_permille: u16,
    /// Blur score a sample must stay below to count toward the upgrade stability window.
    pub upgrade_blur_permille: u16,
    /// Minimum duration of continuously good samples required before upgrading.
    pub stability_window: Duration,
}

impl Default for ProfileControllerConfig {
    fn default() -> Self {
        Self {
            downgrade_success_permille: 700,
            downgrade_blur_permille: 600,
            upgrade_success_permille: 950,
            upgrade_blur_permille: 200,
            stability_window: Duration::from_secs(10),
        }
    }
}

/// A profile-change decision produced by [`ProfileController::observe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileDecision {
    /// No change: stay on the current profile tier.
    Hold,
    /// Downgrade to the next lower-density profile tier immediately.
    Downgrade,
    /// Upgrade to the next higher-density profile tier: the stability window has elapsed.
    Upgrade,
}

/// Adaptive profile/FPS controller. Downgrades on the first bad sample; upgrades only after a
/// continuous stability window of good samples (asymmetric hysteresis).
#[derive(Debug, Clone)]
pub struct ProfileController {
    config: ProfileControllerConfig,
    current_tier: u8,
    max_tier: u8,
    good_since: Option<Instant>,
}

impl ProfileController {
    /// Creates a controller starting at `current_tier` (clamped to `max_tier`), where tier `0` is
    /// the least dense/most conservative profile and `max_tier` the densest.
    #[must_use]
    pub fn new(config: ProfileControllerConfig, current_tier: u8, max_tier: u8) -> Self {
        Self {
            config,
            current_tier: current_tier.min(max_tier),
            max_tier,
            good_since: None,
        }
    }

    /// The current profile tier.
    #[must_use]
    pub const fn current_tier(&self) -> u8 {
        self.current_tier
    }

    /// Observes one quality sample at `now`, updates internal tier state, and returns the
    /// resulting decision.
    pub fn observe(&mut self, sample: QualitySample, now: Instant) -> ProfileDecision {
        let is_bad = sample.success_permille < self.config.downgrade_success_permille
            || sample
                .blur_score_permille
                .is_some_and(|blur| blur >= self.config.downgrade_blur_permille);
        if is_bad {
            self.good_since = None;
            if self.current_tier > 0 {
                self.current_tier -= 1;
                return ProfileDecision::Downgrade;
            }
            return ProfileDecision::Hold;
        }

        let is_good = sample.success_permille >= self.config.upgrade_success_permille
            && sample
                .blur_score_permille
                .is_none_or(|blur| blur < self.config.upgrade_blur_permille);
        if !is_good {
            // Neither clearly bad nor clearly good: hold, and do not let a middling sample count
            // toward (or silently continue) an upgrade stability window.
            self.good_since = None;
            return ProfileDecision::Hold;
        }

        let since = *self.good_since.get_or_insert(now);
        if self.current_tier < self.max_tier
            && now.duration_since(since) >= self.config.stability_window
        {
            self.current_tier += 1;
            self.good_since = None;
            return ProfileDecision::Upgrade;
        }
        ProfileDecision::Hold
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{ProfileController, ProfileControllerConfig, ProfileDecision, QualitySample};

    fn good_sample() -> QualitySample {
        QualitySample {
            success_permille: 990,
            blur_score_permille: Some(50),
        }
    }

    fn bad_loss_sample() -> QualitySample {
        QualitySample {
            success_permille: 500,
            blur_score_permille: Some(50),
        }
    }

    fn bad_blur_sample() -> QualitySample {
        QualitySample {
            success_permille: 990,
            blur_score_permille: Some(800),
        }
    }

    #[test]
    fn downgrades_immediately_under_induced_loss() {
        let mut controller = ProfileController::new(ProfileControllerConfig::default(), 2, 2);
        let now = Instant::now();
        assert_eq!(
            controller.observe(bad_loss_sample(), now),
            ProfileDecision::Downgrade
        );
        assert_eq!(controller.current_tier(), 1);
    }

    #[test]
    fn downgrades_immediately_under_induced_blur() {
        let mut controller = ProfileController::new(ProfileControllerConfig::default(), 2, 2);
        let now = Instant::now();
        assert_eq!(
            controller.observe(bad_blur_sample(), now),
            ProfileDecision::Downgrade
        );
        assert_eq!(controller.current_tier(), 1);
    }

    #[test]
    fn does_not_downgrade_below_tier_zero() {
        let mut controller = ProfileController::new(ProfileControllerConfig::default(), 0, 2);
        let now = Instant::now();
        assert_eq!(
            controller.observe(bad_loss_sample(), now),
            ProfileDecision::Hold
        );
        assert_eq!(controller.current_tier(), 0);
    }

    #[test]
    fn upgrades_only_after_the_full_stability_window() {
        let config = ProfileControllerConfig {
            stability_window: Duration::from_secs(10),
            ..ProfileControllerConfig::default()
        };
        let mut controller = ProfileController::new(config, 0, 2);
        let t0 = Instant::now();

        assert_eq!(controller.observe(good_sample(), t0), ProfileDecision::Hold);
        assert_eq!(
            controller.observe(good_sample(), t0 + Duration::from_secs(5)),
            ProfileDecision::Hold,
            "stability window has not yet elapsed"
        );
        assert_eq!(controller.current_tier(), 0);

        assert_eq!(
            controller.observe(good_sample(), t0 + Duration::from_secs(11)),
            ProfileDecision::Upgrade
        );
        assert_eq!(controller.current_tier(), 1);
    }

    #[test]
    fn a_single_bad_sample_resets_the_stability_window() {
        let config = ProfileControllerConfig {
            stability_window: Duration::from_secs(10),
            ..ProfileControllerConfig::default()
        };
        let mut controller = ProfileController::new(config, 0, 2);
        let t0 = Instant::now();

        controller.observe(good_sample(), t0);
        controller.observe(bad_loss_sample(), t0 + Duration::from_secs(5));
        assert_eq!(
            controller.current_tier(),
            0,
            "downgrade from tier 0 is a no-op, but the good streak must still reset"
        );

        // Only 6 seconds of goodness since the interruption; the window has not re-elapsed.
        assert_eq!(
            controller.observe(good_sample(), t0 + Duration::from_secs(11)),
            ProfileDecision::Hold
        );
    }

    #[test]
    fn does_not_upgrade_past_the_max_tier() {
        let config = ProfileControllerConfig {
            stability_window: Duration::from_secs(1),
            ..ProfileControllerConfig::default()
        };
        let mut controller = ProfileController::new(config, 2, 2);
        let t0 = Instant::now();
        controller.observe(good_sample(), t0);
        assert_eq!(
            controller.observe(good_sample(), t0 + Duration::from_secs(2)),
            ProfileDecision::Hold
        );
        assert_eq!(controller.current_tier(), 2);
    }

    #[test]
    fn middling_sample_neither_downgrades_nor_advances_upgrade_window() {
        let config = ProfileControllerConfig::default();
        let mut controller = ProfileController::new(config, 1, 2);
        let middling = QualitySample {
            success_permille: 850,
            blur_score_permille: Some(300),
        };
        let now = Instant::now();
        assert_eq!(controller.observe(middling, now), ProfileDecision::Hold);
        assert_eq!(controller.current_tier(), 1);
    }
}
