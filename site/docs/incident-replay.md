# Deterministic Incident Replay

Debugging cross-node race conditions, anti-cheat false positives, or economy exploits in production is difficult without deterministic reproduction. `shardspan-node` provides event-sourced 20 Hz tick recording and a headless `shardspan-replay` CLI binary to reproduce recorded windows tick-by-tick and verify canonical state-hash parity.

---

## 1. Architecture Overview

Every `TickSimulation::step` executes on a deterministic 20 Hz (`50 ms`) fixed-step loop. When a `TickRecorder` is attached via `TickSimulation::set_tick_recorder`, the simulation captures a `TickRecord` at the end of each tick:

- **`tick`**: Monotonic 64-bit tick counter.
- **`dt_sec`**: Fixed step delta (`0.05` s at 20 Hz).
- **`rng_seed`**: Deterministic simulation seed for the tick.
- **`client_inputs`**: Ordered `RecordedClientInput` entries drained from the ingress channel (storing `session_id`, `entity_guid`, `session_epoch`, and wire-encoded `ClientPacket` bytes).
- **`boundary_events`**: Cross-node and external boundary events (`ClientAck`, `AbilityCompensation`, `ContainerTransfer`, `EntitySpawned`, `EntityDespawned`, `Custom`).
- **`state_hash`**: SipHash-free 64-bit FNV-1a canonical digest computed by `compute_simulation_state_hash` over the tick counter and sorted active entities (GUID, position, velocity, rotation, state flags, and `"health"` attribute).

When `tick_recorder` is `None`, `TickSimulation::step` performs zero extra heap allocations and skips state-hash computation.

---

## 2. Recording Modes

### Rolling In-Memory Ring Buffer (`RollingRingRecorder`)

Retains the most recent `N` ticks in a bounded `VecDeque<TickRecord>` with constant-time eviction. Useful for always-on production flight recording that can be flushed to disk on panic, anomaly detection, or admin trigger:

```rust
use shardspan_core::BoundingBox3D;
use shardspan_node::{RollingRingRecorder, TickSimulation};

let bounds = BoundingBox3D::new((-1000.0, -1000.0, -1000.0), (1000.0, 1000.0, 1000.0));
let mut sim = TickSimulation::new(1, bounds);

let recorder = RollingRingRecorder::new(1200); // last 60 seconds at 20 Hz
sim.set_tick_recorder(Some(Box::new(recorder)));
```

### Durable JSONL File Sink (`FileTickSink`)

Streams one compact JSON `TickRecord` per line to disk for incident capture or soak-test auditing:

```rust
use shardspan_core::BoundingBox3D;
use shardspan_node::{FileTickSink, TickSimulation};

let bounds = BoundingBox3D::new((-1000.0, -1000.0, -1000.0), (1000.0, 1000.0, 1000.0));
let mut sim = TickSimulation::new(1, bounds);

let sink = FileTickSink::create("incident-node1.jsonl")?;
sim.set_tick_recorder(Some(Box::new(sink)));
```

---

## 3. Headless Replay with `shardspan-replay`

Use the `shardspan-replay` binary in `crates/node` to replay any recorded JSONL window locally and assert bit-exact `state_hash` determinism:

```bash
cargo run --package shardspan-node --bin shardspan-replay -- incident-node1.jsonl \
  --node-id 1 \
  --bounds -1000,-1000,-1000,1000,1000,1000 \
  --verbose
```

On success, `shardspan-replay` prints:

```text
REPLAY OK: replayed 120 ticks (1..=120), final_state_hash=0x...
```

If any tick diverges from its recorded `state_hash` (e.g., due to non-deterministic logic, floating-point drift, or a tampered log), `shardspan-replay` aborts immediately with a diagnostic showing the exact tick, expected hash, and actual hash, and exits with a non-zero status code.

---

## 4. Incident Triage Workflow

1. **Capture**: Export the `RollingRingRecorder` buffer (`write_jsonl`) or collect the `FileTickSink` JSONL artifact from the affected node.
2. **Verify locally**: Run `shardspan-replay <artifact.jsonl> --verbose` to confirm deterministic reproduction.
3. **Add regression test**: Minimize the JSONL window or encode the reproducing `ClientPacket` + `BoundaryEvent` sequence into a `ReplayEngine` unit test in `crates/node/src/replay.rs`.
4. **Fix & re-verify**: Apply the engine fix and run `cargo test --package shardspan-node` to ensure the regression test passes and state hashes remain deterministic.
