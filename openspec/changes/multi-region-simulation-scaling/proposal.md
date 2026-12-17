---
issue: "#255"
---
# Proposal: Multi-Region Simulation Node Scaling (#255)

**Metadata:** `issue: #255`

## Context & Motivation
The engine already supports geo-distributed edge gateways (`mmo-gateway` with `REGION`, `GatewayRegistry`, UDP Anycast probe responses, and cross-gateway session handover) and single-cluster spatial partitioning (`mmo-director` `NodeRegistry` and `NodeSplitMigration`). However, simulation nodes (`mmo-node`) and Directors (`mmo-director`) currently operate within a single regional cluster boundary without region-aware node scheduling, cross-region Director federation, or reusable multi-region Kubernetes Kustomize overlays.

To scale simulation capacity horizontally across geographic regions while keeping latency low for regional players, the cluster control plane (`crates/director`), edge ingress (`crates/gateway`), and deployment manifests (`k8s/`) must become region-aware.

## Scope
1. **Region-Aware Cluster Topology (`crates/director`)**:
   - Extend `RegisteredNode` and node registration/heartbeat metadata with a `region` identifier and topology zone attributes.
   - Add region-filtered node selection and cross-region Director federation state synchronization so Directors can route or hand off entities across regional boundaries.
2. **Region-Aware Gateway Routing (`crates/gateway`)**:
   - Prefer local-region simulation nodes (`REGION` match) when establishing backhaul channels and resolving initial spawn/routing targets, with deterministic fallback to healthy peer regions when local capacity is saturated.
3. **Multi-Region Kubernetes Overlay Template (`k8s/overlays/multi-region-template/`)**:
   - Provide a reusable Kustomize overlay template referencing `../../base` with a `region-config.yaml` topology `ConfigMap` and namespace/label transformers so operators can instantiate regional stacks (e.g., `us-east`, `eu-central`, `ap-northeast`) declaratively.

## Non-Goals
- Genre-specific world sharding or game-mechanic-specific region rules (all core primitives remain strictly genre-agnostic).
- Modifying the `0x4D4D` client binary wire protocol or `mmo-client-wasm` / `web/` leaf packages.
- Provisioning live multi-cloud DNS/BGP Anycast infrastructure (handled by external cloud load balancers).
