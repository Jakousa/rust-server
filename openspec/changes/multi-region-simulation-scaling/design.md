# Design: Multi-Region Simulation Node Scaling

## Architecture Overview
Multi-region scaling extends the existing Director + Gateway + Simulation Node control plane without breaking single-region deployments or genre-agnostic core invariants:

```
  [ Region: us-east ]                         [ Region: eu-central ]
  ┌─────────────────────────────────┐         ┌─────────────────────────────────┐
  │ mmo-gateway (REGION=us-east)    │         │ mmo-gateway (REGION=eu-central) │
  │   ├─ local backhaul (priority)  │         │   ├─ local backhaul (priority)  │
  │   └─ peer fallback (on cap)     │         │   └─ peer fallback (on cap)     │
  │ mmo-director (federation sync)  │◄───────►│ mmo-director (federation sync)  │
  │ mmo-node StatefulSet            │  gRPC   │ mmo-node StatefulSet            │
  └─────────────────────────────────┘         └─────────────────────────────────┘
```

## Key Design Decisions

### 1. Region-Tagged `NodeRegistry` (`crates/director`)
- `RegisteredNode` carries `region: String` (defaulting to `"default"` / `"us-east"` when omitted for backward compatibility with single-region nodes).
- `NodeRegistry` exposes region-aware lookup helpers (`nodes_in_region`, `lowest_load_node_in_region`) alongside global fallback selection.
- Director federation exchanges compact regional capacity summaries (region ID, active node count, aggregate load score, healthy gateway endpoints) over gRPC without blocking simulation tick loops.

### 2. Locality-First Gateway Backhaul Routing (`crates/gateway`)
- `mmo-gateway` already reads `REGION` and advertises it in `GatewayRegistry` and Anycast UDP probes.
- When resolving a target simulation node for an incoming session, the gateway prefers nodes tagged with the same `region` as the gateway.
- If no healthy local-region node has capacity, the gateway falls back to the lowest-latency healthy peer region reported by the Director.

### 3. Declarative Multi-Region Kustomize Template (`k8s/overlays/multi-region-template/`)
- `kustomization.yaml` references `../../base`, sets a regional `namespace` (`mmo-region-template`), applies standard `topology.mmo.io/region` labels across all workloads, and injects `REGION` and peer topology configuration into `mmo-director`, `mmo-gateway`, and `mmo-node`.
- `region-config.yaml` defines the `mmo-region-topology` `ConfigMap` containing:
  - `REGION`: canonical region identifier (e.g., `us-east`)
  - `PEER_REGIONS`: comma-separated peer region identifiers
  - `DIRECTOR_FEDERATION_PEERS`: peer Director gRPC endpoints for cross-region sync
  - `LOCALITY_ROUTING_POLICY`: `prefer-local` (with deterministic peer fallback)
- Operators clone or reference `multi-region-template` in per-region overlays (e.g. `region-us-east`, `region-eu-central`) and override `namespace`, labels, and `region-config.yaml` values.

## Architectural Invariants Preserved
- **Genre-Agnostic Core**: `mmo-director` and `mmo-gateway` route opaque 3D AABBs, entity GUIDs, and region strings with zero game-specific assumptions.
- **Non-Blocking Hot Paths**: Region selection and topology lookups use lock-free/read-mostly snapshots; federation sync runs on background async tasks.
- **Zero Server Pollution**: No WASM or browser dependencies introduced into server crates.
