---
issue: "#275"
---
# Proposal: Highly Available (HA) Director Control Plane (#275)

**Metadata:** `issue: "#275"`

## Context & Motivation
`mmo-director` (`crates/director/src/main.rs`) currently stores `NodeRegistry`, `GlobalOctreeCoordinator`, and `GatewayRegistry` purely in volatile process memory (`Arc<RwLock<...>>`). A single Director pod crash, OOM kill, or rolling Kubernetes upgrade wipes cluster topology, fencing epochs, octree partition assignments, and gateway registrations. This blocks multi-replica Director deployments and production SLA guarantees (#255).

## Scope
1. **Fenced Control-Plane State Store Abstraction (`crates/director/src/state_store.rs`)**:
   - Define `DirectorStateSnapshot` (monotonically fenced `epoch: u64`, active simulation node registrations, octree partition layout, and edge gateway registrations).
   - Define `LeaderLease` (`holder_id`, monotonic fencing `epoch`, `expires_at_ms`).
   - Define the `DirectorStateStore` async trait (`try_acquire_lease`, `renew_lease`, `save_snapshot`, `load_snapshot`) with strict monotonic `epoch` fencing so stale leaders cannot overwrite newer cluster state.
   - Provide `InMemoryDirectorStateStore` for deterministic unit testing and single-node local development.
2. **Architecture & Backend Trade-off Evaluation (`design.md`)**:
   - Document and compare **PostgreSQL advisory-lock / lease-table leader election** vs. **embedded Raft (`openraft`)** for **CEO Escalation Gate 2** before committing to a durable storage backend implementation.
3. **Follow-On Phases (Gated on CEO Escalation Gate 2)**:
   - Durable `DirectorStateStore` backend implementation (PostgreSQL or `openraft`).
   - Multi-replica `k8s/base/director.yaml` deployment with leader election readiness probes and failover chaos tests.

## Non-Goals
- Implementing the durable PostgreSQL or `openraft` backend in this foundation PR (awaiting CEO Escalation Gate 2 decision).
- Modifying `crates/storage/` SQL schemas or `k8s/base/director.yaml` replica counts in this foundation PR.
- Adding genre-specific gameplay or world-logic assumptions to `mmo-director`.
