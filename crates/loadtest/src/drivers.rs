//! Transport driver abstractions, workload profiles, and scale certification SLO models.
//!
//! Defines the foundational types for certifying the distributed MMO engine at
//! 1,000 to 10,000 concurrent virtual users (CCU) across supported edge transports.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Minimum target CCU supported for scale certification runs.
pub const MIN_CERTIFICATION_CCU: u32 = 1_000;

/// Maximum target CCU supported for scale certification runs.
pub const MAX_CERTIFICATION_CCU: u32 = 10_000;

/// Default 20 Hz simulation tick p99 latency budget in milliseconds.
pub const DEFAULT_TICK_P99_BUDGET_MS: f64 = 50.0;

/// Default maximum acceptable packet drop rate (0.5%).
pub const DEFAULT_MAX_DROP_RATE: f64 = 0.005;

/// Supported client-to-gateway transport protocols for load certification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransportDriver {
    /// Raw length-prefixed `0x4D4D` framing over TCP.
    #[default]
    Tcp,
    /// QUIC datagram/stream transport.
    Quic,
    /// HTTP/3 WebTransport browser-compatible transport.
    WebTransport,
    /// Binary WebSocket fallback transport.
    WebSocket,
}

impl TransportDriver {
    /// Parses a transport driver name (case-insensitive), returning `None` if unrecognized.
    #[must_use]
    pub fn from_str_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "tcp" => Some(Self::Tcp),
            "quic" => Some(Self::Quic),
            "webtransport" | "web_transport" | "web-transport" | "wt" => Some(Self::WebTransport),
            "websocket" | "web_socket" | "web-socket" | "ws" => Some(Self::WebSocket),
            _ => None,
        }
    }

    /// Returns the canonical default gateway port for this transport driver.
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Tcp => 8080,
            Self::WebSocket => 8081,
            Self::Quic | Self::WebTransport => 8443,
        }
    }

    /// Returns the canonical lowercase identifier for this transport driver.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Quic => "quic",
            Self::WebTransport => "webtransport",
            Self::WebSocket => "websocket",
        }
    }
}

impl fmt::Display for TransportDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TransportDriver {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_str_name(s).ok_or_else(|| {
            format!(
                "unsupported transport driver '{s}' (expected tcp, quic, webtransport, or websocket)"
            )
        })
    }
}

/// Canonical stress-test workload profiles for scale certification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadProfile {
    /// High-density Area-of-Interest contention around a shared spatial epicenter.
    #[default]
    Hotspot,
    /// Continuous octree boundary traversal triggering cross-node 2PC handovers.
    CrossNodeMigration,
    /// Mixed ability/action cadence and inventory/trade pressure.
    CombatTrade,
}

impl WorkloadProfile {
    /// Parses a workload profile name (case-insensitive), returning `None` if unrecognized.
    #[must_use]
    pub fn from_str_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "hotspot" => Some(Self::Hotspot),
            "cross_node_migration" | "cross-node-migration" | "migration" => {
                Some(Self::CrossNodeMigration)
            }
            "combat_trade" | "combat-trade" | "combat" => Some(Self::CombatTrade),
            _ => None,
        }
    }

    /// Returns the canonical lowercase identifier for this workload profile.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hotspot => "hotspot",
            Self::CrossNodeMigration => "cross_node_migration",
            Self::CombatTrade => "combat_trade",
        }
    }
}

impl fmt::Display for WorkloadProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WorkloadProfile {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_str_name(s).ok_or_else(|| {
            format!(
                "unsupported workload profile '{s}' (expected hotspot, cross_node_migration, or combat_trade)"
            )
        })
    }
}

/// Configuration and Service Level Objective (SLO) thresholds for scale certification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleCertificationConfig {
    /// Target concurrent virtual users (valid range: `1_000..=10_000`).
    pub target_ccu: u32,
    /// Transport protocol driver used by the bot swarm.
    pub transport: TransportDriver,
    /// Canonical workload profile executed during the certification window.
    pub workload: WorkloadProfile,
    /// Maximum allowed simulation tick p99 latency in milliseconds (default: `50.0` ms).
    pub tick_p99_budget_ms: f64,
    /// Maximum allowed packet drop rate in `[0.0, 1.0]` (default: `0.005`).
    pub max_drop_rate: f64,
    /// Whether delta compression must be active during the certification run.
    pub require_delta_compression: bool,
}

impl Default for ScaleCertificationConfig {
    fn default() -> Self {
        Self {
            target_ccu: MIN_CERTIFICATION_CCU,
            transport: TransportDriver::default(),
            workload: WorkloadProfile::default(),
            tick_p99_budget_ms: DEFAULT_TICK_P99_BUDGET_MS,
            max_drop_rate: DEFAULT_MAX_DROP_RATE,
            require_delta_compression: true,
        }
    }
}

