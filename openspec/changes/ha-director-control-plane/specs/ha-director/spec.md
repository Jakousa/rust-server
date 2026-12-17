## ADDED Requirements

### Requirement: Monotonically Fenced Director Leader Leases
`mmo-director` SHALL provide a `DirectorStateStore` async trait supporting `try_acquire_lease` and `renew_lease` with `LeaderLease { holder_id, epoch, expires_at_ms }`, ensuring at most one active leader holds a valid lease at any time and that each lease takeover increments `epoch` monotonically.

#### Scenario: Acquiring a lease and rejecting contention
- **WHEN** replica `"director-a"` calls `try_acquire_lease("director-a", 1000, 5000)` on an empty store
- **THEN** it succeeds with `epoch == 1` and `expires_at_ms == 6000`
- **AND** when replica `"director-b"` calls `try_acquire_lease("director-b", 2000, 5000)` before expiry
- **THEN** the store rejects the request with `StateStoreError::LeaseContention`

#### Scenario: Lease expiry takeover increments fencing epoch
- **WHEN** replica `"director-a"` holds a lease at `epoch == 1` expiring at `6000`
- **AND** replica `"director-b"` calls `try_acquire_lease("director-b", 6000, 5000)` at or after expiry
- **THEN** `"director-b"` acquires the lease with `epoch == 2` and `expires_at_ms == 11000`

### Requirement: Epoch-Fenced Director State Snapshots
`DirectorStateStore` SHALL persist and load `DirectorStateSnapshot` containing `epoch`, active simulation node registrations, octree partition layout, and edge gateway registrations, and SHALL reject any `save_snapshot` call whose `epoch` is zero or less than the highest observed epoch.

#### Scenario: Stale leader snapshot write is rejected
- **WHEN** `"director-a"` acquires `epoch == 1`, `"director-b"` later takes over at `epoch == 2`, and `"director-b"` saves a snapshot at `epoch == 2`
- **AND** `"director-a"` subsequently calls `save_snapshot` with `epoch == 1`
- **THEN** the store returns `StateStoreError::StaleEpoch`
- **AND** `load_snapshot` continues to return the `epoch == 2` snapshot unchanged
