//! Per-session, per-opcode token-bucket rate limiting and behavioral anti-cheat anomaly scoring.
//!
//! Provides genre-agnostic edge protection for `shardspan-gateway` ahead of backhaul packet dispatch:
//! - [`TokenBucketLimiter`]: isolates burst capacity and refill rates per `(session_id, Opcode)`.
//! - [`AnomalyScorer`]: accumulates weighted [`AnomalySignal`] events with linear time decay
//!   and shadow-flagging telemetry.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use shardspan_schema::client::Opcode;

/// Configuration for a single token bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BucketConfig {
    /// Maximum number of tokens that can accumulate (burst capacity).
    pub capacity: f64,
    /// Number of tokens replenished per second.
    pub refill_rate_per_sec: f64,
}

impl BucketConfig {
    /// Creates a new [`BucketConfig`] with the given burst capacity and refill rate.
    pub const fn new(capacity: f64, refill_rate_per_sec: f64) -> Self {
        Self {
            capacity,
            refill_rate_per_sec,
        }
    }
}

impl Default for BucketConfig {
    fn default() -> Self {
        Self {
            capacity: 60.0,
            refill_rate_per_sec: 30.0,
        }
    }
}

/// Rate-limiter configuration mapping opcodes to token-bucket parameters.
#[derive(Debug, Clone, Default)]
pub struct RateLimitConfig {
    /// Fallback bucket configuration for opcodes without an explicit override.
    pub default_bucket: BucketConfig,
    /// Per-opcode bucket overrides.
    pub per_opcode: HashMap<Opcode, BucketConfig>,
}

impl RateLimitConfig {
    /// Creates a new [`RateLimitConfig`] with the specified default bucket and no overrides.
    pub fn new(default_bucket: BucketConfig) -> Self {
        Self {
            default_bucket,
            per_opcode: HashMap::new(),
        }
    }

    /// Returns a recommended baseline configuration for typical MMO edge traffic.
    pub fn recommended() -> Self {
        Self::new(BucketConfig::new(40.0, 20.0))
            .with_opcode(Opcode::Movement, BucketConfig::new(90.0, 60.0))
            .with_opcode(Opcode::Ping, BucketConfig::new(10.0, 2.0))
            .with_opcode(Opcode::AuthRequest, BucketConfig::new(5.0, 0.5))
            .with_opcode(Opcode::MarketBuyRequest, BucketConfig::new(10.0, 2.0))
            .with_opcode(Opcode::MarketListRequest, BucketConfig::new(10.0, 2.0))
    }

    /// Registers a per-opcode bucket override.
    pub fn with_opcode(mut self, opcode: Opcode, bucket: BucketConfig) -> Self {
        self.per_opcode.insert(opcode, bucket);
        self
    }

    /// Resolves the effective [`BucketConfig`] for the given [`Opcode`].
    pub fn bucket_for(&self, opcode: Opcode) -> BucketConfig {
        self.per_opcode
            .get(&opcode)
            .copied()
            .unwrap_or(self.default_bucket)
    }
}

/// Outcome of a token-bucket check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RateLimitDecision {
    /// Request is permitted; `remaining_tokens` remain in the bucket.
    Allowed { remaining_tokens: f64 },
    /// Request is rejected; caller should wait at least `retry_after` for 1 token.
    Limited { retry_after: Duration },
}

impl RateLimitDecision {
    /// Returns `true` if the request was allowed.
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed { .. })
    }
}

#[derive(Debug, Clone, Copy)]
struct TokenBucketState {
    tokens: f64,
    last_refill: Instant,
}

/// Thread-safe, per-session, per-opcode token-bucket rate limiter.
#[derive(Debug)]
pub struct TokenBucketLimiter {
    config: RateLimitConfig,
    buckets: DashMap<(u64, Opcode), TokenBucketState>,
}

