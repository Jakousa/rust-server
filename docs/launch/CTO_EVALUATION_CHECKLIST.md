# CTO Technical Evaluation Checklist: "Can This Run Our MMO?"

This checklist is designed for CTOs, Principal Engineers, and Technical Directors evaluating the **Distributed Rust MMO Server Platform** for production virtual worlds. Every item maps directly to implemented crates, source files, and automated verification suites in this repository.

---

## 1. Strict Server Authority & Anti-Cheat

| Evaluation Criterion | Engine Implementation | Verification Reference |
| :--- | :--- | :--- |
| **Authoritative Fixed-Step Loop** | `TickSimulation` runs a 20 Hz fixed-step simulation loop using server monotonic clocks rather than client-reported timestamps. | [`crates/node/src/sim.rs`](../../crates/node/src/sim.rs) |
| **Kinematic Anti-Cheat** | Server validates movement intentions against `MotionMode` bounds (`DiscreteGround` for 2D/3D grounded worlds, `Newtonian6DoF` for zero-G flight), jitter-tolerant $\Delta t$, and `CollisionWorld` geometry—triggering authoritative snapbacks on invalid steps. | [`crates/node/src/kinematics.rs`](../../crates/node/src/kinematics.rs), [`crates/core/src/collision.rs`](../../crates/core/src/collision.rs) |
| **Sequence Continuity & Replay Protection** | Enforces RFC 1982 sequence continuity on inbound movement/input packets and rejects stale or out-of-order frames. | [`crates/node/src/kinematics.rs`](../../crates/node/src/kinematics.rs), [`crates/schema/`](../../crates/schema/) |
| **Authoritative Action Timings** | `TimedAction` state machines manage cast bars, harvesting, reloads, and warp spools server-side with configurable interruption flags (displacement, damage, stun). | [`crates/core/src/action.rs`](../../crates/core/src/action.rs) |
| **Memory & Thread Safety** | Core crates enforce `#![forbid(unsafe_code)]` with an automated Miri CI gate and non-blocking hot paths (no blocking I/O or mutex locks held across `.await`). | [`Cargo.toml`](../../Cargo.toml), [`.github/PULL_REQUEST_TEMPLATE.md`](../../.github/PULL_REQUEST_TEMPLATE.md) |

---

## 2. 3D Octree Spatial Scale & Interest Management

| Evaluation Criterion | Engine Implementation | Verification Reference |
| :--- | :--- | :--- |
| **Elastic 3D Spatial Partitioning** | Worlds are partitioned dynamically via a Sparse 3D `Octree` coordinated by `shardspan-director`. Exceeding node entity thresholds triggers topology splits (`mmo_director_topology_epoch`). | [`crates/core/src/octree.rs`](../../crates/core/src/octree.rs), [`crates/director/src/coordinator.rs`](../../crates/director/src/coordinator.rs) |
| **Area of Interest (AoI) & Delta Compression** | `ObserverConfig` and AoI tracking filter entity updates per observer. Baseline-acknowledged delta compression (`EntityDeltaBatch`, `0x0009`) paired with LEB128 varints and fixed-point quantization ($1/128\text{m}$ position, 8-bit yaw/pitch, 16-bit velocity) achieves **88.05% bandwidth egress reduction** under dense 1,000-entity clusters. | [`crates/node/src/aoi.rs`](../../crates/node/src/aoi.rs), [`crates/schema/src/bitpack.rs`](../../crates/schema/src/bitpack.rs), [`crates/schema/src/quantize.rs`](../../crates/schema/src/quantize.rs) |
| **Cross-Partition Interactions** | Entities can target and interact with replicated boundary ghosts across node boundaries. `ability_dispatcher` applies speculative cooldowns, re-validates ranges on the authoritative target node ($1.2\times$ kinematic tolerance), and runs non-blocking resource compensation if a target node times out. | [`crates/node/src/ability_dispatcher.rs`](../../crates/node/src/ability_dispatcher.rs) |
| **Autonomous Failover** | `shardspan-director` detects dead simulation nodes (`3.5s` window) and reassigns orphan partitions without manual intervention. | [`crates/director/src/coordinator.rs`](../../crates/director/src/coordinator.rs), [`scripts/chaos.sh`](../../scripts/chaos.sh) |

> [!NOTE]
> **Observed Cloud Soak Metric**: In live `k3s` testing (`docs/CLOUD_POC_DEPLOYMENT.md`), `ObserverConfig::default().enable_delta_compression` is `false` on default `shardspan-village-node` builds, causing uncompressed `EntityState` (`0x0005`) broadcasts to saturate a single node at 120 co-located bots (`55.52 ms` max tick). Enabling `enable_delta_compression = true` (as verified in `crates/loadtest/tests/cloud_soak_validation.rs`) unlocks `EntityDeltaBatch` (`0x0009`) compression and node handover tracking.

---

## 3. Persistence, 2PC Live Migration & Economy Integrity

