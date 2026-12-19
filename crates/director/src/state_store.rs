//! Fenced Director control-plane state store abstraction.
//!
//! Provides leader lease coordination and monotonically epoch-fenced snapshot
//! persistence so multi-replica `shardspan-director` deployments can fail over without
//! split-brain writes or topology loss.

use std::sync::RwLock;

use shardspan_core::BoundingBox3D;
use thiserror::Error;

use crate::coordinator::GlobalOctreeNode;
use crate::registry::GatewayStatus;

/// Serializable snapshot of a registered simulation node in the cluster.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRegistrationSnapshot {
    pub node_id: u32,
    pub listen_addr: String,
    pub entity_count: u32,
    pub assigned_bounds: Vec<BoundingBox3D>,
}

/// Serializable snapshot of a registered edge gateway in the cluster.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayRegistrationSnapshot {
    pub gateway_id: String,
    pub region: String,
    pub listen_addr: String,
    pub grpc_addr: String,
    pub probe_addr: String,
    pub capacity: u32,
    pub active_sessions: u32,
    pub status: GatewayStatus,
}

/// Monotonically fenced snapshot of Director control-plane state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DirectorStateSnapshot {
    /// Monotonic fencing epoch of the leader that produced this snapshot.
    pub epoch: u64,
    /// Active simulation node registrations.
    pub nodes: Vec<NodeRegistrationSnapshot>,
    /// Global octree spatial partition layout, if initialized.
    pub octree_layout: Option<GlobalOctreeNode>,
    /// Registered edge gateways.
    pub gateways: Vec<GatewayRegistrationSnapshot>,
}

/// Exclusive leader lease with a monotonic fencing epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderLease {
    /// Unique identifier of the Director replica holding the lease.
    pub holder_id: String,
    /// Monotonically increasing fencing epoch assigned on lease acquisition.
    pub epoch: u64,
    /// Lease expiration timestamp in milliseconds since an agreed monotonic/UTC epoch.
    pub expires_at_ms: u64,
}

/// Errors returned by [`DirectorStateStore`] implementations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StateStoreError {
    #[error("lease held by '{current_holder}' at epoch {current_epoch} until {expires_at_ms}ms")]
    LeaseContention {
        current_holder: String,
        current_epoch: u64,
        expires_at_ms: u64,
    },
    #[error("lease for '{holder_id}' at epoch {epoch} is not currently held")]
    LeaseNotHeld { holder_id: String, epoch: u64 },
    #[error("lease for '{holder_id}' at epoch {epoch} expired at {expires_at_ms}ms")]
    LeaseExpired {
        holder_id: String,
        epoch: u64,
        expires_at_ms: u64,
    },
    #[error("stale fencing epoch {provided_epoch}; expected >= {expected_min_epoch}")]
    StaleEpoch {
        expected_min_epoch: u64,
        provided_epoch: u64,
    },
    #[error("invalid state store input: {0}")]
    InvalidInput(String),
    #[error("state store backend error: {0}")]
    Backend(String),
}

/// Backend-agnostic async persistence and leader-lease trait for `shardspan-director`.
#[tonic::async_trait]
pub trait DirectorStateStore: Send + Sync {
    /// Attempts to acquire the exclusive leader lease for `holder_id`.
    ///
    /// Succeeds if no lease is currently active (`now_ms >= expires_at_ms` or uninitialized),
    /// incrementing the fencing `epoch` monotonically on every acquisition/takeover.
    async fn try_acquire_lease(
        &self,
        holder_id: &str,
        now_ms: u64,
        ttl_ms: u64,
    ) -> Result<LeaderLease, StateStoreError>;

    /// Renews an existing active leader lease without advancing its fencing `epoch`.
    async fn renew_lease(
        &self,
        lease: &LeaderLease,
        now_ms: u64,
        ttl_ms: u64,
    ) -> Result<LeaderLease, StateStoreError>;

    /// Persists a [`DirectorStateSnapshot`], rejecting any snapshot with a stale `epoch`.
    async fn save_snapshot(&self, snapshot: DirectorStateSnapshot) -> Result<(), StateStoreError>;

    /// Loads the latest persisted [`DirectorStateSnapshot`], if any.
    async fn load_snapshot(&self) -> Result<Option<DirectorStateSnapshot>, StateStoreError>;
}

#[derive(Debug, Default)]
struct InMemoryInner {
    lease: Option<LeaderLease>,
    highest_epoch: u64,
    snapshot: Option<DirectorStateSnapshot>,
}

/// In-memory [`DirectorStateStore`] for deterministic unit tests and single-node dev runs.
#[derive(Debug, Default)]
pub struct InMemoryDirectorStateStore {
    inner: RwLock<InMemoryInner>,
}

impl InMemoryDirectorStateStore {
    /// Creates a new, empty [`InMemoryDirectorStateStore`].
    pub fn new() -> Self {
        Self::default()
    }
}