impl TokenBucketLimiter {
    /// Creates a new [`TokenBucketLimiter`] with the provided configuration.
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            buckets: DashMap::new(),
        }
    }

    /// Creates a new [`TokenBucketLimiter`] using [`RateLimitConfig::default`].
    pub fn with_defaults() -> Self {
        Self::new(RateLimitConfig::default())
    }

    /// Checks and consumes 1 token for `(session_id, opcode)` at `Instant::now()`.
    pub fn check_and_consume(&self, session_id: u64, opcode: Opcode) -> bool {
        self.check_and_consume_at(session_id, opcode, Instant::now())
    }

    /// Checks and consumes 1 token for `(session_id, opcode)` at the supplied `now` timestamp.
    pub fn check_and_consume_at(&self, session_id: u64, opcode: Opcode, now: Instant) -> bool {
        self.evaluate_at(session_id, opcode, now).is_allowed()
    }

    /// Evaluates the token bucket for `(session_id, opcode)` at `now`, returning a [`RateLimitDecision`].
    pub fn evaluate_at(&self, session_id: u64, opcode: Opcode, now: Instant) -> RateLimitDecision {
        let cfg = self.config.bucket_for(opcode);
        let capacity = cfg.capacity.max(0.0);
        let refill_rate = cfg.refill_rate_per_sec.max(0.0);

        let mut entry =
            self.buckets
                .entry((session_id, opcode))
                .or_insert_with(|| TokenBucketState {
                    tokens: capacity,
                    last_refill: now,
                });

        let elapsed = now.saturating_duration_since(entry.last_refill);
        if !elapsed.is_zero() && refill_rate > 0.0 {
            let added = elapsed.as_secs_f64() * refill_rate;
            entry.tokens = (entry.tokens + added).min(capacity);
            entry.last_refill = now;
        } else if now > entry.last_refill {
            entry.last_refill = now;
        }

        if entry.tokens >= 1.0 {
            entry.tokens -= 1.0;
            RateLimitDecision::Allowed {
                remaining_tokens: entry.tokens,
            }
        } else {
            let deficit = 1.0 - entry.tokens;
            let retry_after = if refill_rate > 0.0 {
                Duration::from_secs_f64(deficit / refill_rate)
            } else {
                Duration::MAX
            };
            RateLimitDecision::Limited { retry_after }
        }
    }

    /// Removes all bucket state associated with `session_id`.
    pub fn remove_session(&self, session_id: u64) {
        self.buckets.retain(|&(sid, _), _| sid != session_id);
    }

    /// Prunes buckets that have been idle for at least `max_idle` at `Instant::now()`.
    pub fn prune_idle(&self, max_idle: Duration) {
        self.prune_idle_at(Instant::now(), max_idle);
    }

    /// Prunes buckets that have been idle for at least `max_idle` relative to `now`.
    pub fn prune_idle_at(&self, now: Instant, max_idle: Duration) {
        self.buckets
            .retain(|_, state| now.saturating_duration_since(state.last_refill) < max_idle);
    }

    /// Returns the number of active `(session_id, Opcode)` buckets currently tracked.
    pub fn tracked_buckets(&self) -> usize {
        self.buckets.len()
    }
}

/// Genre-agnostic behavioral anomaly signal emitted at the edge gateway.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnomalySignal {
    /// Observed velocity exceeded the configured maximum movement speed.
    SpeedExcess { observed_speed: f32, max_speed: f32 },
    /// Single-step spatial displacement exceeded the maximum allowed step distance.
    TeleportJump {
        distance: f32,
        max_step_distance: f32,
    },
    /// Session exceeded rate limits for a specific opcode.
    PacketFlood { opcode: Opcode, dropped_count: u64 },
    /// Extensible custom heuristic signal with explicit severity contribution.
    Custom { kind: &'static str, severity: f32 },
}

/// Configuration for [`AnomalyScorer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnomalyConfig {
    /// Score at or above which a session becomes shadow-flagged.
    pub shadow_flag_threshold: f32,
    /// Fraction of `shadow_flag_threshold` below which a shadow-flagged session recovers.
    pub recovery_ratio: f32,
    /// Linear score decay per second when no new anomalies are recorded.
    pub decay_per_sec: f32,
    /// Upper clamp for a session's anomaly score.
    pub max_score: f32,
    /// Base weight for [`AnomalySignal::SpeedExcess`].
    pub speed_weight: f32,
    /// Base weight for [`AnomalySignal::TeleportJump`].
    pub teleport_weight: f32,
    /// Base weight per dropped packet for [`AnomalySignal::PacketFlood`].
    pub packet_flood_weight: f32,
}

