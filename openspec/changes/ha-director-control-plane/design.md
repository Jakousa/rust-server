# Design: Highly Available (HA) Director Control Plane

## Overview
To eliminate the single point of failure in `mmo-director` without coupling the control plane to a specific persistence engine prematurely, `crates/director/src/state_store.rs` introduces a backend-agnostic `DirectorStateStore` async trait with monotonic epoch fencing.

```
  [ Director Replica A ] ──(try_acquire_lease / renew_lease)──┐
                                                              ▼
  [ Director Replica B ] ──(save_snapshot / load_snapshot)──► [ DirectorStateStore ]
                                                                ├─ InMemoryDirectorStateStore (Foundation / Tests)
                                                                └─ Durable Backend (CEO Gate 2: Postgres vs. openraft)
```

## Monotonic Epoch Fencing Model
1. **Leader Lease Acquisition**: `try_acquire_lease(holder_id, now_ms, ttl_ms)` succeeds only when no active (unexpired) lease exists. On initial acquisition or takeover after lease expiry (`now_ms >= expires_at_ms`), the store atomically increments `epoch` (`epoch + 1`).
2. **Lease Renewal**: `renew_lease(lease, now_ms, ttl_ms)` extends `expires_at_ms` without changing `epoch`, and fails if the caller's `(holder_id, epoch)` is no longer the active lease or has already expired.
3. **Snapshot Fencing**: `save_snapshot(snapshot)` rejects any snapshot whose `epoch` is `0` or strictly less than the store's highest observed epoch (`max(active_lease.epoch, latest_snapshot.epoch)`). A partitioned or slow former leader attempting to flush stale state is fenced out with `StateStoreError::StaleEpoch`.

---

## CEO Escalation Gate 2: Durable Backend Trade-off Analysis

Before implementing the durable `DirectorStateStore` backend in `crates/director` / `crates/storage`, **CEO Escalation Gate 2** must select between two primary architectures:

### Option A: PostgreSQL Advisory-Lock / Lease-Table Leader Election
How it works: Director replicas share the existing PostgreSQL cluster (already provisioned for `mmo-storage`), using a `director_leases` row with `UPDATE ... WHERE expires_at_ms <= $now` (or `pg_try_advisory_lock`) plus a `director_snapshots` table keyed by monotonic `epoch`.

| Dimension | Assessment |
| :--- | :--- |
| **Operational Complexity** | **Low.** Reuses existing PostgreSQL HA deployment and backups; no new stateful consensus quorum to operate or monitor in Kubernetes. |
| **Fencing & Split-Brain Safety** | **Strong** when using conditional SQL `UPDATE` with monotonic `epoch` column checks (do not rely solely on session advisory locks without epoch fencing on writes). |
| **Blast Radius / Dependency** | **Coupled to PostgreSQL.** If PostgreSQL experiences a primary failover (typically 5–30s), Director leader election pauses until DB writes resume. |
| **Latency & Throughput** | **Moderate (1–5ms per lease/snapshot).** Well within Director's heartbeat/rebalance cadence (seconds), and zero impact on simulation tick hot paths. |
| **Failover Time** | Bounded by lease TTL (e.g., 5–10s) + DB reconnect time. |

### Option B: Embedded Raft Consensus (`openraft`)
How it works: A 3- or 5-replica `Director` StatefulSet forms an embedded Raft group via `openraft` over gRPC/TCP, replicating `LeaderLease` and `DirectorStateSnapshot` directly across Director pods with local disk WAL/snapshots.

| Dimension | Assessment |
| :--- | :--- |
| **Operational Complexity** | **High.** Requires a Kubernetes `StatefulSet` with persistent volumes (PVCs), stable peer DNS, dynamic membership reconfiguration on scale/replace, and Raft snapshot compaction tuning. |
| **Fencing & Split-Brain Safety** | **Strong.** Raft term numbers provide native monotonic leader fencing without external database coordination. |
| **Blast Radius / Dependency** | **Zero external DB dependency.** Director remains available even if PostgreSQL is degraded or undergoing maintenance. |
| **Latency & Throughput** | **Low (<1–2ms LAN quorum).** Linearizable reads/writes within the Director quorum. |
| **Failover Time** | Fast (1–3s election timeout), independent of external DB failover. |

### Recommendation for CEO Escalation Gate 2
- **Recommended**: **Option A (PostgreSQL Lease-Table + Epoch-Fenced Snapshots)** for near-term production readiness, because the cluster already operates PostgreSQL for `mmo-storage`, avoiding `StatefulSet`/PVC quorum operations while still providing strict monotonic epoch fencing via `DirectorStateStore`.
- **When to choose Option B (`openraft`)**: If the roadmap requires Director control-plane availability during full PostgreSQL outages or multi-region active-passive Director quorums independent of regional DBs.
