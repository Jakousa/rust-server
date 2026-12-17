## ADDED Requirements

### Requirement: Per-Session Per-Opcode Token-Bucket Rate Limiting
`mmo-gateway` SHALL provide a `TokenBucketLimiter` that enforces configurable burst capacity and per-second refill rates independently for each `(session_id, Opcode)` pair, falling back to a default `BucketConfig` for opcodes without an explicit override.

#### Scenario: Token exhaustion and refill
- **WHEN** a session consumes all tokens in its bucket for an opcode
- **THEN** subsequent `check_and_consume_at` calls at the same `Instant` are rejected
- **AND** after sufficient elapsed time has passed to refill at least one token, `check_and_consume_at` succeeds again

#### Scenario: Per-opcode and per-session isolation
- **WHEN** session `1` exhausts its bucket for `Opcode::Movement`
- **THEN** session `1` is still permitted to send `Opcode::Interaction`
- **AND** session `2` is still permitted to send `Opcode::Movement`

### Requirement: Anti-Cheat Anomaly Scoring and Shadow-Flagging
`mmo-gateway` SHALL provide an `AnomalyScorer` that accumulates weighted `AnomalySignal` events (`SpeedExcess`, `TeleportJump`, `PacketFlood`, `Custom`) per session, applies time-based linear score decay, and sets a shadow-flagged state when the session score reaches `shadow_flag_threshold`.

#### Scenario: Shadow-flagging on repeated anomalies and recovery via decay
- **WHEN** a session accumulates `AnomalySignal` events whose total score reaches or exceeds `shadow_flag_threshold`
- **THEN** `is_shadow_flagged_at` returns `true` for that session
- **AND** when sufficient time elapses without new anomalies for the decayed score to fall below the recovery threshold, `is_shadow_flagged_at` returns `false`

#### Scenario: Kinematic movement anomaly evaluation
- **WHEN** `evaluate_movement_at` observes a step exceeding `max_teleport_dist` or exceeding `max_speed` over `dt_secs`
- **THEN** `AnomalyScorer` records the corresponding `TeleportJump` or `SpeedExcess` signal and increases the session's anomaly score

### Requirement: Safe Rust and Genre-Agnostic Core Invariants
`crates/gateway/src/rate_limit.rs` SHALL contain zero `unsafe` code (enforced by `#![forbid(unsafe_code)]` in `crates/gateway/src/lib.rs`) and SHALL remain strictly genre-agnostic.

#### Scenario: Architecture and lint invariants hold
- **WHEN** `cargo clippy --package mmo-gateway --all-targets -- -D warnings` and `python3 scripts/check-architecture-boundaries.py` run
- **THEN** both checks exit with status `0`
