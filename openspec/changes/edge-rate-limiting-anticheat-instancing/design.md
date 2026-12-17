# Design: Edge Rate Limiting, Anti-Cheat Anomaly Scoring & Dynamic Instancing

## Architecture
The edge hardening layer sits in `mmo-gateway` (`crates/gateway/src/rate_limit.rs`) ahead of backhaul packet forwarding:

```
  [ Client Session (QUIC / WebTransport / WS) ]
                      │
                      ▼
        [ TokenBucketLimiter ]  ──(exhausted)──▶ Drop + AnomalySignal::PacketFlood
                      │ (allowed)
                      ▼
          [ AnomalyScorer ]     ──(score >= threshold)──▶ Shadow-Flag Telemetry
                      │
                      ▼
       [ SessionRouter / Handover ] ──▶ Simulation Node / Dynamic Instance
```

### 1. Per-Session, Per-Opcode Token Bucket (`TokenBucketLimiter`)
- **Keying**: `DashMap<(u64, Opcode), TokenBucketState>` isolates each `(session_id, Opcode)` pair without coarse-grained locks across sessions or opcodes.
- **Configuration**: `RateLimitConfig` defines a `default_bucket: BucketConfig` plus `per_opcode: HashMap<Opcode, BucketConfig>` overrides (e.g., high burst/rate for `Opcode::Movement`, stricter limits for `Opcode::Interaction` or `Opcode::MarketBuyRequest`).
- **Deterministic Time**: `check_and_consume_at(session_id, opcode, now: Instant)` computes elapsed refill continuously as `elapsed.as_secs_f64() * refill_rate_per_sec`, clamped to `capacity`. `check_and_consume` delegates with `Instant::now()`.
- **Lifecycle**: `remove_session(session_id)` and `prune_idle_at(now, max_idle)` bound memory growth as sessions disconnect.

### 2. Behavioral Anomaly Scoring (`AnomalyScorer`)
- **Genre-Agnostic Signals**: `AnomalySignal` represents generalized kinematic and traffic anomalies:
  - `SpeedExcess { observed_speed: f32, max_speed: f32 }`
  - `TeleportJump { distance: f32, max_step_distance: f32 }`
  - `PacketFlood { opcode: Opcode, dropped_count: u64 }`
  - `Custom { kind: &'static str, severity: f32 }`
- **Decay & Hysteresis**: Scores decay linearly at `decay_per_sec` between observations. Crossing `shadow_flag_threshold` sets `shadow_flagged = true`; the flag clears once the decayed score drops below `shadow_flag_threshold * 0.5` (hysteresis prevents rapid flag flapping).
- **Non-Blocking Hot Path**: All state updates use `DashMap` entry mutation with no `.await` points or blocking I/O.

### 3. Dynamic Instancing E2E (Follow-up Phase)
- Party-aware instance allocation in `mmo-director` will reserve slots atomically before issuing `HandoverTicket`s via `mmo-gateway`, and `mmo-node` will drain instances gracefully by rejecting new entries while migrating active entities.