impl ScaleCertificationConfig {
    /// Validates configuration bounds and SLO parameters.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_CERTIFICATION_CCU..=MAX_CERTIFICATION_CCU).contains(&self.target_ccu) {
            return Err(format!(
                "target_ccu {} is out of certification bounds ({}..={})",
                self.target_ccu, MIN_CERTIFICATION_CCU, MAX_CERTIFICATION_CCU
            ));
        }
        if !self.tick_p99_budget_ms.is_finite() || self.tick_p99_budget_ms <= 0.0 {
            return Err(format!(
                "tick_p99_budget_ms ({}) must be finite and greater than 0.0",
                self.tick_p99_budget_ms
            ));
        }
        if !self.max_drop_rate.is_finite() || !(0.0..=1.0).contains(&self.max_drop_rate) {
            return Err(format!(
                "max_drop_rate ({}) must be finite and within 0.0..=1.0",
                self.max_drop_rate
            ));
        }
        Ok(())
    }
}

/// Observed metrics from a scale certification run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleCertificationMetrics {
    /// Peak or sustained concurrent virtual users achieved.
    pub achieved_ccu: u32,
    /// Observed simulation tick p99 latency in milliseconds.
    pub tick_p99_ms: f64,
    /// Total packets transmitted during the measurement window.
    pub packets_sent: u64,
    /// Total packets dropped or lost during the measurement window.
    pub packets_dropped: u64,
    /// Whether wire delta compression was active for the run.
    pub delta_compression_active: bool,
}

impl ScaleCertificationMetrics {
    /// Computes the observed packet drop rate in `[0.0, 1.0]`, returning `0.0` if no packets were sent.
    #[must_use]
    pub fn drop_rate(&self) -> f64 {
        if self.packets_sent == 0 {
            0.0
        } else {
            (self.packets_dropped as f64) / (self.packets_sent as f64)
        }
    }
}

/// Result of evaluating observed certification metrics against SLO thresholds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SloEvaluationResult {
    /// `true` when all configuration invariants and SLO thresholds are satisfied.
    pub passed: bool,
    /// Human-readable descriptions of every violated invariant or SLO threshold.
    pub violations: Vec<String>,
}