impl Default for AnomalyConfig {
    fn default() -> Self {
        Self {
            shadow_flag_threshold: 100.0,
            recovery_ratio: 0.5,
            decay_per_sec: 5.0,
            max_score: 500.0,
            speed_weight: 20.0,
            teleport_weight: 60.0,
            packet_flood_weight: 5.0,
        }
    }
}

/// Snapshot of a session's anomaly state after scoring or querying.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnomalyAssessment {
    /// Current decayed/updated anomaly score.
    pub score: f32,
    /// Whether the session is currently shadow-flagged for telemetry/auditing.
    pub shadow_flagged: bool,
    /// `true` if this event transitioned the session from unflagged to shadow-flagged.
    pub newly_flagged: bool,
    /// Total number of anomaly signals recorded for this session.
    pub signal_count: u64,
}

#[derive(Debug, Clone, Copy)]
struct SessionAnomalyState {
    score: f32,
    shadow_flagged: bool,
    signal_count: u64,
    last_updated: Instant,
}

/// Thread-safe per-session behavioral anti-cheat anomaly scorer with linear time decay
/// and hysteresis-based shadow-flagging.
#[derive(Debug)]
pub struct AnomalyScorer {
    config: AnomalyConfig,
    sessions: DashMap<u64, SessionAnomalyState>,
}

impl AnomalyScorer {
    /// Creates a new [`AnomalyScorer`] with the given [`AnomalyConfig`].
    pub fn new(config: AnomalyConfig) -> Self {
        Self {
            config,
            sessions: DashMap::new(),
        }
    }

    /// Creates a new [`AnomalyScorer`] using [`AnomalyConfig::default`].
    pub fn with_defaults() -> Self {
        Self::new(AnomalyConfig::default())
    }

    /// Records an [`AnomalySignal`] for `session_id` at `Instant::now()`.
    pub fn record_signal(&self, session_id: u64, signal: AnomalySignal) -> AnomalyAssessment {
        self.record_signal_at(session_id, signal, Instant::now())
    }

    /// Records an [`AnomalySignal`] for `session_id` at the supplied `now` timestamp.
    pub fn record_signal_at(
        &self,
        session_id: u64,
        signal: AnomalySignal,
        now: Instant,
    ) -> AnomalyAssessment {
        let delta = self.signal_score(signal);
        let mut entry = self
            .sessions
            .entry(session_id)
            .or_insert_with(|| SessionAnomalyState {
                score: 0.0,
                shadow_flagged: false,
                signal_count: 0,
                last_updated: now,
            });

        self.apply_decay(&mut entry, now);
        entry.score = (entry.score + delta).min(self.config.max_score.max(0.0));
        entry.signal_count = entry.signal_count.saturating_add(1);

        let was_flagged = entry.shadow_flagged;
        if entry.score >= self.config.shadow_flag_threshold {
            entry.shadow_flagged = true;
        }
        let newly_flagged = !was_flagged && entry.shadow_flagged;

        if entry.shadow_flagged {
            metrics::counter!("mmo_gateway_anticheat_shadow_flagged_events_total").increment(1);
            if newly_flagged {
                tracing::warn!(
                    session_id,
                    score = entry.score,
                    signal_count = entry.signal_count,
                    "Session shadow-flagged by edge anomaly scorer"
                );
            }
        }

        AnomalyAssessment {
            score: entry.score,
            shadow_flagged: entry.shadow_flagged,
            newly_flagged,
            signal_count: entry.signal_count,
        }
    }

