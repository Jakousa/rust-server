use std::sync::Arc;
use std::time::Duration;

use shardspan_core::Guid;
use shardspan_schema::cluster::gateway_service_client::GatewayServiceClient;
use shardspan_schema::cluster::node_service_client::NodeServiceClient;
use shardspan_schema::cluster::{
    BatchMigrateEntityRequest, BatchRouteUpdateRequest, MigrateEntityRequest, RouteUpdateRequest,
    SerializedComponent, Vector3,
};
use thiserror::Error;

use crate::network::client_pool::GrpcClientPool;
use crate::sim::TickSimulation;

/// Errors that can occur during live inter-node entity migration.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MigrationError {
    #[error("Failed to acquire migration lease for GUID {0} (already migrating or not found)")]
    LeaseConflict(Guid),

    #[error("Entity {0} not found in entity store")]
    EntityNotFound(Guid),

    #[error("Connection to recipient node failed: {0}")]
    ConnectionFailed(String),

    #[error("Migration RPC failed: {0}")]
    RpcFailed(String),

    #[error("Recipient rejected migration: {0}")]
    RecipientRejected(String),

    #[error("Missing required 3D position vector for GUID {0}")]
    MissingPosition(Guid),

    #[error("Missing required migration codecs: {0:?}")]
    MissingCodecs(Vec<String>),

    #[error("Entity {guid} has {count} unregistered component(s) that cannot be serialized for migration")]
    UnregisteredComponents { guid: Guid, count: usize },

    #[error("Failed to serialize components for GUID {guid}: {reason}")]
    SerializationFailed { guid: Guid, reason: String },
}

/// Core ECS component codec tags expected to be registered on every simulation node.
pub const CORE_MIGRATION_CODECS: &[&str] = &["action_queue", "attribute_set", "cooldown_tracker"];

/// Validates at startup (or before migration) that all core, simulation-declared, and caller-required
/// migratable component tags have codecs registered, and that no currently spawned entities hold
/// unregistered components that would silently drop during migration.
pub fn validate_migration_codecs(
    sim: &TickSimulation,
    extra_required: &[&str],
) -> Result<(), MigrationError> {
    let required = CORE_MIGRATION_CODECS
        .iter()
        .copied()
        .chain(sim.expected_migration_codecs.iter().map(String::as_str))
        .chain(extra_required.iter().copied());

    if let Err(missing) = sim.codecs.validate_required_codecs(required) {
        tracing::error!(
            node_id = sim.node_id,
            missing_codecs = ?missing,
            "Startup migration codec validation failed: missing required codecs"
        );
        return Err(MigrationError::MissingCodecs(missing));
    }

    for (_key, entity) in sim.entity_store.iter() {
        let unregistered = sim.codecs.unregistered_component_types(&entity.components);
        if !unregistered.is_empty() {
            tracing::error!(
                node_id = sim.node_id,
                guid = %entity.guid,
                unregistered_count = unregistered.len(),
                "Entity holds unregistered ECS components that would silently drop during migration"
            );
            return Err(MigrationError::UnregisteredComponents {
                guid: entity.guid,
                count: unregistered.len(),
            });
        }
    }

    Ok(())
}

/// Exports an entity's authoritative state and registered ECS components into a `MigrateEntityRequest`.
///
/// Fails explicitly with [`MigrationError::UnregisteredComponents`] if the entity holds any ECS
/// components lacking a registered codec in `sim.codecs`, preventing silent component loss.
pub fn export_migrated_entity(
    sim: &TickSimulation,
    guid: Guid,
    target_node_id: u32,
    last_migration_tick: u64,
) -> Result<MigrateEntityRequest, MigrationError> {
    let entity = sim
        .entity_store
        .get_by_guid(guid)
        .ok_or(MigrationError::EntityNotFound(guid))?;

    let unregistered = sim.codecs.unregistered_component_types(&entity.components);
    if !unregistered.is_empty() {
        tracing::error!(
            node_id = sim.node_id,
            guid = %guid,
            unregistered_count = unregistered.len(),
            "Refusing to export migrated entity with unregistered ECS components"
        );
        return Err(MigrationError::UnregisteredComponents {
            guid,
            count: unregistered.len(),
        });
    }

    let pos = entity.position;
    let last_seq = sim
        .kinematic_states
        .get(&guid)
        .map(|s| s.last_sequence)
        .unwrap_or(0);

    let comp_json = sim.codecs.serialize_all(&entity.components);
    let comp_bytes =
        serde_json::to_vec(&comp_json).map_err(|e| MigrationError::SerializationFailed {
            guid,
            reason: e.to_string(),
        })?;
    let components = vec![SerializedComponent {
        component_id: 0,
        data: comp_bytes,
    }];

    let session_id = sim.aoi.get_session_by_guid(guid).unwrap_or(0);

    Ok(MigrateEntityRequest {
        guid: guid.raw(),
        source_node_id: sim.node_id as u32,
        target_node_id,
        position: Some(Vector3 {
            x: pos.0,
            y: pos.1,
            z: pos.2,
        }),
        velocity: Some(Vector3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }),
        yaw: entity.rotation,
        pitch: 0.0,
        last_sequence: last_seq,
        session_id,
        components,
        topology_epoch: 1,
        last_migration_tick,
    })
}

