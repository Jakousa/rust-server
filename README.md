# Shardspan

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-2021%20edition-orange.svg)](https://www.rust-lang.org)
[![CI](https://github.com/Jakousa/shardspan/actions/workflows/rust.yml/badge.svg)](https://github.com/Jakousa/shardspan/actions/workflows/rust.yml)
[![Docs](https://img.shields.io/badge/Docs-shardspan.com-3b82f6.svg)](https://shardspan.com/)

A genre-agnostic, server-authoritative, spatially partitioned virtual world simulation engine written in Rust. Gameplay rules live in decoupled plugins while the core engine handles 3D octree partitioning, live entity migration, delta compression, persistence, and multi-transport edge ingress.

## Dual-Game Showcase

Two distinct games run on the identical `shardspan-core`, `shardspan-node`, `shardspan-director`, `shardspan-gateway`, `shardspan-storage`, `shardspan-schema`, and `shardspan-client-wasm` substrate:

<table>
  <tr>
    <td width="50%" align="center">
      <a href="docs/assets/village-showcase.svg">
        <img src="docs/assets/village-showcase.svg" alt="Medieval Village RPG Showcase: Two-Tab Atomic Trade and Engine X-Ray Octree Overlay" width="100%" />
      </a>
      <br />
      <strong>Medieval Village RPG</strong> (<code>shardspan-village-node</code>)
      <br />
      <sub><code>DiscreteGround</code> movement, NPC barter, atomic trade (<code>VillagePlugin 0x02</code>)</sub>
    </td>
    <td width="50%" align="center">
      <a href="docs/assets/asteroid-showcase.svg">
        <img src="docs/assets/asteroid-showcase.svg" alt="6DoF Voxel Asteroid Miners Showcase: Voxel Carving, Loot-Shininess PvP, and Octree Boundaries" width="100%" />
      </a>
      <br />
      <strong>6DoF Voxel Asteroid Miners</strong> (<code>shardspan-asteroid-node</code>)
      <br />
      <sub><code>Newtonian6DoF</code> flight, <code>16³</code> voxel carving (<code>0x00A0</code>), PvP &amp; station vault (<code>0x03</code>)</sub>
    </td>
  </tr>
</table>

See [ARCHITECTURE.md](ARCHITECTURE.md#6-dual-game-architecture--plugin-composition) for the full Plugin Composition Matrix and cross-plugin decoupling details.

## Quickstart

Boot the distributed cluster (`director`, `node-1`, `node-2`, `gateway`, and `web` 3D Inspector):

```bash
docker compose up -d
```

Open **[http://localhost:3000/?game=village](http://localhost:3000/?game=village)** or **[http://localhost:3000/?game=asteroid](http://localhost:3000/?game=asteroid)**.

- **Gateway endpoints**: `4433/udp` (HTTP/3 WebTransport), `8443/tcp` (WebSocket fallback), `8080/tcp` (framed TCP), `9091/tcp` (`/cert-hash`, `/healthz`, `/ready`, `/metrics`)
- **Director gRPC**: `50051/tcp`
- **Optional profiles**: `docker compose --profile storage up -d` (PostgreSQL/Redis) or `docker compose --profile loadtest up` (bot swarm)

## Architecture & Key Capabilities

```mermaid
flowchart TD
    Clients["Clients\n(WebTransport / WSS + WASM, QUIC, TCP)"] --> GW["Edge Gateway (shardspan-gateway)"]
    GW <--> DIR["Cluster Director (shardspan-director)"]
    GW <--> N1["Simulation Node 1 (shardspan-node)"]
    GW <--> N2["Simulation Node 2 (shardspan-node)"]
    DIR <--> N1
    DIR <--> N2
    N1 <--> DB[("PostgreSQL / SQLite")]
    N2 <--> DB
```

- **Genre-Agnostic Core**: Generalized 3D octree queries, `CollisionWorld` trait, cancellable `TimedAction`s, dynamic attribute sets, and 64-bit generational GUIDs with type-erased ECS components.
- **20 Hz Server Authority & Anti-Cheat**: Fixed-step monotonic tick loop validating sequence continuity, displacement, and jitter-tolerant $\Delta t$.
- **Elastic Spatial Partitioning & 2PC Live Migration**: Dynamic 3D octree partitioning with two-phase migration, input freeze leases, and zero-disconnect gateway route updates.
- **Cross-Partition Interactions**: Targeting across replicated boundary ghosts with outbound RPC dispatch, range re-validation ($1.2\times$ tolerance), and resource compensation pipelines.
- **Delta Compression**: `0x4D4D` framing with LEB128 varints, sub-byte bit-packing, fixed-point quantization ($1/128\text{m}$), and baseline acks (**88.05% egress reduction** in dense 1,000-entity clusters).
- **Multi-Transport Edge Ingress**: HTTP/3 WebTransport (`/cert-hash` pinning), automatic WebSocket/TLS fallback, native QUIC UDP, and framed TCP routed via lock-free `DashMap`.
- **Browser WASM Client & 3D Inspector**: Pure Rust leaf crate (`crates/client-wasm`) with Three.js inspector (`web/`) sharing `shardspan-schema` codecs.
- **Pluggable Gameplay & Voxel Terrain**: `GameplayPlugin` modules, fuel-metered Wasmtime scripting sandbox, autonomous NPC AI, and `crates/plugins/voxel`.
- **Distributed Persistence & Resilience**: Dual PostgreSQL/SQLite backend, write-behind coalesced snapshots, deadlock-free ACID trading & 2PC containers, 3.5s orphan partition failover, and Flux v2 GitOps.

## Workspace Layout

```text
shardspan/
├── crates/
│   ├── core/            # GUIDs, ECS ComponentStore, SparseOctree, CollisionWorld, metrics
│   ├── schema/          # 0x4D4D wire protocol, LEB128 varints, bitpack codecs, gRPC schemas
│   ├── node/            # 20 Hz simulation daemon, anti-cheat, AoI, live migration
│   ├── director/        # Cluster orchestrator, node discovery, spatial balancing, failover
│   ├── gateway/         # WebTransport, QUIC UDP, WebSocket/WSS, and TCP ingress proxy
│   ├── storage/         # PostgreSQL & SQLite, 2PC containers, ACID trade, write-behind DB
│   ├── gameplay/        # Plugins & game binaries (shardspan-village-node, shardspan-asteroid-node)
│   ├── plugins/voxel/   # Volumetric 16³ palette-chunk voxel terrain plugin
│   ├── loadtest/        # Bot swarm generator
│   ├── client-ffi/      # C-ABI native client library
│   └── client-wasm/     # WebAssembly client adapter (leaf crate)
├── web/                 # Vite + Three.js 3D Inspector (Village & Asteroid modes)
├── sdks/                # Experimental C-ABI starter guides (Unity, Godot, Unreal)
├── k8s/                 # Kustomize base/overlays (local, cloud, game-village, game-asteroid) & Flux v2
├── docs/                # Cloud PoC deployment and wire protocol reference
├── openspec/            # OpenSpec 2.0 capability specifications
└── scripts/             # Local dev, k3d cluster, and chaos test scripts
```

## Quickstart & Local Development

### Native Local Dev (Rust + Vite HMR)

```bash
./scripts/dev-local.sh asteroid   # or: village | both
```

Or run components manually:

```bash
# Terminal 1 & 2
cargo run -p shardspan-director
cargo run -p shardspan-gateway

# Terminal 3 (pick a game node)
cargo run --bin shardspan-village-node   # or: shardspan-asteroid-node

# Terminal 4 (Web Inspector)
npm --prefix web install && npm --prefix web run dev
```

Frontend checks: `npm --prefix web test`, `npm --prefix web run build`, `npm --prefix web run test:e2e`.

### Local Kubernetes (`k3d`) & Dual-Game Overlays

```bash
./scripts/cluster.sh all                       # Provision k3d, build, deploy
./scripts/cluster.sh status                    # Inspect pods & services
./scripts/cluster.sh loadtest 1000 10 hotspot  # Run 1,000-bot load test
./scripts/cluster.sh chaos                     # Run failover test
./scripts/cluster.sh reload                    # Rebuild & rolling restart
```

Deploy both games side-by-side into separate namespaces (`mmo-village` and `mmo-asteroid`):

```bash
kubectl apply -k k8s/overlays/game-village
kubectl apply -k k8s/overlays/game-asteroid
```

### Quality Gates

```bash
./.agents/skills/quality-gates/scripts/check.sh
```

Or manually: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `openspec validate --all`.

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md) — Cluster topology, 20 Hz loop, 2PC migration, plugin composition
- [docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md](docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md) — `0x4D4D` framing, delta codecs, client SDK guide
- [docs/CLOUD_POC_DEPLOYMENT.md](docs/CLOUD_POC_DEPLOYMENT.md) — Cloud VM sizing, firewall rules, Flux v2 GitOps
- [CONTRIBUTING.md](CONTRIBUTING.md) & [AGENTS.md](AGENTS.md) — Engineering invariants and workflow

## License

[MIT](LICENSE)
