---
issue: "#281"
---
# Proposal: Edge Rate Limiting, Anti-Cheat Anomaly Scoring & Dynamic Instancing (#281)

**Metadata:** `issue: #281`

## Context & Motivation
Production competitive MMOs require defense-in-depth at the edge gateway before packets reach authoritative simulation nodes:
1. **Packet-Flood Protection**: Unbounded client packet rates can saturate gateway-to-node backhaul channels and simulation tick loops. `mmo-gateway` currently rate-limits handover tickets (`HandoverRateLimiter`) but lacks per-session, per-opcode ingress rate limiting.
2. **Behavioral Anti-Cheat Telemetry**: Movement and packet-rate anomalies (speed hacks, teleport jumps, packet floods) should be scored at the edge with time-decaying heuristics and shadow-flagging telemetry so suspicious sessions can be audited or throttled without false-positive disconnects from transient network jitter.
3. **Dynamic Instancing & Matchmaking E2E**: Existing instance primitives in `crates/director/src/instance.rs`, `crates/node/src/instance.rs`, and `crates/gateway/src/handover.rs` need end-to-end wiring for party-aware routing and graceful instance drain.

## Scope
1. **Per-Session, Per-Opcode Token-Bucket Rate Limiter (`crates/gateway/src/rate_limit.rs`)**:
   - Configurable `BucketConfig` (burst capacity and refill rate per second) with a default bucket and per-`Opcode` overrides.
   - Lock-free `DashMap`-backed `TokenBucketLimiter` keyed by `(session_id, Opcode)` with deterministic `Instant`-based evaluation, session cleanup, and idle pruning.
2. **Anti-Cheat Anomaly Scoring & Shadow-Flagging (`crates/gateway/src/rate_limit.rs`)**:
   - `AnomalySignal` (`SpeedExcess`, `TeleportJump`, `PacketFlood`, `Custom`) and `AnomalyScorer` with configurable weights, time-based linear decay, and shadow-flagging threshold with hysteresis.
   - Movement evaluation helper for kinematic anomaly detection without hardcoding genre-specific physics.
3. **Dynamic Instancing E2E Wiring (Follow-up Phase)**:
   - Integrate `TokenBucketLimiter` and `AnomalyScorer` into `GatewayServer` packet dispatch.
   - Wire `crates/director/src/instance.rs`, `crates/node/src/instance.rs`, and `crates/gateway/src/handover.rs` for party-aware instance routing and graceful drain.

## Non-Goals
- Hardcoding game-specific movement abilities, combat cooldowns, or genre rules in `mmo-gateway` (all thresholds are caller-configured and genre-agnostic).
- Immediate hard-banning from edge heuristics alone (edge scoring emits shadow-flagging telemetry; enforcement policies remain configurable).