| Evaluation Criterion | Engine Implementation | Verification Reference |
| :--- | :--- | :--- |
| **Zero-Duplication Live Entity Migration** | Crossing an octree partition boundary invokes `execute_batch_entity_migration` / `execute_batch_entity_migration_pooled` (Two-Phase Migration Protocol): freezes local input, transfers authoritative state, and invalidates Edge Gateway routes without disconnecting the client. | [`crates/node/src/network/migration.rs`](../../crates/node/src/network/migration.rs), [`crates/gateway/src/router.rs`](../../crates/gateway/src/router.rs) |
| **Dual-Engine SQL Persistence** | `shardspan-storage` supports both production **PostgreSQL** and hermetic **SQLite** (`sqlite::memory:` for fast deterministic tests) behind unified repository traits. | [`crates/storage/src/db.rs`](../../crates/storage/src/db.rs), [`crates/storage/src/repository.rs`](../../crates/storage/src/repository.rs) |
| **Non-Blocking Write-Behind Snapshots** | `WriteBehindSnapshotter` coalesces dirty entity state asynchronously off the 20 Hz simulation tick loop. Live cloud soak runs drained with `0` dirty queue backlog and ~`4.1–4.4 ms` p50 flush latency. | [`crates/node/src/snapshotter.rs`](../../crates/node/src/snapshotter.rs), [`docs/CLOUD_POC_DEPLOYMENT.md`](../CLOUD_POC_DEPLOYMENT.md) |
| **ACID Trading & 2PC Container Transfers** | Player-to-player trades, marketplace escrow, and cross-container item transfers use deadlock-free ACID transactions and Two-Phase Commit coordinators (`EscrowCoordinator`, `transaction_coord`). | [`crates/storage/src/escrow_coord.rs`](../../crates/storage/src/escrow_coord.rs), [`crates/storage/src/transaction_coord.rs`](../../crates/storage/src/transaction_coord.rs), [`crates/storage/src/container_repo.rs`](../../crates/storage/src/container_repo.rs) |

---

## 4. Edge Transport: HTTP/3 WebTransport, `:8443` WSS Fallback & Native Ingress

| Evaluation Criterion | Engine Implementation | Verification Reference |
| :--- | :--- | :--- |
| **Browser-Native HTTP/3 WebTransport** | `shardspan-gateway` exposes an HTTP/3 WebTransport listener on `:4433/udp` with self-signed certificate fingerprint pinning via `/cert-hash` (`:9091/tcp` admin / ingress). | [`crates/gateway/src/webtransport.rs`](../../crates/gateway/src/webtransport.rs), [`crates/gateway/src/main.rs`](../../crates/gateway/src/main.rs) |
| **Automatic `:8443` WebSocket / WSS Fallback** | When UDP/HTTP/3 is blocked by corporate firewalls or restricted networks, the browser client automatically falls back to `ws://` / `wss://` on `:8443/tcp` using the identical `0x4D4D` binary framing. | [`crates/gateway/src/websocket.rs`](../../crates/gateway/src/websocket.rs), [`k8s/base/gateway.yaml`](../../k8s/base/gateway.yaml) |
| **Native QUIC & Framed TCP** | Native game clients and bot swarms connect via TLS 1.3 QUIC UDP or framed TCP (`:8080/tcp`) through lock-free `DashMap` session routing and decoupled datagram/stream egress sinks. | [`crates/gateway/src/quic.rs`](../../crates/gateway/src/quic.rs), [`crates/gateway/src/router.rs`](../../crates/gateway/src/router.rs) |
| **Zero-Duplication Wire Protocol** | All `0x4D4D` packet opcodes (`0x0001`..`0x001A`), LEB128 varints, and quantizers live exclusively in `shardspan-schema` and are compiled directly to WebAssembly for the browser (`shardspan-client-wasm`). | [`crates/schema/`](../../crates/schema/), [`crates/client-wasm/`](../../crates/client-wasm/), [`docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md`](../WIRE_PROTOCOL_AND_CLIENT_SDK.md) |

---

## 5. Zero-Pollution Architecture & Extensibility

| Evaluation Criterion | Engine Implementation | Verification Reference |
| :--- | :--- | :--- |
| **Genre-Agnostic Core** | `shardspan-core`, `shardspan-node`, `shardspan-director`, `shardspan-gateway`, `shardspan-storage`, and `shardspan-schema` contain zero genre-specific rules (no hardcoded RPG classes, voxel arrays, or space physics). | [`AGENTS.md`](../../AGENTS.md), [`scripts/check-architecture-boundaries.py`](../../scripts/check-architecture-boundaries.py) |
| **Decoupled `GameplayPlugin` Trait** | Game mechanics implement `GameplayPlugin` with modular `module_id` packet routing, typed event queues, and `AttributeRegistry` aliases. | [`crates/core/src/plugin.rs`](../../crates/core/src/plugin.rs), [`crates/gameplay/`](../../crates/gameplay/) |
| **Strict Leaf Browser Packages** | `crates/client-wasm` and `web/` are isolated leaf packages; server crates never depend on `shardspan-client-wasm` or browser bindings. | [`scripts/check-architecture-boundaries.py`](../../scripts/check-architecture-boundaries.py), [`web/`](../../web/) |
| **Sandboxed Hot-Reloadable Scripting** | Fuel-metered Wasmtime scripting runtime supports dynamic module loading and hot-reload without server restarts. | [`crates/gameplay/src/scripting/`](../../crates/gameplay/src/scripting/) |
| **Dual-Game Proof** | Two completely different playable MMOs (`shardspan-village-node` and `shardspan-asteroid-node`) deploy side-by-side on the exact same core crates and shared `InventoryPlugin` / `TradePlugin`. | [`crates/gameplay/src/bin/`](../../crates/gameplay/src/bin/), [`k8s/overlays/`](../../k8s/overlays/) |

---

## 6. Hands-On Verification Commands

Run these commands locally to validate every claim in this checklist:

```bash
# 1. Architecture boundary lints, formatting, clippy (-D warnings), and full workspace tests
./.agents/skills/quality-gates/scripts/check.sh

# 2. Deterministic multi-node split, batch migration, gateway failover & write-behind persistence suite
cargo test -p shardspan-loadtest --test cloud_soak_validation

# 3. Single-command local cluster (Director + Village Node + Asteroid Node / Web Inspector)
./scripts/dev-local.sh both

# 4. Local k3d Kubernetes cluster with 1,000-bot loadtest & chaos failover
./scripts/cluster.sh all
./scripts/cluster.sh loadtest 1000 10 hotspot
./scripts/cluster.sh chaos
```
