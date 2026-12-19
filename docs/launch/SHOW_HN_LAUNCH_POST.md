# Building a Genre-Agnostic Distributed MMO Engine in Rust: HTTP/3 WebTransport, 3D Octree Migration & Two Playable Games

> [!NOTE]
> **Draft Status — Escalation Gate 1**: Review and replace `[CEO REVIEW: ...]` placeholders with final brand naming, custom domain, and live demo URLs before publishing to Show HN, r/rust, or the Rust GameDev Newsletter.

**Title**: Show HN: Shardspan – Genre-agnostic distributed MMO engine in Rust (HTTP/3 WebTransport, 3D Octree migration, 2 playable games)

**Website & Docs**: `https://shardspan.com`  
**Live Demo**: `[CEO REVIEW: live cluster URL — e.g. https://play.shardspan.com/?game=village and ?game=asteroid]`  
**Source**: `https://github.com/Jakousa/shardspan` (MIT Licensed)

---

Hi HN!

We built an open-source, server-authoritative distributed MMO engine in Rust (`shardspan-core`, `shardspan-node`, `shardspan-director`, `shardspan-gateway`, `shardspan-storage`, `shardspan-schema`) and proved its core isn't coupled to any single game by shipping **two completely different playable MMOs** on the exact same cluster binaries and economy plugins:

1. **Medieval Village & Barter RPG** (`shardspan-village-node`): A grounded 2D/3D village vertical slice with patrolling NPCs, artisan barter, and atomic two-player trading.
2. **6DoF Voxel Asteroid Miners** (`shardspan-asteroid-node`): A zero-G 3D space mining & PvP dogfight game with `Newtonian6DoF` thrusters, destructible `16×16×16` volumetric voxel asteroids, cargo-loot ship visuals, and Orbital Station vault banking.

Both run in any modern browser with zero install—and you can switch between them in the same Three.js + Rust/WASM client (`web/` + `crates/client-wasm`).

---

## Why "Genre-Agnostic" Matters in MMO Infrastructure

Most open-source MMO servers hardcode fantasy RPG assumptions (mana pools, 2D tile maps, fixed combat formulas) deep into their networking and persistence layers. If you want to build a space sim, a voxel survival sandbox, or a social metaverse, you end up ripping out half the engine.

Our hard invariant (enforced in CI via `scripts/check-architecture-boundaries.py`) is **zero game-specific assumptions in core**:

- **Core crates** (`crates/core`, `crates/node`, `crates/director`, `crates/gateway`, `crates/storage`, `crates/schema`) only know about 64-bit generational GUIDs, dynamic ECS `ComponentStore`s, Sparse 3D `Octree`s, `CollisionWorld` raycasts/AABBs, cancellable `TimedAction` state machines, and `AttributeRegistry` scalar curves.
- **Game mechanics** live strictly in [`GameplayPlugin`](../../crates/core/src/plugin.rs) implementations (`crates/gameplay/`) and optional extension crates (`crates/plugins/voxel/`).
- **Browser/WASM bindings** (`crates/client-wasm`, `web/`) are strict leaf packages—the server never depends on client/WASM crates.

Both `shardspan-village-node` and `shardspan-asteroid-node` share the exact same `InventoryPlugin` (`0x01`) and `TradePlugin`, while swapping `MotionMode::DiscreteGround` for `MotionMode::Newtonian6DoF` and composing `VillagePlugin` (`0x02`) vs. `VoxelTerrainPlugin` (`0x00A0`) + `AsteroidMiningPlugin` (`0x03`).

---

## Five Hard Distributed Systems Problems We Solved

### 1. Elastic 3D Octree Partitioning & Zero-Duplication Live Migration
Worlds are partitioned in 3D space via a Sparse `Octree` (`crates/core/src/octree.rs`) coordinated by `shardspan-director` (`crates/director/src/coordinator.rs`). When a region gets crowded, the Director splits the octree (`mmo_director_topology_epoch`) and assigns partitions to `shardspan-node` replicas.

When an entity crosses a partition boundary, `execute_batch_entity_migration` (`crates/node/src/network/migration.rs`) runs a Two-Phase Migration Protocol:
- Freezes local input during transit,
- Transfers authoritative ECS state to the destination node,
- Dynamically invalidates Edge Gateway routes (`crates/gateway/src/router.rs`) without dropping the player's connection.