fn validate_lease_args(holder_id: &str, ttl_ms: u64) -> Result<(), StateStoreError> {
    if holder_id.trim().is_empty() {
        return Err(StateStoreError::InvalidInput(
            "holder_id must not be empty".to_string(),
        ));
    }
    if ttl_ms == 0 {
        return Err(StateStoreError::InvalidInput(
            "ttl_ms must be greater than zero".to_string(),
        ));
    }
    Ok(())
}

#[tonic::async_trait]
impl DirectorStateStore for InMemoryDirectorStateStore {
    async fn try_acquire_lease(
        &self,
        holder_id: &str,
        now_ms: u64,
        ttl_ms: u64,
    ) -> Result<LeaderLease, StateStoreError> {
        validate_lease_args(holder_id, ttl_ms)?;

        let mut guard = self
            .inner
            .write()
            .map_err(|e| StateStoreError::Backend(format!("rwlock poisoned: {e}")))?;

        if let Some(current) = &guard.lease {
            if now_ms < current.expires_at_ms {
                return Err(StateStoreError::LeaseContention {
                    current_holder: current.holder_id.clone(),
                    current_epoch: current.epoch,
                    expires_at_ms: current.expires_at_ms,
                });
            }
        }

        let next_epoch = guard.highest_epoch.saturating_add(1);
        let new_lease = LeaderLease {
            holder_id: holder_id.to_string(),
            epoch: next_epoch,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
        };
        guard.highest_epoch = next_epoch;
        guard.lease = Some(new_lease.clone());
        Ok(new_lease)
    }

    async fn renew_lease(
        &self,
        lease: &LeaderLease,
        now_ms: u64,
        ttl_ms: u64,
    ) -> Result<LeaderLease, StateStoreError> {
        validate_lease_args(&lease.holder_id, ttl_ms)?;

        let mut guard = self
            .inner
            .write()
            .map_err(|e| StateStoreError::Backend(format!("rwlock poisoned: {e}")))?;

        let Some(current) = &mut guard.lease else {
            return Err(StateStoreError::LeaseNotHeld {
                holder_id: lease.holder_id.clone(),
                epoch: lease.epoch,
            });
        };

        if current.holder_id != lease.holder_id || current.epoch != lease.epoch {
            return Err(StateStoreError::LeaseNotHeld {
                holder_id: lease.holder_id.clone(),
                epoch: lease.epoch,
            });
        }

        if now_ms >= current.expires_at_ms {
            return Err(StateStoreError::LeaseExpired {
                holder_id: current.holder_id.clone(),
                epoch: current.epoch,
                expires_at_ms: current.expires_at_ms,
            });
        }

        current.expires_at_ms = now_ms.saturating_add(ttl_ms);
        Ok(current.clone())
    }

