---
issue: "#278"
---
# Proposal: 10k CCU Scale Certification & Transport Drivers Foundation (#278)

**Metadata:** `issue: #278`

## Context & Motivation
The `mmo-loadtest` crate (`crates/loadtest`) currently simulates TCP bot swarms with basic movement, scenario manifests, and RTT/throughput telemetry (`MetricsSnapshot`). To certify the distributed MMO engine at flagship launch scale (1,000 to 10,000 concurrent virtual users), `mmo-loadtest` needs formal transport driver abstractions (`Tcp`, `Quic`, `WebTransport`, `WebSocket`), deterministic workload profiles (`Hotspot`, `CrossNodeMigration`, `CombatTrade`), and a strict Service Level Objective (SLO) evaluator enforcing tick p99 latency budgets, packet drop rates, and delta compression compliance.

> **CEO Escalation Gate 3**: Final flagship launch CCU certification targets (e.g., 5,000 vs. 10,000 CCU per cluster, regional hardware sizing, and production SLA thresholds) require sign-off at **CEO Escalation Gate 3** prior to executing full-cluster cloud certification runs.

## Scope
1. **OpenSpec Change (`openspec/changes/loadtest-10k-ccu-certification/`)**:
   - Define the `scale-certification` capability specification, architecture design, and implementation tasks for 1k–10k CCU load certification.
2. **Transport Driver & Certification SLO Models (`crates/loadtest/src/drivers.rs`)**:
   - `TransportDriver` (`Tcp`, `Quic`, `WebTransport`, `WebSocket`) with `from_str_name` parsing and `default_port` mapping.
   - `WorkloadProfile` (`Hotspot`, `CrossNodeMigration`, `CombatTrade`) representing canonical stress-test traffic patterns.
   - `ScaleCertificationConfig` encapsulating target CCU (validated in `1_000..=10_000`), tick p99 budget (`50.0` ms default), maximum allowed packet drop rate, and delta compression enablement.
   - `ScaleCertificationMetrics`, `SloEvaluationResult`, and `evaluate_certification_slo` returning pass/fail status alongside detailed, human-readable violation reasons, backed by comprehensive unit tests.
3. **Crate Integration (`crates/loadtest/src/lib.rs`)**:
   - Expose `pub mod drivers;` without disrupting existing `mmo-loadtest` runner or integration tests.

## Non-Goals
- Full live QUIC/WebTransport/WebSocket socket implementations inside `mmo-loadtest` (deferred to follow-up Epic #278 tasks after foundation models land).
- Modifying core server crates (`mmo-core`, `mmo-node`, `mmo-schema`, `mmo-storage`, `mmo-gateway`, `mmo-director`).
- Running live 10k CCU cloud cluster soak tests (gated by CEO Escalation Gate 3).