    /// Evaluates a movement step at `Instant::now()`, recording a `TeleportJump` or `SpeedExcess`
    /// signal if the displacement exceeds the configured bounds.
    pub fn evaluate_movement(
        &self,
        session_id: u64,
        prev_pos: [f32; 3],
        next_pos: [f32; 3],
        dt_secs: f32,
        max_speed: f32,
        max_teleport_dist: f32,
    ) -> Option<AnomalyAssessment> {
        self.evaluate_movement_at(
            session_id,
            prev_pos,
            next_pos,
            dt_secs,
            max_speed,
            max_teleport_dist,
            Instant::now(),
        )
    }

    /// Evaluates a movement step at `now`, recording a `TeleportJump` or `SpeedExcess`
    /// signal if the displacement exceeds the configured bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_movement_at(
        &self,
        session_id: u64,
        prev_pos: [f32; 3],
        next_pos: [f32; 3],
        dt_secs: f32,
        max_speed: f32,
        max_teleport_dist: f32,
        now: Instant,
    ) -> Option<AnomalyAssessment> {
        let dx = next_pos[0] - prev_pos[0];
        let dy = next_pos[1] - prev_pos[1];
        let dz = next_pos[2] - prev_pos[2];
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();

        if !distance.is_finite() {
            return Some(self.record_signal_at(
                session_id,
                AnomalySignal::Custom {
                    kind: "non_finite_position",
                    severity: self.config.teleport_weight,
                },
                now,
            ));
        }

        if max_teleport_dist > 0.0 && distance > max_teleport_dist {
            return Some(self.record_signal_at(
                session_id,
                AnomalySignal::TeleportJump {
                    distance,
                    max_step_distance: max_teleport_dist,
                },
                now,
            ));
        }

        if dt_secs > 0.0 && dt_secs.is_finite() && max_speed > 0.0 {
            let observed_speed = distance / dt_secs;
            if observed_speed > max_speed {
                return Some(self.record_signal_at(
                    session_id,
                    AnomalySignal::SpeedExcess {
                        observed_speed,
                        max_speed,
                    },
                    now,
                ));
            }
        }

        None
    }

    /// Returns whether `session_id` is currently shadow-flagged at `Instant::now()`.
    pub fn is_shadow_flagged(&self, session_id: u64) -> bool {
        self.is_shadow_flagged_at(session_id, Instant::now())
    }

    /// Returns whether `session_id` is currently shadow-flagged at `now` after applying decay.
    pub fn is_shadow_flagged_at(&self, session_id: u64, now: Instant) -> bool {
        let Some(mut entry) = self.sessions.get_mut(&session_id) else {
            return false;
        };
        self.apply_decay(&mut entry, now);
        entry.shadow_flagged
    }

    /// Returns the current decayed anomaly score for `session_id` at `Instant::now()`.
    pub fn score(&self, session_id: u64) -> f32 {
        self.score_at(session_id, Instant::now())
    }

    /// Returns the current decayed anomaly score for `session_id` at `now`.
    pub fn score_at(&self, session_id: u64, now: Instant) -> f32 {
        let Some(mut entry) = self.sessions.get_mut(&session_id) else {
            return 0.0;
        };
        self.apply_decay(&mut entry, now);
        entry.score
    }

    /// Removes anomaly state for a disconnected session.
    pub fn remove_session(&self, session_id: u64) {
        self.sessions.remove(&session_id);
    }

    /// Returns the number of sessions currently tracked by the scorer.
    pub fn tracked_sessions(&self) -> usize {
        self.sessions.len()
    }

    fn apply_decay(&self, state: &mut SessionAnomalyState, now: Instant) {
        let elapsed = now.saturating_duration_since(state.last_updated);
        if !elapsed.is_zero() {
            let decay = elapsed.as_secs_f32() * self.config.decay_per_sec.max(0.0);
            state.score = (state.score - decay).max(0.0);
            state.last_updated = now;
        }
        let recovery_threshold =
            self.config.shadow_flag_threshold * self.config.recovery_ratio.clamp(0.0, 1.0);
        if state.shadow_flagged && state.score < recovery_threshold {
            state.shadow_flagged = false;
        }
    }

    fn signal_score(&self, signal: AnomalySignal) -> f32 {
        match signal {
            AnomalySignal::SpeedExcess {
                observed_speed,
                max_speed,
            } => {
                if max_speed <= 0.0 || !observed_speed.is_finite() {
                    return self.config.speed_weight;
                }
                let ratio = (observed_speed / max_speed).clamp(1.0, 5.0);
                self.config.speed_weight * ratio
            }
            AnomalySignal::TeleportJump {
                distance,
                max_step_distance,
            } => {
                if max_step_distance <= 0.0 || !distance.is_finite() {
                    return self.config.teleport_weight;
                }
                let ratio = (distance / max_step_distance).clamp(1.0, 4.0);
                self.config.teleport_weight * ratio
            }
            AnomalySignal::PacketFlood { dropped_count, .. } => {
                let count = dropped_count.clamp(1, 50) as f32;
                self.config.packet_flood_weight * count
            }
            AnomalySignal::Custom { severity, .. } => severity.max(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_bucket_exhaustion_and_refill() {
        let cfg = RateLimitConfig::new(BucketConfig::new(3.0, 2.0));
        let limiter = TokenBucketLimiter::new(cfg);
        let t0 = Instant::now();

        assert!(limiter.check_and_consume_at(1, Opcode::Movement, t0));
        assert!(limiter.check_and_consume_at(1, Opcode::Movement, t0));
        assert!(limiter.check_and_consume_at(1, Opcode::Movement, t0));
        // Bucket is now exhausted.
        let decision = limiter.evaluate_at(1, Opcode::Movement, t0);
        assert!(!decision.is_allowed());
        assert_eq!(
            decision,
            RateLimitDecision::Limited {
                retry_after: Duration::from_millis(500)
            }
        );

        // After 250ms at 2 tokens/sec, only 0.5 tokens refilled -> still limited.
        assert!(!limiter.check_and_consume_at(
            1,
            Opcode::Movement,
            t0 + Duration::from_millis(250)
        ));

        // After another 250ms (500ms total), 1.0 token is available.
        assert!(limiter.check_and_consume_at(1, Opcode::Movement, t0 + Duration::from_millis(500)));
        assert!(!limiter.check_and_consume_at(
            1,
            Opcode::Movement,
            t0 + Duration::from_millis(500)
        ));
    }

    #[test]
    fn token_bucket_per_opcode_and_per_session_isolation() {
        let cfg = RateLimitConfig::new(BucketConfig::new(1.0, 1.0))
            .with_opcode(Opcode::Movement, BucketConfig::new(2.0, 1.0));
        let limiter = TokenBucketLimiter::new(cfg);
        let t0 = Instant::now();

        // Exhaust Movement on session 1 (capacity 2).
        assert!(limiter.check_and_consume_at(1, Opcode::Movement, t0));
        assert!(limiter.check_and_consume_at(1, Opcode::Movement, t0));
        assert!(!limiter.check_and_consume_at(1, Opcode::Movement, t0));

        // Interaction on session 1 uses its own default bucket (capacity 1) and is unaffected.
        assert!(limiter.check_and_consume_at(1, Opcode::Interaction, t0));
        assert!(!limiter.check_and_consume_at(1, Opcode::Interaction, t0));

        // Movement on session 2 is completely isolated from session 1.
        assert!(limiter.check_and_consume_at(2, Opcode::Movement, t0));
        assert!(limiter.check_and_consume_at(2, Opcode::Movement, t0));
        assert!(!limiter.check_and_consume_at(2, Opcode::Movement, t0));

        assert_eq!(limiter.tracked_buckets(), 3);
        limiter.remove_session(1);
        assert_eq!(limiter.tracked_buckets(), 1);
    }

    #[test]
    fn token_bucket_idle_pruning() {
        let limiter = TokenBucketLimiter::with_defaults();
        let t0 = Instant::now();

        assert!(limiter.check_and_consume_at(10, Opcode::Ping, t0));
        assert!(limiter.check_and_consume_at(20, Opcode::Ping, t0 + Duration::from_secs(5)));
        assert_eq!(limiter.tracked_buckets(), 2);

        // Prune buckets idle >= 8s at t0 + 10s: session 10 (idle 10s) is pruned, session 20 (idle 5s) stays.
        limiter.prune_idle_at(t0 + Duration::from_secs(10), Duration::from_secs(8));
        assert_eq!(limiter.tracked_buckets(), 1);
    }

    #[test]
    fn anomaly_scorer_shadow_flagging_and_decay_recovery() {
        let cfg = AnomalyConfig {
            shadow_flag_threshold: 100.0,
            recovery_ratio: 0.5,
            decay_per_sec: 10.0,
            max_score: 300.0,
            speed_weight: 25.0,
            teleport_weight: 60.0,
            packet_flood_weight: 10.0,
        };
        let scorer = AnomalyScorer::new(cfg);
        let t0 = Instant::now();

        // First speed excess (2x max speed => 25 * 2 = 50): below threshold 100.
        let a1 = scorer.record_signal_at(
            42,
            AnomalySignal::SpeedExcess {
                observed_speed: 20.0,
                max_speed: 10.0,
            },
            t0,
        );
        assert!(!a1.shadow_flagged);
        assert!(!a1.newly_flagged);
        assert!((a1.score - 50.0).abs() < 1e-4);

        // Teleport jump (1x max_step_distance => 60): total 110 >= 100 -> newly shadow-flagged!
        let a2 = scorer.record_signal_at(
            42,
            AnomalySignal::TeleportJump {
                distance: 30.0,
                max_step_distance: 30.0,
            },
            t0,
        );
        assert!(a2.shadow_flagged);
        assert!(a2.newly_flagged);
        assert!((a2.score - 110.0).abs() < 1e-4);
        assert!(scorer.is_shadow_flagged_at(42, t0));

        // After 3 seconds at decay_per_sec=10.0, score is 80.0 (still >= recovery threshold 50.0).
        let t1 = t0 + Duration::from_secs(3);
        assert!(scorer.is_shadow_flagged_at(42, t1));
        assert!((scorer.score_at(42, t1) - 80.0).abs() < 1e-4);

        // After 7 seconds total (score = 40.0 < 50.0), shadow flag clears via hysteresis.
        let t2 = t0 + Duration::from_secs(7);
        assert!(!scorer.is_shadow_flagged_at(42, t2));
        assert!((scorer.score_at(42, t2) - 40.0).abs() < 1e-4);
    }

    #[test]
    fn anomaly_scorer_evaluate_movement_and_packet_flood() {
        let scorer = AnomalyScorer::with_defaults();
        let t0 = Instant::now();

        // Normal movement: 5m in 1s with max_speed=10, max_teleport=25 -> None.
        assert!(scorer
            .evaluate_movement_at(7, [0.0, 0.0, 0.0], [5.0, 0.0, 0.0], 1.0, 10.0, 25.0, t0)
            .is_none());

        // Speed excess: 20m in 1s with max_speed=10, max_teleport=25 -> SpeedExcess.
        let speed_res = scorer
            .evaluate_movement_at(7, [5.0, 0.0, 0.0], [25.0, 0.0, 0.0], 1.0, 10.0, 25.0, t0)
            .expect("expected speed excess signal");
        assert!(speed_res.score > 0.0);

        // Teleport jump: 100m in 1s -> TeleportJump.
        let tp_res = scorer
            .evaluate_movement_at(7, [25.0, 0.0, 0.0], [125.0, 0.0, 0.0], 1.0, 10.0, 25.0, t0)
            .expect("expected teleport jump signal");
        assert!(tp_res.shadow_flagged);

        // Packet flood signal on another session.
        let flood = scorer.record_signal_at(
            8,
            AnomalySignal::PacketFlood {
                opcode: Opcode::Interaction,
                dropped_count: 5,
            },
            t0,
        );
        assert!((flood.score - 25.0).abs() < 1e-4);
        assert_eq!(scorer.tracked_sessions(), 2);
        scorer.remove_session(7);
        assert_eq!(scorer.tracked_sessions(), 1);
    }
}