    async fn save_snapshot(&self, snapshot: DirectorStateSnapshot) -> Result<(), StateStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|e| StateStoreError::Backend(format!("rwlock poisoned: {e}")))?;

        let expected_min = guard.highest_epoch.max(1);
        if snapshot.epoch < expected_min {
            return Err(StateStoreError::StaleEpoch {
                expected_min_epoch: expected_min,
                provided_epoch: snapshot.epoch,
            });
        }

        guard.highest_epoch = guard.highest_epoch.max(snapshot.epoch);
        guard.snapshot = Some(snapshot);
        Ok(())
    }

    async fn load_snapshot(&self) -> Result<Option<DirectorStateSnapshot>, StateStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|e| StateStoreError::Backend(format!("rwlock poisoned: {e}")))?;
        Ok(guard.snapshot.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot(epoch: u64, node_id: u32) -> DirectorStateSnapshot {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        DirectorStateSnapshot {
            epoch,
            nodes: vec![NodeRegistrationSnapshot {
                node_id,
                listen_addr: format!("10.0.0.{node_id}:50051"),
                entity_count: 12,
                assigned_bounds: vec![bounds],
            }],
            octree_layout: Some(GlobalOctreeNode::Leaf {
                bounds,
                assigned_node_id: Some(node_id),
                entity_count: 12,
            }),
            gateways: vec![GatewayRegistrationSnapshot {
                gateway_id: format!("gw-{node_id}"),
                region: "us-east-1".to_string(),
                listen_addr: "0.0.0.0:4433".to_string(),
                grpc_addr: "10.0.1.10:50060".to_string(),
                probe_addr: "0.0.0.0:8080".to_string(),
                capacity: 500,
                active_sessions: 42,
                status: GatewayStatus::Healthy,
            }],
        }
    }

    #[tokio::test]
    async fn lease_acquisition_and_contention_rejection() {
        let store = InMemoryDirectorStateStore::new();

        let lease_a = store
            .try_acquire_lease("director-a", 1_000, 5_000)
            .await
            .expect("first lease acquisition should succeed");
        assert_eq!(lease_a.holder_id, "director-a");
        assert_eq!(lease_a.epoch, 1);
        assert_eq!(lease_a.expires_at_ms, 6_000);

        let err = store
            .try_acquire_lease("director-b", 2_500, 5_000)
            .await
            .expect_err("contending replica must be rejected before expiry");
        assert_eq!(
            err,
            StateStoreError::LeaseContention {
                current_holder: "director-a".to_string(),
                current_epoch: 1,
                expires_at_ms: 6_000,
            }
        );
    }

    #[tokio::test]
    async fn lease_expiry_takeover_increments_epoch_monotonically() {
        let store = InMemoryDirectorStateStore::new();

        let lease_1 = store
            .try_acquire_lease("director-a", 1_000, 5_000)
            .await
            .unwrap();
        assert_eq!(lease_1.epoch, 1);

        // Takeover exactly at expiry boundary (now_ms == expires_at_ms).
        let lease_2 = store
            .try_acquire_lease("director-b", 6_000, 4_000)
            .await
            .expect("expired lease should allow takeover");
        assert_eq!(lease_2.holder_id, "director-b");
        assert_eq!(lease_2.epoch, 2);
        assert_eq!(lease_2.expires_at_ms, 10_000);

        // Subsequent takeover after second lease expires increments epoch again.
        let lease_3 = store
            .try_acquire_lease("director-a", 12_000, 3_000)
            .await
            .expect("second expiry should increment epoch to 3");
        assert_eq!(lease_3.holder_id, "director-a");
        assert_eq!(lease_3.epoch, 3);
        assert_eq!(lease_3.expires_at_ms, 15_000);
    }

    #[tokio::test]
    async fn lease_renewal_extends_expiry_without_changing_epoch() {
        let store = InMemoryDirectorStateStore::new();

        let lease = store
            .try_acquire_lease("director-a", 1_000, 5_000)
            .await
            .unwrap();

        let renewed = store
            .renew_lease(&lease, 4_000, 5_000)
            .await
            .expect("active holder should renew successfully");
        assert_eq!(renewed.epoch, 1);
        assert_eq!(renewed.expires_at_ms, 9_000);

        // Expired lease cannot be renewed.
        let expired_err = store
            .renew_lease(&renewed, 9_000, 5_000)
            .await
            .expect_err("expired lease renewal must fail");
        assert_eq!(
            expired_err,
            StateStoreError::LeaseExpired {
                holder_id: "director-a".to_string(),
                epoch: 1,
                expires_at_ms: 9_000,
            }
        );
    }

    #[tokio::test]
    async fn stale_epoch_snapshot_writes_are_fenced() {
        let store = InMemoryDirectorStateStore::new();

        // Epoch 0 is never valid.
        let zero_err = store
            .save_snapshot(sample_snapshot(0, 1))
            .await
            .expect_err("epoch 0 snapshot must be rejected");
        assert_eq!(
            zero_err,
            StateStoreError::StaleEpoch {
                expected_min_epoch: 1,
                provided_epoch: 0,
            }
        );

        let lease_a = store
            .try_acquire_lease("director-a", 1_000, 5_000)
            .await
            .unwrap();
        let snap_a = sample_snapshot(lease_a.epoch, 1);
        store.save_snapshot(snap_a.clone()).await.unwrap();
        assert_eq!(store.load_snapshot().await.unwrap(), Some(snap_a));

        // Director B takes over at epoch 2.
        let lease_b = store
            .try_acquire_lease("director-b", 6_000, 5_000)
            .await
            .unwrap();
        assert_eq!(lease_b.epoch, 2);

        // Stale Director A (epoch 1) is fenced out even before Director B saves a snapshot.
        let stale_before_save = store
            .save_snapshot(sample_snapshot(lease_a.epoch, 99))
            .await
            .expect_err("stale epoch 1 must be fenced after epoch 2 lease takeover");
        assert_eq!(
            stale_before_save,
            StateStoreError::StaleEpoch {
                expected_min_epoch: 2,
                provided_epoch: 1,
            }
        );

        // Director B saves epoch 2 snapshot.
        let snap_b = sample_snapshot(lease_b.epoch, 2);
        store.save_snapshot(snap_b.clone()).await.unwrap();

        // Stale epoch 1 write still fails and does not overwrite epoch 2 state.
        let stale_after_save = store
            .save_snapshot(sample_snapshot(lease_a.epoch, 77))
            .await
            .expect_err("stale epoch 1 must not overwrite epoch 2 snapshot");
        assert_eq!(
            stale_after_save,
            StateStoreError::StaleEpoch {
                expected_min_epoch: 2,
                provided_epoch: 1,
            }
        );
        assert_eq!(store.load_snapshot().await.unwrap(), Some(snap_b));
    }

    #[tokio::test]
    async fn rejects_empty_holder_or_zero_ttl() {
        let store = InMemoryDirectorStateStore::new();
        assert!(matches!(
            store.try_acquire_lease("   ", 1_000, 5_000).await,
            Err(StateStoreError::InvalidInput(_))
        ));
        assert!(matches!(
            store.try_acquire_lease("director-a", 1_000, 0).await,
            Err(StateStoreError::InvalidInput(_))
        ));
    }
}