const MIGRATION_RPC_TIMEOUT: Duration = Duration::from_secs(3);

/// Consolidated outcome report for a completed or aborted batch entity migration.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchMigrationReport {
    pub success: bool,
    pub total_requested: usize,
    pub migrated_count: usize,
    pub error_message: String,
}

/// Reconstructs and ingests a single entity into the simulation state on the recipient node.
/// Shared by both single-entity and batch-entity migration handlers in `NodeServiceImpl`.
pub fn ingest_migrated_entity(
    sim: &mut TickSimulation,
    req: &MigrateEntityRequest,
) -> Result<(), (i32, String)> {
    let target_pos = match req.position {
        Some(ref p) => (p.x, p.y, p.z),
        None => {
            return Err((
                1,
                "Missing position coordinates in MigrateEntityRequest".to_string(),
            ))
        }
    };

    if !sim.octree.bounds.contains(target_pos) {
        return Err((
            2,
            format!(
                "Position {:?} is outside recipient node {} bounds {:?}",
                target_pos, sim.node_id, sim.octree.bounds
            ),
        ));
    }

    let guid = Guid::from_raw(req.guid);

    // 0. Pre-validate all serialized component payloads and codecs before mutating recipient state
    let codecs = sim.codecs.clone();
    let mut parsed_components = Vec::with_capacity(req.components.len());
    for c in &req.components {
        if c.component_id == 0 {
            let val = serde_json::from_slice::<serde_json::Value>(&c.data).map_err(|e| {
                tracing::error!(
                    node_id = sim.node_id,
                    guid = %guid,
                    error = %e,
                    "Malformed component JSON payload in MigrateEntityRequest"
                );
                (
                    3,
                    format!("Malformed component JSON payload for GUID {}: {}", guid, e),
                )
            })?;
            let missing = codecs.missing_codecs_for_json(&val);
            if !missing.is_empty() {
                let missing_owned: Vec<String> = missing.iter().map(|s| (*s).to_string()).collect();
                tracing::error!(
                    node_id = sim.node_id,
                    guid = %guid,
                    missing_codecs = ?missing_owned,
                    "Recipient node missing codecs for migrated entity components"
                );
                return Err((
                    4,
                    format!(
                        "Recipient node {} missing codecs for migrated entity {}: {:?}",
                        sim.node_id, guid, missing_owned
                    ),
                ));
            }
            parsed_components.push(val);
        } else {
            tracing::warn!(
                node_id = sim.node_id,
                guid = %guid,
                component_id = c.component_id,
                "Ignoring unknown serialized component_id during migration"
            );
        }
    }

    // 1. Remove from ghost store and clear any local migration tombstone
    sim.ghost_store.remove(guid);
    sim.tombstoned_entities.remove(&guid);

    // 2. Insert entity into EntityStore and Octree
    sim.entity_store.spawn(guid, target_pos);
    if let Some(entity) = sim.entity_store.get_mut_by_guid(guid) {
        entity.rotation = req.yaw;
    }
    sim.octree.insert(guid, target_pos);

    // 3. Restore validated serialized components
    if !parsed_components.is_empty() {
        if let Some(entity) = sim.entity_store.get_mut_by_guid(guid) {
            for val in &parsed_components {
                if let Err(e) = codecs.deserialize_into(val, &mut entity.components) {
                    return Err((
                        5,
                        format!("Failed to deserialize components for GUID {}: {}", guid, e),
                    ));
                }
            }
        }
    }

    // 4. Restore kinematic tracking state with preserved position and sequence
    let mut kin_state =
        crate::kinematics::EntityKinematicState::new(sim.current_time).with_position(target_pos);
    kin_state.initialized = true;
    kin_state.last_sequence = req.last_sequence;
    sim.kinematic_states.insert(guid, kin_state);

    // 5. Restore cooldown tick
    if req.last_migration_tick > 0 {
        sim.set_last_migration_tick(guid, req.last_migration_tick);
    }

    // 6. Register AoI observer if an active client session was attached
    if req.session_id != 0 {
        sim.register_aoi_observer(req.session_id, guid, crate::aoi::ObserverConfig::default());
    }

    // 7. Enqueue an authoritative post-migration snapshot with a strictly newer version
    // than the donor's last_migration_tick so delayed donor writes cannot overwrite recipient state.
    if let Some(ref sender) = sim.snapshot_sender {
        if let Some(entity) = sim.entity_store.get_by_guid(guid) {
            let snapshot_version = req
                .last_migration_tick
                .max(sim.tick_counter)
                .saturating_add(1);
            let payload = crate::snapshotter::WriteBehindSnapshotter::capture_entity_payload(
                entity,
                &sim.codecs,
                snapshot_version,
            );
            if sender.try_send(payload).is_err() {
                metrics::counter!("mmo_node_snapshot_dropped_channel_full").increment(1);
            }
        }
    }

    Ok(())
}