/// Evaluates observed scale certification metrics against the target SLO configuration.
#[must_use]
pub fn evaluate_certification_slo(
    config: &ScaleCertificationConfig,
    metrics: &ScaleCertificationMetrics,
) -> SloEvaluationResult {
    let mut violations = Vec::new();

    if let Err(err) = config.validate() {
        violations.push(format!("invalid certification config: {err}"));
    }

    if metrics.achieved_ccu < config.target_ccu {
        violations.push(format!(
            "achieved CCU {} is below target CCU {}",
            metrics.achieved_ccu, config.target_ccu
        ));
    }

    if !metrics.tick_p99_ms.is_finite() || metrics.tick_p99_ms < 0.0 {
        violations.push(format!(
            "tick p99 latency ({}) must be finite and non-negative",
            metrics.tick_p99_ms
        ));
    } else if metrics.tick_p99_ms > config.tick_p99_budget_ms {
        violations.push(format!(
            "tick p99 latency {:.2} ms exceeds budget {:.2} ms",
            metrics.tick_p99_ms, config.tick_p99_budget_ms
        ));
    }

    if metrics.packets_sent == 0 && metrics.packets_dropped > 0 {
        violations.push(format!(
            "packets_dropped ({}) is non-zero while packets_sent is 0",
            metrics.packets_dropped
        ));
    } else {
        let drop_rate = metrics.drop_rate();
        if drop_rate > config.max_drop_rate {
            violations.push(format!(
                "packet drop rate {:.4} ({}/{}) exceeds max allowed {:.4}",
                drop_rate, metrics.packets_dropped, metrics.packets_sent, config.max_drop_rate
            ));
        }
    }

    if config.require_delta_compression && !metrics.delta_compression_active {
        violations.push(
            "delta compression is required by certification policy but was inactive".to_string(),
        );
    }

    SloEvaluationResult {
        passed: violations.is_empty(),
        violations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_driver_from_str_name_and_default_port() {
        assert_eq!(
            TransportDriver::from_str_name("tcp"),
            Some(TransportDriver::Tcp)
        );
        assert_eq!(
            TransportDriver::from_str_name("QUIC"),
            Some(TransportDriver::Quic)
        );
        assert_eq!(
            TransportDriver::from_str_name("  WebTransport "),
            Some(TransportDriver::WebTransport)
        );
        assert_eq!(
            TransportDriver::from_str_name("wt"),
            Some(TransportDriver::WebTransport)
        );
        assert_eq!(
            TransportDriver::from_str_name("web-socket"),
            Some(TransportDriver::WebSocket)
        );
        assert_eq!(
            TransportDriver::from_str_name("ws"),
            Some(TransportDriver::WebSocket)
        );
        assert_eq!(TransportDriver::from_str_name("udp"), None);

        assert_eq!(TransportDriver::Tcp.default_port(), 8080);
        assert_eq!(TransportDriver::WebSocket.default_port(), 8081);
        assert_eq!(TransportDriver::Quic.default_port(), 8443);
        assert_eq!(TransportDriver::WebTransport.default_port(), 8443);
    }

    #[test]
    fn workload_profile_parsing_and_display() {
        assert_eq!(
            WorkloadProfile::from_str_name("hotspot"),
            Some(WorkloadProfile::Hotspot)
        );
        assert_eq!(
            WorkloadProfile::from_str_name("Cross-Node-Migration"),
            Some(WorkloadProfile::CrossNodeMigration)
        );
        assert_eq!(
            WorkloadProfile::from_str_name("combat_trade"),
            Some(WorkloadProfile::CombatTrade)
        );
        assert_eq!(WorkloadProfile::from_str_name("idle"), None);

        assert_eq!(
            WorkloadProfile::CrossNodeMigration.to_string(),
            "cross_node_migration"
        );
    }

    #[test]
    fn config_validation_enforces_ccu_and_slo_bounds() {
        let valid_min = ScaleCertificationConfig::default();
        assert!(valid_min.validate().is_ok());

        let valid_max = ScaleCertificationConfig {
            target_ccu: MAX_CERTIFICATION_CCU,
            transport: TransportDriver::WebTransport,
            workload: WorkloadProfile::CrossNodeMigration,
            ..ScaleCertificationConfig::default()
        };
        assert!(valid_max.validate().is_ok());

        let too_low = ScaleCertificationConfig {
            target_ccu: 999,
            ..ScaleCertificationConfig::default()
        };
        assert!(too_low.validate().is_err());

        let too_high = ScaleCertificationConfig {
            target_ccu: 10_001,
            ..ScaleCertificationConfig::default()
        };
        assert!(too_high.validate().is_err());

        let bad_budget = ScaleCertificationConfig {
            tick_p99_budget_ms: 0.0,
            ..ScaleCertificationConfig::default()
        };
        assert!(bad_budget.validate().is_err());

        let bad_drop_rate = ScaleCertificationConfig {
            max_drop_rate: 1.5,
            ..ScaleCertificationConfig::default()
        };
        assert!(bad_drop_rate.validate().is_err());
    }

    #[test]
    fn evaluate_slo_passes_when_all_thresholds_met() {
        let config = ScaleCertificationConfig {
            target_ccu: 5_000,
            transport: TransportDriver::Quic,
            workload: WorkloadProfile::CombatTrade,
            tick_p99_budget_ms: 50.0,
            max_drop_rate: 0.005,
            require_delta_compression: true,
        };
        let metrics = ScaleCertificationMetrics {
            achieved_ccu: 5_000,
            tick_p99_ms: 42.5,
            packets_sent: 100_000,
            packets_dropped: 250,
            delta_compression_active: true,
        };

        let result = evaluate_certification_slo(&config, &metrics);
        assert!(result.passed);
        assert!(result.violations.is_empty());
    }

    #[test]
    fn evaluate_slo_reports_all_violations() {
        let config = ScaleCertificationConfig {
            target_ccu: 10_000,
            transport: TransportDriver::WebTransport,
            workload: WorkloadProfile::Hotspot,
            tick_p99_budget_ms: 50.0,
            max_drop_rate: 0.005,
            require_delta_compression: true,
        };
        let metrics = ScaleCertificationMetrics {
            achieved_ccu: 8_200,
            tick_p99_ms: 63.4,
            packets_sent: 10_000,
            packets_dropped: 200,
            delta_compression_active: false,
        };

        let result = evaluate_certification_slo(&config, &metrics);
        assert!(!result.passed);
        assert_eq!(result.violations.len(), 4);
        assert!(result.violations[0].contains("achieved CCU 8200"));
        assert!(result.violations[1].contains("tick p99 latency 63.40 ms"));
        assert!(result.violations[2].contains("packet drop rate 0.0200"));
        assert!(result.violations[3].contains("delta compression"));
    }

    #[test]
    fn evaluate_slo_allows_disabled_delta_compression_when_not_required() {
        let config = ScaleCertificationConfig {
            require_delta_compression: false,
            ..ScaleCertificationConfig::default()
        };
        let metrics = ScaleCertificationMetrics {
            achieved_ccu: 1_000,
            tick_p99_ms: 50.0,
            packets_sent: 0,
            packets_dropped: 0,
            delta_compression_active: false,
        };

        let result = evaluate_certification_slo(&config, &metrics);
        assert!(result.passed);
        assert!(result.violations.is_empty());
    }
}