If a simulation node dies, `shardspan-director` detects the failure within `3.5s` and autonomously reassigns orphan partitions (`scripts/chaos.sh`).

### 2. Strict 20 Hz Server Authority & Cross-Partition Targeting
Clients send movement intentions; `TickSimulation` (`crates/node/src/sim.rs`) computes ground truth on a 20 Hz fixed-step loop using server monotonic clocks, RFC 1982 sequence continuity, and `CollisionWorld` / `MotionMode` kinematic validation (`crates/node/src/kinematics.rs`).

Entities can also target replicated boundary ghosts across node partitions: `ability_dispatcher.rs` applies speculative cooldowns, re-validates ranges on the authoritative target node ($1.2\times$ kinematic tolerance), and drains a non-blocking MPSC compensation pipeline if the target node times out.

### 3. 88.05% Bandwidth Egress Reduction via Delta Compression & Bit-Packing
Network frames use a compact `0x4D4D` binary envelope (`crates/schema/`), unsigned LEB128 varints (`bitpack.rs`), and fixed-point quantization ($1/128\text{m}$ position, 8-bit yaw/pitch, 16-bit velocity in `quantize.rs`). Paired with baseline-acknowledged `EntityDeltaBatch` (`0x0009`) compression (`crates/node/src/aoi.rs`), egress bandwidth drops by **88.05%** in dense 1,000-entity clusters.

### 4. Browser-Native HTTP/3 WebTransport + `:8443` WSS Fallback + Rust WASM Client
Getting a low-latency MMO into a browser without a custom native launcher is notoriously painful when corporate or mobile networks block UDP:
- `shardspan-gateway` exposes **HTTP/3 WebTransport** (`:4433/udp`) with self-signed certificate fingerprint discovery at `/cert-hash`, **native QUIC UDP**, and **framed TCP** (`:8080/tcp`).
- If UDP/HTTP/3 is blocked, the browser client automatically falls back to **WebSocket / WSS** (`:8443/tcp`) carrying the **exact same `0x4D4D` binary wire protocol**.
- `crates/client-wasm` compiles `shardspan-schema` decoding and Hermite/LERP temporal interpolation directly to WebAssembly, driving a Three.js 3D Web Inspector (`web/`) with zero duplicated serialization code.

### 5. ACID Trading & Write-Behind Persistence
`shardspan-storage` supports both **PostgreSQL** and hermetic **SQLite** behind unified repository traits. Dirty entity state is coalesced off the hot tick loop by `WriteBehindSnapshotter` (`crates/node/src/snapshotter.rs`, ~`4.1–4.4 ms` p50 flush in cloud soak runs), while player-to-player trades and container transfers use deadlock-free ACID transactions and 2PC coordinators (`escrow_coord.rs`, `transaction_coord.rs`).

---

## Try It Locally in 60 Seconds

```bash
git clone https://github.com/Jakousa/shardspan.git
cd shardspan

# Option A: Single-command Docker Compose stack
docker compose up -d
# Open http://localhost:3000/?game=village or http://localhost:3000/?game=asteroid

# Option B: Native Rust cluster + Vite HMR
./scripts/dev-local.sh both
```

You can also spin up a local `k3d` Kubernetes cluster with a 1,000-bot swarm load test and chaos failover:

```bash
./scripts/cluster.sh all
./scripts/cluster.sh loadtest 1000 10 hotspot
./scripts/cluster.sh chaos
```

---

## What We'd Love Feedback On

1. **Architecture & Ergonomics**: Does the `GameplayPlugin` + `module_id` boundary feel clean for your genre? What primitives are missing?
2. **WebTransport vs. WSS**: How has HTTP/3 WebTransport behaved in your browser/network environments?
3. **Live Demo**: Try opening two browser tabs on `[CEO REVIEW: custom domain — e.g. https://demo.example.com/?game=village]` (or `?game=asteroid`) to test cross-tab trading and 6DoF voxel mining!

Thanks for checking it out—happy to dive into the Rust, Octree migration, WebTransport, or Kubernetes details in the comments!