/// Captures and persists an authoritative post-migration snapshot for `entity` at `topology_epoch`.
///
/// Uses `(epoch, version)` conditional upsert so a delayed write from a prior epoch or lower
/// version on the donor node cannot overwrite the recipient's authoritative state.
/// Returns `Ok(true)` if persisted, or `Ok(false)` if rejected as stale.
pub async fn persist_migrated_entity_snapshot(
    repo: &shardspan_storage::CharacterRepository,
    entity: &shardspan_core::Entity,
    codecs: &shardspan_core::ComponentCodecRegistry,
    topology_epoch: u64,
    version: u64,
) -> Result<bool, shardspan_storage::StorageError> {
    let snapshot = crate::snapshotter::WriteBehindSnapshotter::capture_entity_snapshot(
        entity, codecs, version,
    );
    repo.save_snapshot_with_epoch(&snapshot, topology_epoch)
        .await
}

/// Executes an authoritative two-phase entity migration for a single player or NPC using a pooled client connection.
///
/// Delegates directly to [`execute_batch_entity_migration_pooled`] with a single-element slice
/// so single and batch migrations share identical state preservation, donor despawn, and timeout guarantees.
pub async fn execute_entity_migration_pooled(
    pool: &GrpcClientPool,
    sim: Arc<tokio::sync::RwLock<TickSimulation>>,
    guid: Guid,
    target_node_id: u32,
    target_node_addr: &str,
    gateway_addr: Option<&str>,
) -> Result<bool, MigrationError> {
    let report = execute_batch_entity_migration_pooled(
        pool,
        sim,
        std::slice::from_ref(&guid),
        target_node_id,
        target_node_addr,
        gateway_addr,
    )
    .await?;
    Ok(report.success && report.migrated_count == 1)
}

/// Executes an authoritative two-phase entity migration for a single player or NPC.
pub async fn execute_entity_migration(
    sim: Arc<tokio::sync::RwLock<TickSimulation>>,
    guid: Guid,
    target_node_id: u32,
    target_node_addr: &str,
    gateway_addr: Option<&str>,
) -> Result<bool, MigrationError> {
    execute_entity_migration_pooled(
        &GrpcClientPool::default(),
        sim,
        guid,
        target_node_id,
        target_node_addr,
        gateway_addr,
    )
    .await
}

