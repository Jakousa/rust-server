## 1. OpenSpec & Architecture Alignment
- [x] 1.1 Scaffold `openspec/changes/ha-director-control-plane` and author `proposal.md` (`issue: "#275"`), `design.md` (PostgreSQL advisory-lock/lease-table vs. `openraft` trade-offs for CEO Escalation Gate 2), `specs/ha-director/spec.md`, and `tasks.md`.

## 2. Fenced State Store Foundation (`crates/director`)
- [x] 2.1 Implement `crates/director/src/state_store.rs` with `DirectorStateSnapshot`, `LeaderLease`, `StateStoreError`, `DirectorStateStore` async trait, and `InMemoryDirectorStateStore` while preserving `#![forbid(unsafe_code)]`.
- [x] 2.2 Export `pub mod state_store;` in `crates/director/src/lib.rs`.
- [x] 2.3 Add unit tests verifying lease acquisition, contention rejection, lease expiry takeover with monotonic epoch increment, lease renewal, and stale-epoch snapshot fencing.

## 3. Durable Backend & Multi-Replica Rollout (Gated on CEO Escalation Gate 2)
- [ ] 3.1 Implement durable `DirectorStateStore` backend (PostgreSQL or `openraft`) per CEO Escalation Gate 2 decision.
- [ ] 3.2 Wire `DirectorStateStore` into `mmo-director` startup/failover loop and update `k8s/base/director.yaml` for multi-replica HA with failover chaos tests.
