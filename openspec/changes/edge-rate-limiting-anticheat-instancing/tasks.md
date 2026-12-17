## 1. OpenSpec & Architecture
- [x] 1.1 Scaffold `openspec/changes/edge-rate-limiting-anticheat-instancing` and author `proposal.md` (`issue: "#281"`), `design.md`, `specs/edge-hardening/spec.md`, and `tasks.md`.

## 2. Gateway Rate Limiting & Anomaly Scoring Foundation
- [x] 2.1 Implement `crates/gateway/src/rate_limit.rs` with per-session, per-opcode `TokenBucketLimiter` (configurable capacity, refill rate, default bucket, session cleanup, and idle pruning).
- [x] 2.2 Implement `AnomalyScorer` and `AnomalySignal` (`SpeedExcess`, `TeleportJump`, `PacketFlood`, `Custom`) with configurable weights, linear time decay, shadow-flagging threshold, and `evaluate_movement` helper.
- [x] 2.3 Export `pub mod rate_limit;` in `crates/gateway/src/lib.rs` preserving `#![forbid(unsafe_code)]`.
- [x] 2.4 Add unit tests covering token exhaustion, refill, per-opcode isolation, per-session isolation, anomaly shadow-flagging, and decay recovery.

## 3. E2E Gateway & Dynamic Instancing Integration (Follow-up)
- [ ] 3.1 Wire `TokenBucketLimiter` and `AnomalyScorer` into `GatewayServer` packet dispatch with telemetry metrics.
- [ ] 3.2 Wire dynamic instance primitives (`crates/director/src/instance.rs`, `crates/node/src/instance.rs`, `crates/gateway/src/handover.rs`) E2E with party-aware routing and graceful instance drain.