/// Executes an authoritative two-phase batch entity migration for up to 500 entities using a pooled client connection.
pub async fn execute_batch_entity_migration_pooled(
    pool: &GrpcClientPool,
    sim: Arc<tokio::sync::RwLock<TickSimulation>>,
    guids: &[Guid],
    target_node_id: u32,
    target_node_addr: &str,
    gateway_addr: Option<&str>,
) -> Result<BatchMigrationReport, MigrationError> {
    if guids.is_empty() {
        return Ok(BatchMigrationReport {
            success: true,
            total_requested: 0,
            migrated_count: 0,
            error_message: String::new(),
        });
    }

    let (batch_req, session_updates) = {
        let mut sim_guard = sim.write().await;

        // Atomic all-or-nothing lease acquisition pass
        let mut acquired = Vec::with_capacity(guids.len());
        for &guid in guids {
            if !sim_guard.acquire_migration_lease(guid) {
                for &acq in &acquired {
                    sim_guard.release_migration_lease(acq);
                }
                return Err(MigrationError::LeaseConflict(guid));
            }
            acquired.push(guid);
        }

        let mut entity_requests = Vec::with_capacity(guids.len());
        let mut session_routes = Vec::new();
        let last_mig_tick = sim_guard.tick_counter;
        let source_node_id = sim_guard.node_id as u32;

        for &guid in guids {
            let entity_req =
                match export_migrated_entity(&sim_guard, guid, target_node_id, last_mig_tick) {
                    Ok(req) => req,
                    Err(err) => {
                        for &acq in &acquired {
                            sim_guard.release_migration_lease(acq);
                        }
                        return Err(err);
                    }
                };

            if entity_req.session_id != 0 {
                session_routes.push((guid, entity_req.session_id));
            }

            entity_requests.push(entity_req);
        }

        let batch_req = BatchMigrateEntityRequest {
            source_node_id,
            target_node_id,
            topology_epoch: 1,
            entities: entity_requests,
        };

        (batch_req, session_routes)
    };

    let channel = match tokio::time::timeout(
        MIGRATION_RPC_TIMEOUT,
        pool.get_connected_channel(target_node_addr),
    )
    .await
    {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            let mut sim_guard = sim.write().await;
            for &g in guids {
                sim_guard.release_migration_lease(g);
            }
            metrics::counter!("mmo_batch_migration_rollbacks_total").increment(1);
            return Err(MigrationError::ConnectionFailed(e.to_string()));
        }
        Err(_) => {
            pool.invalidate(target_node_addr);
            let mut sim_guard = sim.write().await;
            for &g in guids {
                sim_guard.release_migration_lease(g);
            }
            metrics::counter!("mmo_batch_migration_rollbacks_total").increment(1);
            return Err(MigrationError::ConnectionFailed(
                "Connection to recipient node timed out".to_string(),
            ));
        }
    };

    let mut client = NodeServiceClient::new(channel);

    let resp = match tokio::time::timeout(
        MIGRATION_RPC_TIMEOUT,
        client.migrate_batch_entities(batch_req),
    )
    .await
    {
        Ok(Ok(r)) => r.into_inner(),
        Ok(Err(e)) => {
            pool.invalidate(target_node_addr);
            let mut sim_guard = sim.write().await;
            for &g in guids {
                sim_guard.release_migration_lease(g);
            }
            metrics::counter!("mmo_batch_migration_rollbacks_total").increment(1);
            return Err(MigrationError::RpcFailed(e.to_string()));
        }
        Err(_) => {
            pool.invalidate(target_node_addr);
            let mut sim_guard = sim.write().await;
            for &g in guids {
                sim_guard.release_migration_lease(g);
            }
            metrics::counter!("mmo_batch_migration_rollbacks_total").increment(1);
            return Err(MigrationError::RpcFailed(
                "Migration RPC timed out".to_string(),
            ));
        }
    };

    if !resp.success {
        let mut sim_guard = sim.write().await;
        for &g in guids {
            sim_guard.release_migration_lease(g);
        }
        metrics::counter!("mmo_batch_migration_rollbacks_total").increment(1);
        return Err(MigrationError::RecipientRejected(resp.error_message));
    }

    // POINT OF NO RETURN: Recipient successfully ingested entities.
    // Despawn on the donor node immediately before awaiting Gateway route updates.
    {
        let mut sim_guard = sim.write().await;
        let now = sim_guard.current_time;
        for &guid in guids {
            sim_guard.release_migration_lease(guid);
            sim_guard.kinematic_states.remove(&guid);
            sim_guard.last_migration_ticks.remove(&guid);
            sim_guard.tombstoned_entities.insert(guid, now);
            sim_guard.session_epochs.remove(&guid);
            sim_guard.aoi.unregister_by_guid(guid);
            sim_guard.sectors.clear_rate_limit(guid);
            sim_guard.instances.remove_entity_at(guid, now);
            if let Some((_, sid)) = session_updates.iter().find(|(g, _)| *g == guid) {
                if *sid != 0 {
                    sim_guard.unregister_aoi_observer(*sid);
                }
            }
            if let Some(entity) = sim_guard.entity_store.despawn_by_guid(guid) {
                if !sim_guard.octree.remove(guid, entity.position) {
                    sim_guard.octree.remove_by_guid(guid);
                }
            }
            metrics::counter!("mmo_migration_outbound_total", "status" => "success").increment(1);
        }
        metrics::counter!("mmo_batch_migrations_outbound_total", "status" => "success")
            .increment(1);
    }

    // Step 4: Dispatch bounded gateway batch route updates post-ingestion
    if let Some(gw_addr) = gateway_addr {
        if !session_updates.is_empty() {
            let updates: Vec<RouteUpdateRequest> = session_updates
                .into_iter()
                .map(|(guid, session_id)| RouteUpdateRequest {
                    guid: guid.raw(),
                    session_id,
                    node_address: target_node_addr.to_string(),
                })
                .collect();
            let _ = tokio::time::timeout(MIGRATION_RPC_TIMEOUT, async {
                if let Ok(gw_channel) = pool.get_connected_channel(gw_addr).await {
                    let mut gw_client = GatewayServiceClient::new(gw_channel);
                    let _ = gw_client
                        .update_batch_routes(BatchRouteUpdateRequest { updates })
                        .await;
                }
            })
            .await;
        }
    }

    Ok(BatchMigrationReport {
        success: true,
        total_requested: guids.len(),
        migrated_count: resp.migrated_count as usize,
        error_message: String::new(),
    })
}

/// Executes an authoritative two-phase batch entity migration for up to 500 entities.
pub async fn execute_batch_entity_migration(
    sim: Arc<tokio::sync::RwLock<TickSimulation>>,
    guids: &[Guid],
    target_node_id: u32,
    target_node_addr: &str,
    gateway_addr: Option<&str>,
) -> Result<BatchMigrationReport, MigrationError> {
    execute_batch_entity_migration_pooled(
        &GrpcClientPool::default(),
        sim,
        guids,
        target_node_id,
        target_node_addr,
        gateway_addr,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::BoundingBox3D;

    fn test_bounds() -> BoundingBox3D {
        BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0))
    }

    #[test]
    fn test_ingest_migrated_entity_missing_position_and_out_of_bounds() {
        let mut sim = TickSimulation::new(1, test_bounds());

        // 1. Missing position coordinates -> Err((1, _))
        let req_missing_pos = MigrateEntityRequest {
            guid: 101,
            source_node_id: 2,
            target_node_id: 1,
            position: None,
            velocity: None,
            yaw: 0.0,
            pitch: 0.0,
            last_sequence: 1,
            session_id: 0,
            components: vec![],
            topology_epoch: 1,
            last_migration_tick: 0,
        };
        let res1 = ingest_migrated_entity(&mut sim, &req_missing_pos);
        assert!(res1.is_err());
        let (code1, msg1) = res1.unwrap_err();
        assert_eq!(code1, 1);
        assert!(msg1.contains("Missing position"));

        // 2. Out of bounds coordinates -> Err((2, _))
        let req_out_of_bounds = MigrateEntityRequest {
            guid: 101,
            source_node_id: 2,
            target_node_id: 1,
            position: Some(Vector3 {
                x: 500.0,
                y: 500.0,
                z: 500.0,
            }),
            velocity: None,
            yaw: 0.0,
            pitch: 0.0,
            last_sequence: 1,
            session_id: 0,
            components: vec![],
            topology_epoch: 1,
            last_migration_tick: 0,
        };
        let res2 = ingest_migrated_entity(&mut sim, &req_out_of_bounds);
        assert!(res2.is_err());
        let (code2, msg2) = res2.unwrap_err();
        assert_eq!(code2, 2);
        assert!(msg2.contains("outside recipient node"));
    }

    #[test]
    fn test_ingest_migrated_entity_removes_ghost_and_restores_state() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::from_raw(202);

        // Pre-insert ghost record into ghost store
        let ghost = crate::network::ghost::GhostRecord {
            guid,
            position: (50.0, 50.0, 50.0),
            velocity: (0.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            component_data: vec![],
            last_tick: 10,
            source_node_id: 2,
            local_tick: 0,
        };
        sim.ghost_store.insert_or_update(ghost);
        assert!(sim.ghost_store.contains(guid));

        let req = MigrateEntityRequest {
            guid: guid.raw(),
            source_node_id: 2,
            target_node_id: 1,
            position: Some(Vector3 {
                x: 50.0,
                y: 50.0,
                z: 50.0,
            }),
            velocity: Some(Vector3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            }),
            yaw: 1.57,
            pitch: 0.0,
            last_sequence: 77,
            session_id: 999,
            components: vec![],
            topology_epoch: 1,
            last_migration_tick: 15,
        };

        assert!(ingest_migrated_entity(&mut sim, &req).is_ok());

        // Ghost must be removed
        assert!(!sim.ghost_store.contains(guid));

        // Entity exists in entity store and octree with preserved rotation
        let ent = sim
            .entity_store
            .get_by_guid(guid)
            .expect("migrated entity present");
        assert!((ent.rotation - 1.57).abs() < f32::EPSILON);
        assert!(sim
            .octree
            .query_radius((50.0, 50.0, 50.0), 1.0)
            .contains(&guid));

        // Kinematic tracking state restored with target_pos and sequence
        let kin = sim
            .kinematic_states
            .get(&guid)
            .expect("kinematic state present");
        assert_eq!(kin.last_sequence, 77);
        assert_eq!(kin.last_position, (50.0, 50.0, 50.0));

        // Cooldown tick preserved
        assert_eq!(sim.get_last_migration_tick(guid), Some(15));

        // AoI observer registered for session_id 999
        assert!(sim.aoi.get_observer(999).is_some());
    }

    #[tokio::test]
    async fn test_batch_migration_all_or_nothing_lease_rollback() {
        let sim = Arc::new(tokio::sync::RwLock::new(TickSimulation::new(
            1,
            test_bounds(),
        )));
        let g1 = Guid::from_raw(301);
        let g2 = Guid::from_raw(302);

        {
            let mut guard = sim.write().await;
            guard.entity_store.spawn(g1, (10.0, 10.0, 10.0));
            guard.entity_store.spawn(g2, (20.0, 20.0, 20.0));
            // Pre-acquire lease on g2 to force conflict
            assert!(guard.acquire_migration_lease(g2));
        }

        let pool = GrpcClientPool::new();
        let res = execute_batch_entity_migration_pooled(
            &pool,
            sim.clone(),
            &[g1, g2],
            2,
            "127.0.0.1:50052",
            None,
        )
        .await;

        assert_eq!(res, Err(MigrationError::LeaseConflict(g2)));

        // Verify g1 lease was rolled back (not left acquired)
        let mut guard = sim.write().await;
        assert!(guard.acquire_migration_lease(g1));
    }

    #[tokio::test]
    async fn test_batch_migration_empty_slice_short_circuits() {
        let sim = Arc::new(tokio::sync::RwLock::new(TickSimulation::new(
            1,
            test_bounds(),
        )));
        let pool = GrpcClientPool::new();
        let report =
            execute_batch_entity_migration_pooled(&pool, sim, &[], 2, "127.0.0.1:50052", None)
                .await
                .expect("empty batch succeeds immediately");

        assert_eq!(
            report,
            BatchMigrationReport {
                success: true,
                total_requested: 0,
                migrated_count: 0,
                error_message: String::new(),
            }
        );
    }

    #[derive(Debug, Clone, PartialEq)]
    struct UnregisteredPluginComponent {
        flag: bool,
    }

    #[test]
    fn test_multi_component_plugin_migration_fidelity() {
        use shardspan_gameplay::combat::{CombatPlugin, HealthComponent, StatsComponent};
        use shardspan_gameplay::inventory::{InventoryComponent, InventoryPlugin};

        let mut donor = TickSimulation::new(1, test_bounds());
        donor.add_plugin(Box::new(CombatPlugin));
        donor.add_plugin(Box::new(InventoryPlugin));
        donor.init_plugins();

        let mut recipient = TickSimulation::new(2, test_bounds());
        recipient.add_plugin(Box::new(CombatPlugin));
        recipient.add_plugin(Box::new(InventoryPlugin));
        recipient.init_plugins();

        let guid = Guid::from_raw(701);
        donor.entity_store.spawn(guid, (25.0, 10.0, 30.0));
        {
            let entity = donor.entity_store.get_mut_by_guid(guid).unwrap();
            entity.rotation = 0.75;
            let mut attrs = shardspan_core::AttributeSet::new();
            attrs.add_attribute("energy", 42.5, 0.0, 100.0, 0.0);
            entity.components.add_component(attrs);
            let mut health = HealthComponent::new(100.0, 2.5);
            health.current_hp = 85.0;
            entity.components.add_component(health);
            entity.components.add_component(StatsComponent::new(18, 12));
            entity
                .components
                .add_component(InventoryComponent::new(16, 100.0));
        }

        let req = export_migrated_entity(&donor, guid, 2, 19).expect("export must succeed");
        ingest_migrated_entity(&mut recipient, &req).expect("ingest must succeed");

        let migrated = recipient
            .entity_store
            .get_by_guid(guid)
            .expect("migrated entity present on recipient");
        assert!((migrated.rotation - 0.75).abs() < f32::EPSILON);

        let attrs = migrated
            .components
            .get_component::<shardspan_core::AttributeSet>()
            .expect("core AttributeSet preserved");
        assert_eq!(attrs.get_current("energy"), Some(42.5));

        let health = migrated
            .components
            .get_component::<HealthComponent>()
            .expect("HealthComponent preserved");
        assert_eq!(health.current_hp, 85.0);
        assert_eq!(health.max_hp, 100.0);
        assert_eq!(health.regen_per_sec, 2.5);

        let stats = migrated
            .components
            .get_component::<StatsComponent>()
            .expect("StatsComponent preserved");
        assert_eq!(stats.attack_power, 18);
        assert_eq!(stats.armor, 12);

        let inv = migrated
            .components
            .get_component::<InventoryComponent>()
            .expect("InventoryComponent preserved");
        assert_eq!(inv.slots.len(), 16);
        assert_eq!(inv.max_weight, 100.0);
    }

    #[test]
    fn test_ingest_migrated_entity_rejects_missing_codec_without_spawning() {
        use shardspan_gameplay::combat::{CombatPlugin, HealthComponent};

        let mut donor = TickSimulation::new(1, test_bounds());
        donor.add_plugin(Box::new(CombatPlugin));
        donor.init_plugins();

        // Intentionally omit CombatPlugin on recipient so "health" codec is missing
        let mut recipient = TickSimulation::new(2, test_bounds());

        let guid = Guid::from_raw(702);
        donor.entity_store.spawn(guid, (15.0, 15.0, 15.0));
        donor
            .entity_store
            .get_mut_by_guid(guid)
            .unwrap()
            .components
            .add_component(HealthComponent::new(50.0, 100.0));

        let req = export_migrated_entity(&donor, guid, 2, 5).expect("export must succeed");
        let err = ingest_migrated_entity(&mut recipient, &req)
            .expect_err("recipient without health codec must reject migration");

        assert_eq!(err.0, 4);
        assert!(err.1.contains("health"));
        assert!(
            recipient.entity_store.get_by_guid(guid).is_none(),
            "rejected migration must not leave half-spawned entity in recipient entity_store"
        );
        assert!(
            !recipient
                .octree
                .query_radius((15.0, 15.0, 15.0), 1.0)
                .contains(&guid),
            "rejected migration must not insert entity into recipient octree"
        );
    }

    #[test]
    fn test_export_migrated_entity_rejects_unregistered_component() {
        let mut donor = TickSimulation::new(1, test_bounds());
        let guid = Guid::from_raw(703);
        donor.entity_store.spawn(guid, (10.0, 10.0, 10.0));
        donor
            .entity_store
            .get_mut_by_guid(guid)
            .unwrap()
            .components
            .add_component(UnregisteredPluginComponent { flag: true });

        let err = export_migrated_entity(&donor, guid, 2, 1)
            .expect_err("export must fail when entity holds unregistered component");
        assert_eq!(
            err,
            MigrationError::UnregisteredComponents { guid, count: 1 }
        );
    }

    #[test]
    fn test_validate_migration_codecs_detects_missing_and_unregistered() {
        use shardspan_gameplay::combat::CombatPlugin;

        let mut sim = TickSimulation::new(1, test_bounds());
        assert!(validate_migration_codecs(&sim, &[]).is_ok());

        sim.require_migration_codec("health");
        let err = validate_migration_codecs(&sim, &["stats"])
            .expect_err("missing codecs must be reported");
        assert_eq!(
            err,
            MigrationError::MissingCodecs(vec!["health".to_string(), "stats".to_string()])
        );

        sim.add_plugin(Box::new(CombatPlugin));
        sim.init_plugins();
        assert!(validate_migration_codecs(&sim, &["stats"]).is_ok());

        let guid = Guid::from_raw(704);
        sim.entity_store.spawn(guid, (5.0, 5.0, 5.0));
        sim.entity_store
            .get_mut_by_guid(guid)
            .unwrap()
            .components
            .add_component(UnregisteredPluginComponent { flag: false });
        let unreg_err = validate_migration_codecs(&sim, &[])
            .expect_err("spawned entity with unregistered component must fail validation");
        assert_eq!(
            unreg_err,
            MigrationError::UnregisteredComponents { guid, count: 1 }
        );
    }

    #[tokio::test]
    async fn test_live_migration_snapshot_epoch_prevents_stale_donor_overwrite() {
        let db = shardspan_storage::Database::connect_memory().await.unwrap();
        let repo = shardspan_storage::CharacterRepository::new(db);

        let mut donor = TickSimulation::new(1, test_bounds());
        let mut recipient = TickSimulation::new(2, test_bounds());
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        recipient.set_snapshot_sender(tx);

        let guid = Guid::from_raw(801);
        donor.entity_store.spawn(guid, (10.0, 10.0, 10.0));
        let donor_tick = 500;
        let donor_epoch = 1;
        let donor_entity = donor.entity_store.get_by_guid(guid).unwrap();
        assert!(persist_migrated_entity_snapshot(
            &repo,
            donor_entity,
            &donor.codecs,
            donor_epoch,
            donor_tick,
        )
        .await
        .unwrap());

        // Export from donor at tick 500 and move entity to new position on recipient at epoch 2
        let mut req = export_migrated_entity(&donor, guid, 2, donor_tick).unwrap();
        req.position = Some(Vector3 {
            x: 42.0,
            y: 10.0,
            z: 24.0,
        });
        req.topology_epoch = 2;

        ingest_migrated_entity(&mut recipient, &req).expect("ingest must succeed");

        // Recipient enqueued a post-migration snapshot with version strictly > donor_tick
        let queued = rx
            .try_recv()
            .expect("recipient should enqueue post-migration snapshot");
        assert_eq!(queued.guid, guid);
        assert!(queued.version > donor_tick);

        // Recipient persists authoritative state at epoch 2 (even with low local tick version = 1)
        let recipient_entity = recipient.entity_store.get_by_guid(guid).unwrap();
        assert!(
            persist_migrated_entity_snapshot(&repo, recipient_entity, &recipient.codecs, 2, 1,)
                .await
                .unwrap()
        );

        // Delayed donor write at epoch 1 (even with version 999) must NOT overwrite recipient state
        let delayed_donor = shardspan_storage::EntitySnapshot {
            guid: guid.raw(),
            position: (10.0, 10.0, 10.0),
            rotation: 0.0,
            attributes: serde_json::json!({}),
            state_blob: None,
            version: 999,
            timestamp: 9999,
        };
        assert!(!repo
            .save_snapshot_with_epoch(&delayed_donor, donor_epoch)
            .await
            .unwrap());

        let (persisted, persisted_epoch) = repo
            .get_snapshot_with_epoch(guid.raw())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(persisted_epoch, 2);
        assert_eq!(persisted.position, (42.0, 10.0, 24.0));
    }
}
