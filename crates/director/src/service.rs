//! Director gRPC Service Implementation.
//!
//! Implements the `DirectorService` trait handling node registrations,
//! heartbeats, telemetry aggregation, and split command execution.

use std::sync::Arc;
use tokio::sync::RwLock;
use tonic::{Request, Response, Status};

use shardspan_core::BoundingBox3D;
use shardspan_schema::cluster::director_service_server::DirectorService;
use shardspan_schema::cluster::{
    BoundingBox, CreateInstanceRequest, CreateInstanceResponse, DeregisterGatewayRequest,
    DeregisterGatewayResponse, DeregisterNodeRequest, DeregisterNodeResponse,
    GatewayHeartbeatRequest, GatewayHeartbeatResponse, HeartbeatRequest, HeartbeatResponse,
    InstanceHeartbeatRequest, InstanceHeartbeatResponse, IssueRealmTransferClaimRequest,
    IssueRealmTransferClaimResponse, PartitionAssignment, RegisterGatewayRequest,
    RegisterGatewayResponse, RegisterNodeRequest, RegisterNodeResponse, SplitReportRequest,
    SplitReportResponse, TerminateInstanceRequest, TerminateInstanceResponse, Vector3,
    VerifyRealmTransferClaimRequest, VerifyRealmTransferClaimResponse,
};

use crate::coordinator::GlobalOctreeCoordinator;
use crate::federation::{RealmFederationAuthority, RealmTransferClaim};
use crate::instance::InstanceRegistry;
use crate::registry::{GatewayDescriptor, GatewayRegistry, NodeRegistry};

/// Converts a protobuf `BoundingBox` into a core `BoundingBox3D`.
pub fn proto_bbox_to_bounding_box_3d(bbox: &BoundingBox) -> Option<BoundingBox3D> {
    let min = bbox.min.as_ref()?;
    let max = bbox.max.as_ref()?;
    if !min.x.is_finite()
        || !min.y.is_finite()
        || !min.z.is_finite()
        || !max.x.is_finite()
        || !max.y.is_finite()
        || !max.z.is_finite()
        || min.x > max.x
        || min.y > max.y
        || min.z > max.z
    {
        return None;
    }
    Some(BoundingBox3D::new(
        (min.x, min.y, min.z),
        (max.x, max.y, max.z),
    ))
}

/// Converts a core `BoundingBox3D` into a protobuf `BoundingBox`.
pub fn bounding_box_3d_to_proto(bbox: &BoundingBox3D) -> BoundingBox {
    BoundingBox {
        min: Some(Vector3 {
            x: bbox.min.0,
            y: bbox.min.1,
            z: bbox.min.2,
        }),
        max: Some(Vector3 {
            x: bbox.max.0,
            y: bbox.max.1,
            z: bbox.max.2,
        }),
    }
}

fn partitions_to_proto(
    coord: &GlobalOctreeCoordinator,
    reg: &NodeRegistry,
) -> Vec<PartitionAssignment> {
    coord
        .collect_partitions(reg)
        .into_iter()
        .map(|(bounds, node_id, node_address)| PartitionAssignment {
            bounds: Some(bounding_box_3d_to_proto(&bounds)),
            node_id,
            node_address,
        })
        .collect()
}

/// Implementation of the `DirectorService` gRPC interface.
#[derive(Clone)]
pub struct DirectorServiceImpl {
    pub registry: Arc<RwLock<NodeRegistry>>,
    pub coordinator: Arc<RwLock<GlobalOctreeCoordinator>>,
    pub gateway_registry: Arc<RwLock<GatewayRegistry>>,
    pub instance_registry: Arc<RwLock<InstanceRegistry>>,
    pub federation_authority: Arc<RwLock<RealmFederationAuthority>>,
    pub fallback_gateway_addr: String,
}

impl DirectorServiceImpl {
    /// Initializes `fallback_gateway_addr` from `GATEWAY_GRPC_ADDR` environment variable,
    /// falling back to `"http://127.0.0.1:50050"` when absent or empty.
    pub fn fallback_gateway_addr_from_env() -> String {
        std::env::var("GATEWAY_GRPC_ADDR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "http://127.0.0.1:50050".to_string())
    }

    /// Initializes `RealmFederationAuthority` from `REALM_ID` and `FEDERATION_HMAC_SECRET`
    /// environment variables. Generates an ephemeral cryptographically random 32-byte key
    /// with a prominent warning when `FEDERATION_HMAC_SECRET` is unset or shorter than 16 bytes.
    pub fn federation_authority_from_env() -> RealmFederationAuthority {
        use ring::rand::SecureRandom;

        let realm_id = std::env::var("REALM_ID")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "realm-default".to_string());
        let secret = match std::env::var("FEDERATION_HMAC_SECRET") {
            Ok(s) if s.len() >= 16 => s.into_bytes(),
            other => {
                let reason = match other {
                    Ok(_) => "shorter than 16 bytes",
                    Err(_) => "unset",
                };
                tracing::warn!(
                    realm_id = %realm_id,
                    "FEDERATION_HMAC_SECRET is {reason}; generating an ephemeral 32-byte random HMAC key. Cross-cluster realm transfer tokens will not verify across restarts or independent director instances."
                );
                let mut key = vec![0u8; 32];
                ring::rand::SystemRandom::new()
                    .fill(&mut key)
                    .expect("CSPRNG failure generating federation HMAC secret");
                key
            }
        };
        RealmFederationAuthority::new(realm_id, secret).expect("valid federation authority")
    }

    /// Creates a new `DirectorServiceImpl` with shared registry, coordinator, and default registries.
    pub fn new(
        registry: Arc<RwLock<NodeRegistry>>,
        coordinator: Arc<RwLock<GlobalOctreeCoordinator>>,
    ) -> Self {
        let auth = Self::federation_authority_from_env();
        Self {
            registry,
            coordinator,
            gateway_registry: Arc::new(RwLock::new(GatewayRegistry::new())),
            instance_registry: Arc::new(RwLock::new(InstanceRegistry::new())),
            federation_authority: Arc::new(RwLock::new(auth)),
            fallback_gateway_addr: Self::fallback_gateway_addr_from_env(),
        }
    }

    /// Creates a new `DirectorServiceImpl` with explicit gateway registry.
    pub fn with_gateway_registry(
        registry: Arc<RwLock<NodeRegistry>>,
        coordinator: Arc<RwLock<GlobalOctreeCoordinator>>,
        gateway_registry: Arc<RwLock<GatewayRegistry>>,
    ) -> Self {
        let auth = Self::federation_authority_from_env();
        Self {
            registry,
            coordinator,
            gateway_registry,
            instance_registry: Arc::new(RwLock::new(InstanceRegistry::new())),
            federation_authority: Arc::new(RwLock::new(auth)),
            fallback_gateway_addr: Self::fallback_gateway_addr_from_env(),
        }
    }

    /// Creates a `DirectorServiceImpl` with all explicit components.
    pub fn with_all_components(
        registry: Arc<RwLock<NodeRegistry>>,
        coordinator: Arc<RwLock<GlobalOctreeCoordinator>>,
        gateway_registry: Arc<RwLock<GatewayRegistry>>,
        instance_registry: Arc<RwLock<InstanceRegistry>>,
        federation_authority: Arc<RwLock<RealmFederationAuthority>>,
    ) -> Self {
        Self {
            registry,
            coordinator,
            gateway_registry,
            instance_registry,
            federation_authority,
            fallback_gateway_addr: Self::fallback_gateway_addr_from_env(),
        }
    }

    /// Creates a `DirectorServiceImpl` with default empty registry, world coordinator, and gateway registry.
    pub fn default_service() -> Self {
        let auth = Self::federation_authority_from_env();
        Self {
            registry: Arc::new(RwLock::new(NodeRegistry::new())),
            coordinator: Arc::new(RwLock::new(GlobalOctreeCoordinator::default())),
            gateway_registry: Arc::new(RwLock::new(GatewayRegistry::new())),
            instance_registry: Arc::new(RwLock::new(InstanceRegistry::new())),
            federation_authority: Arc::new(RwLock::new(auth)),
            fallback_gateway_addr: Self::fallback_gateway_addr_from_env(),
        }
    }

    /// Checks for dead/unresponsive simulation nodes after `timeout`, evicting them from the registry,
    /// evicting all instances allocated on them, and immediately reassigning their orphaned spatial partitions to surviving nodes.
    ///
    /// Maintains strict lock acquisition hierarchy (`instance_registry` -> `registry` -> `coordinator`) to prevent deadlocks.
    pub async fn check_and_recover_dead_nodes(
        &self,
        timeout: std::time::Duration,
    ) -> Vec<crate::coordinator::PartitionRecoveryEvent> {
        // Enforce strict global lock order: instance_registry -> registry -> coordinator
        let mut inst_reg = self.instance_registry.write().await;
        let mut reg = self.registry.write().await;

        let dead_addrs: std::collections::HashMap<u32, String> = reg
            .active_nodes()
            .into_iter()
            .map(|n| (n.node_id, n.listen_addr.clone()))
            .collect();

        let dead_nodes = reg.check_dead_nodes(timeout);

        if dead_nodes.is_empty() {
            metrics::gauge!("mmo_director_active_nodes").set(reg.len() as f64);
            metrics::gauge!("mmo_director_active_instances").set(inst_reg.len() as f64);
            return Vec::new();
        }

        eprintln!("[Director] Dead node(s) detected: {:?}", dead_nodes);

        // Evict instances on dead nodes to prevent routing to dead instances
        let evicted_instances = inst_reg.evict_instances_on_nodes(&dead_nodes);
        if !evicted_instances.is_empty() {
            eprintln!(
                "[Director] Evicted {} orphaned instances on dead nodes: {:?}",
                evicted_instances.len(),
                evicted_instances
                    .iter()
                    .map(|i| i.instance_id)
                    .collect::<Vec<_>>()
            );
            metrics::counter!("mmo_director_orphaned_instances_evicted_total")
                .increment(evicted_instances.len() as u64);
        }

        let mut coord = self.coordinator.write().await;
        let events = coord.recover_orphaned_partitions(&dead_nodes, &dead_addrs, &mut reg);
        if !events.is_empty() {
            metrics::counter!("mmo_director_partition_recoveries_total")
                .increment(events.len() as u64);
            metrics::gauge!("mmo_director_topology_epoch").set(coord.topology_epoch() as f64);
        }
        metrics::gauge!("mmo_director_active_nodes").set(reg.len() as f64);
        metrics::gauge!("mmo_director_active_instances").set(inst_reg.len() as f64);
        events
    }

    /// Scans for and reaps idle instances across all simulation nodes.
    pub async fn reap_idle_instances(&self) -> usize {
        let mut inst_reg = self.instance_registry.write().await;
        let reaped = inst_reg.reap_idle_instances();
        let count = reaped.len();
        if count > 0 {
            metrics::counter!("mmo_director_idle_instances_reaped_total").increment(count as u64);
        }
        metrics::gauge!("mmo_director_active_instances").set(inst_reg.len() as f64);
        count
    }

    /// Checks for stale/unresponsive edge gateways after `timeout`, marking them `Offline`.
    pub async fn check_and_recover_stale_gateways(
        &self,
        timeout: std::time::Duration,
    ) -> Vec<String> {
        let mut reg = self.gateway_registry.write().await;
        let stale = reg.remove_stale_gateways(timeout);
        metrics::gauge!("mmo_director_active_gateways").set(reg.get_active_gateways().len() as f64);
        stale
    }

    /// Resolves active gateway gRPC endpoints from `GatewayRegistry`, falling back to `fallback_gateway_addr`
    /// when no active gateways are dynamically registered.
    pub async fn resolve_gateway_endpoints(&self, fallback_gateway_addr: &str) -> Vec<String> {
        let active_gateways = self.gateway_registry.read().await.get_active_gateways();
        if !active_gateways.is_empty() {
            active_gateways
                .into_iter()
                .map(|g| {
                    if g.grpc_addr.starts_with("http://") || g.grpc_addr.starts_with("https://") {
                        g.grpc_addr
                    } else {
                        format!("http://{}", g.grpc_addr)
                    }
                })
                .collect()
        } else if !fallback_gateway_addr.trim().is_empty() {
            let trimmed = fallback_gateway_addr.trim();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                vec![trimmed.to_string()]
            } else {
                vec![format!("http://{trimmed}")]
            }
        } else {
            Vec::new()
        }
    }

    /// Broadcasts `ReassignNodeRoutesRequest` concurrently across all active gateways (or fallback)
    /// with a bounded 2-second timeout per gateway. Returns the number of gateways that succeeded.
    pub async fn broadcast_route_reassignments(
        &self,
        recovery_events: &[crate::coordinator::PartitionRecoveryEvent],
        fallback_gateway_addr: &str,
    ) -> usize {
        if recovery_events.is_empty() {
            return 0;
        }

        let targets = self.resolve_gateway_endpoints(fallback_gateway_addr).await;
        let requests: Vec<shardspan_schema::cluster::ReassignNodeRoutesRequest> = recovery_events
            .iter()
            .map(|ev| shardspan_schema::cluster::ReassignNodeRoutesRequest {
                dead_node_address: ev.previous_node_address.clone(),
                new_node_address: ev.new_node_address.clone(),
            })
            .collect();

        let mut join_handles = Vec::with_capacity(targets.len());
        for target in targets {
            let reqs = requests.clone();
            join_handles.push(tokio::spawn(async move {
                let res = tokio::time::timeout(std::time::Duration::from_secs(2), async move {
                    let mut client =
                        shardspan_schema::cluster::gateway_service_client::GatewayServiceClient::connect(
                            target.clone(),
                        )
                        .await
                        .ok()?;
                    for req in reqs {
                        let dead_addr = req.dead_node_address.clone();
                        let new_addr = req.new_node_address.clone();
                        let resp = client.reassign_node_routes(req).await.ok()?;
                        eprintln!(
                            "[Director] Propagated route reassignment to {target}: {dead_addr} -> {new_addr} ({} routes updated)",
                            resp.into_inner().reassigned_count
                        );
                    }
                    Some(())
                })
                .await;

                matches!(res, Ok(Some(())))
            }));
        }

        let mut succeeded = 0;
        for handle in join_handles {
            if let Ok(true) = handle.await {
                succeeded += 1;
            }
        }
        succeeded
    }
}

#[tonic::async_trait]
impl DirectorService for DirectorServiceImpl {
    async fn register_node(
        &self,
        request: Request<RegisterNodeRequest>,
    ) -> Result<Response<RegisterNodeResponse>, Status> {
        let req = request.into_inner();

        let mut assigned_bounds = Vec::new();
        let mut parsed_bounds = None;
        if let Some(ref bounds_proto) = req.bounds {
            if let Some(bbox) = proto_bbox_to_bounding_box_3d(bounds_proto) {
                assigned_bounds.push(bbox);
                parsed_bounds = Some(bbox);
            }
        }

        let mut reg = self.registry.write().await;
        let assigned_node_id =
            reg.register_node_with_id(req.node_id, req.listen_addr, assigned_bounds);

        let mut coord = self.coordinator.write().await;
        if let Some(bbox) = parsed_bounds {
            coord.assign_or_map_node_bounds_with_registry(assigned_node_id, bbox, Some(&mut reg));
        } else {
            coord.assign_initial_node(assigned_node_id);
        }
        let topology_epoch = coord.topology_epoch();

        metrics::gauge!("mmo_director_active_nodes").set(reg.len() as f64);
        metrics::gauge!("mmo_director_topology_epoch").set(topology_epoch as f64);

        Ok(Response::new(RegisterNodeResponse {
            success: true,
            message: "Simulation node registered successfully".to_string(),
            assigned_node_id,
            topology_epoch,
        }))
    }

    async fn heartbeat(
        &self,
        request: Request<HeartbeatRequest>,
    ) -> Result<Response<HeartbeatResponse>, Status> {
        let req = request.into_inner();

        let mut reg = self.registry.write().await;
        let acknowledged = reg.record_heartbeat(&req);

        let mut coord = self.coordinator.write().await;

        metrics::gauge!("mmo_director_active_nodes").set(reg.len() as f64);

        if acknowledged {
            let should_split =
                coord.evaluate_heartbeat(req.node_id, req.entity_count, req.tick_duration_ms);
            if !should_split {
                let merged = coord.evaluate_and_merge_underloaded(&mut reg);
                for (bounds, target_node_id) in merged {
                    println!(
                        "[Director] Auto-merged underloaded branch {:?} onto node {} (epoch={})",
                        bounds,
                        target_node_id,
                        coord.topology_epoch()
                    );
                }
            }
            let topology_epoch = coord.topology_epoch();
            metrics::gauge!("mmo_director_topology_epoch").set(topology_epoch as f64);
            let partitions = partitions_to_proto(&coord, &reg);
            Ok(Response::new(HeartbeatResponse {
                acknowledged: true,
                should_split,
                topology_epoch,
                partitions,
            }))
        } else if reg.is_evicted(req.node_id) {
            let topology_epoch = coord.topology_epoch();
            metrics::gauge!("mmo_director_topology_epoch").set(topology_epoch as f64);
            metrics::counter!("mmo_director_node_fenced_total").increment(1);
            Err(Status::failed_precondition(format!(
                "Node {} is evicted from director topology (node fenced to prevent split-brain simulation)",
                req.node_id
            )))
        } else {
            let topology_epoch = coord.topology_epoch();
            metrics::gauge!("mmo_director_topology_epoch").set(topology_epoch as f64);
            metrics::counter!("mmo_director_node_reregister_required_total").increment(1);
            Ok(Response::new(HeartbeatResponse {
                acknowledged: false,
                should_split: false,
                topology_epoch,
                partitions: Vec::new(),
            }))
        }
    }

    async fn report_split(
        &self,
        request: Request<SplitReportRequest>,
    ) -> Result<Response<SplitReportResponse>, Status> {
        let req = request.into_inner();

        let orig_proto = req.original_bounds.ok_or_else(|| {
            Status::invalid_argument("SplitReportRequest requires original_bounds")
        })?;

        let original_bounds = proto_bbox_to_bounding_box_3d(&orig_proto)
            .ok_or_else(|| Status::invalid_argument("Invalid coordinates in original_bounds"))?;
        if let Err(e) = crate::instance::validate_instance_bounds(&original_bounds) {
            return Err(Status::invalid_argument(format!(
                "Invalid original_bounds: {e}"
            )));
        }

        let mut child_bounds = Vec::new();
        for cb in &req.child_bounds {
            let bbox = proto_bbox_to_bounding_box_3d(cb)
                .ok_or_else(|| Status::invalid_argument("Invalid coordinates in child_bounds"))?;
            if let Err(e) = crate::instance::validate_instance_bounds(&bbox) {
                return Err(Status::invalid_argument(format!(
                    "Invalid child_bounds: {e}"
                )));
            }
            child_bounds.push(bbox);
        }

        let mut reg = self.registry.write().await;
        let mut coord = self.coordinator.write().await;

        let assigned_node_ids =
            coord.handle_split(req.node_id, original_bounds, child_bounds, &mut reg);
        let assigned_node_addresses: Vec<String> = assigned_node_ids
            .iter()
            .map(|&id| {
                crate::coordinator::fallback_node_addr(
                    id,
                    reg.get_node(id).map(|n| n.listen_addr.as_str()),
                )
            })
            .collect();
        let partitions = partitions_to_proto(&coord, &reg);
        let topology_epoch = coord.topology_epoch();

        metrics::gauge!("mmo_director_topology_epoch").set(topology_epoch as f64);

        Ok(Response::new(SplitReportResponse {
            acknowledged: true,
            assigned_node_ids,
            topology_epoch,
            assigned_node_addresses,
            partitions,
        }))
    }

    async fn register_gateway(
        &self,
        request: Request<RegisterGatewayRequest>,
    ) -> Result<Response<RegisterGatewayResponse>, Status> {
        let req = request.into_inner();
        if req.gateway_id.is_empty() {
            return Err(Status::invalid_argument("gateway_id cannot be empty"));
        }

        let desc = GatewayDescriptor::new(
            req.gateway_id.clone(),
            req.region,
            req.listen_addr,
            req.grpc_addr,
            req.probe_addr,
            req.capacity,
        );

        let mut reg = self.gateway_registry.write().await;
        reg.register_gateway(desc);
        metrics::gauge!("mmo_director_active_gateways").set(reg.get_active_gateways().len() as f64);

        Ok(Response::new(RegisterGatewayResponse {
            success: true,
            error_message: String::new(),
            heartbeat_interval_ms: 1000,
        }))
    }

    async fn gateway_heartbeat(
        &self,
        request: Request<GatewayHeartbeatRequest>,
    ) -> Result<Response<GatewayHeartbeatResponse>, Status> {
        let req = request.into_inner();
        let acknowledged = {
            let mut reg = self.gateway_registry.write().await;
            let ack = reg.update_heartbeat(
                &req.gateway_id,
                req.active_sessions,
                req.cpu_percent,
                req.memory_percent,
            );
            metrics::gauge!("mmo_director_active_gateways")
                .set(reg.get_active_gateways().len() as f64);
            ack
        };

        // Enforce strict lock acquisition order: registry -> coordinator
        let reg = self.registry.read().await;
        let coord = self.coordinator.read().await;
        let topology_epoch = coord.topology_epoch();
        let partitions = partitions_to_proto(&coord, &reg);

        Ok(Response::new(GatewayHeartbeatResponse {
            acknowledged,
            should_drain: false,
            topology_epoch,
            partitions,
        }))
    }

    async fn create_instance(
        &self,
        request: Request<CreateInstanceRequest>,
    ) -> Result<Response<CreateInstanceResponse>, Status> {
        let req = request.into_inner();
        let bounds = match req.bounds.as_ref().and_then(proto_bbox_to_bounding_box_3d) {
            Some(b) => b,
            None => {
                return Ok(Response::new(CreateInstanceResponse {
                    success: false,
                    error_message: "Missing or invalid bounding box".to_string(),
                    instance_id: req.instance_id,
                    assigned_node_id: 0,
                    node_address: String::new(),
                }));
            }
        };

        // Enforce lock order: instance_registry -> registry
        let mut inst_reg = self.instance_registry.write().await;
        let reg = self.registry.read().await;

        match inst_reg.allocate_instance(
            req.instance_id,
            req.template_id,
            bounds,
            req.idle_timeout_seconds,
            req.preferred_node_id,
            &reg,
        ) {
            Ok(desc) => {
                let node_addr = reg
                    .get_node(desc.assigned_node_id)
                    .map(|n| n.listen_addr.clone())
                    .unwrap_or_default();
                metrics::counter!("mmo_director_instances_created_total").increment(1);
                metrics::gauge!("mmo_director_active_instances").set(inst_reg.len() as f64);

                Ok(Response::new(CreateInstanceResponse {
                    success: true,
                    error_message: String::new(),
                    instance_id: desc.instance_id,
                    assigned_node_id: desc.assigned_node_id,
                    node_address: node_addr,
                }))
            }
            Err(e) => Ok(Response::new(CreateInstanceResponse {
                success: false,
                error_message: e.to_string(),
                instance_id: req.instance_id,
                assigned_node_id: 0,
                node_address: String::new(),
            })),
        }
    }

    async fn terminate_instance(
        &self,
        request: Request<TerminateInstanceRequest>,
    ) -> Result<Response<TerminateInstanceResponse>, Status> {
        let req = request.into_inner();
        let mut inst_reg = self.instance_registry.write().await;
        let terminated = inst_reg.terminate_instance(req.instance_id);
        metrics::gauge!("mmo_director_active_instances").set(inst_reg.len() as f64);

        if terminated.is_some() {
            metrics::counter!("mmo_director_instances_terminated_total").increment(1);
            Ok(Response::new(TerminateInstanceResponse {
                success: true,
                error_message: String::new(),
            }))
        } else {
            Ok(Response::new(TerminateInstanceResponse {
                success: false,
                error_message: format!("Instance {} not found", req.instance_id),
            }))
        }
    }

    async fn instance_heartbeat(
        &self,
        request: Request<InstanceHeartbeatRequest>,
    ) -> Result<Response<InstanceHeartbeatResponse>, Status> {
        let req = request.into_inner();
        let mut inst_reg = self.instance_registry.write().await;

        match inst_reg.record_heartbeat(
            req.instance_id,
            req.player_count,
            req.total_entity_count,
            req.is_idle,
        ) {
            Ok(should_terminate) => Ok(Response::new(InstanceHeartbeatResponse {
                acknowledged: true,
                should_terminate,
            })),
            Err(_) => Ok(Response::new(InstanceHeartbeatResponse {
                acknowledged: false,
                should_terminate: false,
            })),
        }
    }

    async fn issue_realm_transfer_claim(
        &self,
        request: Request<IssueRealmTransferClaimRequest>,
    ) -> Result<Response<IssueRealmTransferClaimResponse>, Status> {
        let req = request.into_inner();
        let raw_ttl_ms = if req.ttl_ms == 0 { 60_000 } else { req.ttl_ms };
        let ttl = std::time::Duration::from_millis(raw_ttl_ms.min(86_400_000));

        let mut auth = self.federation_authority.write().await;
        let claim = auth.issue_claim(req.guid, &req.target_realm_id, req.session_epoch, ttl);
        metrics::counter!("mmo_director_realm_transfer_claims_issued_total").increment(1);

        Ok(Response::new(IssueRealmTransferClaimResponse {
            success: true,
            error_message: String::new(),
            nonce: claim.nonce,
            expires_at_epoch_ms: claim.expires_at_epoch_ms,
            signature: claim.signature,
        }))
    }

    async fn verify_realm_transfer_claim(
        &self,
        request: Request<VerifyRealmTransferClaimRequest>,
    ) -> Result<Response<VerifyRealmTransferClaimResponse>, Status> {
        let req = request.into_inner();
        let claim = RealmTransferClaim {
            guid: req.guid,
            source_realm_id: req.source_realm_id,
            target_realm_id: req.target_realm_id,
            session_epoch: req.session_epoch,
            nonce: req.nonce,
            expires_at_epoch_ms: req.expires_at_epoch_ms,
            signature: req.signature,
        };

        let mut auth = self.federation_authority.write().await;
        match auth.verify_and_redeem_claim(&claim) {
            Ok(()) => {
                metrics::counter!("mmo_director_realm_transfer_claims_verified_total").increment(1);
                Ok(Response::new(VerifyRealmTransferClaimResponse {
                    valid: true,
                    error_message: String::new(),
                }))
            }
            Err(e) => {
                metrics::counter!("mmo_director_realm_transfer_claims_rejected_total").increment(1);
                Ok(Response::new(VerifyRealmTransferClaimResponse {
                    valid: false,
                    error_message: e.to_string(),
                }))
            }
        }
    }

    async fn deregister_node(
        &self,
        request: Request<DeregisterNodeRequest>,
    ) -> Result<Response<DeregisterNodeResponse>, Status> {
        let req = request.into_inner();
        if req.node_id == 0 {
            return Err(Status::invalid_argument(
                "node_id must be greater than zero",
            ));
        }

        // Enforce strict global lock order: instance_registry -> registry -> coordinator
        let mut inst_reg = self.instance_registry.write().await;
        let mut reg = self.registry.write().await;

        let dereg_addr = reg.get_node(req.node_id).map(|n| n.listen_addr.clone());
        let mut dead_addrs = std::collections::HashMap::new();
        if let Some(ref addr) = dereg_addr {
            dead_addrs.insert(req.node_id, addr.clone());
        }

        let removed = reg.deregister_node(req.node_id);
        if removed.is_none() {
            return Ok(Response::new(DeregisterNodeResponse { success: false }));
        }

        let dead_nodes = vec![req.node_id];
        let evicted = inst_reg.evict_instances_on_nodes(&dead_nodes);
        if !evicted.is_empty() {
            metrics::counter!("mmo_director_orphaned_instances_evicted_total")
                .increment(evicted.len() as u64);
        }

        let mut coord = self.coordinator.write().await;
        let events = coord.recover_orphaned_partitions(&dead_nodes, &dead_addrs, &mut reg);
        if !events.is_empty() {
            metrics::counter!("mmo_director_partition_recoveries_total")
                .increment(events.len() as u64);
            metrics::gauge!("mmo_director_topology_epoch").set(coord.topology_epoch() as f64);
        }

        metrics::gauge!("mmo_director_active_nodes").set(reg.len() as f64);
        metrics::gauge!("mmo_director_active_instances").set(inst_reg.len() as f64);

        drop(coord);
        drop(reg);
        drop(inst_reg);

        if !events.is_empty() {
            self.broadcast_route_reassignments(&events, &self.fallback_gateway_addr)
                .await;
        }

        println!(
            "[Director] Node {} cleanly deregistered; recovered {} partitions, evicted {} instances",
            req.node_id,
            events.len(),
            evicted.len()
        );

        Ok(Response::new(DeregisterNodeResponse { success: true }))
    }

    async fn deregister_gateway(
        &self,
        request: Request<DeregisterGatewayRequest>,
    ) -> Result<Response<DeregisterGatewayResponse>, Status> {
        let req = request.into_inner();
        let gateway_id = req.gateway_id.trim();
        if gateway_id.is_empty() {
            return Err(Status::invalid_argument("gateway_id cannot be empty"));
        }

        let mut gw_reg = self.gateway_registry.write().await;
        let removed = gw_reg.deregister_gateway(gateway_id);
        let success = removed.is_some();
        if success {
            metrics::gauge!("mmo_director_active_gateways")
                .set(gw_reg.get_active_gateways().len() as f64);
            println!("[Director] Gateway '{gateway_id}' cleanly deregistered");
        }

        Ok(Response::new(DeregisterGatewayResponse { success }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bbox_proto_conversions() {
        let original = BoundingBox3D::new((-50.0, -25.0, 0.0), (50.0, 25.0, 100.0));
        let proto = bounding_box_3d_to_proto(&original);

        let roundtrip = proto_bbox_to_bounding_box_3d(&proto).expect("roundtrip should succeed");
        assert_eq!(original, roundtrip);

        // Missing min/max
        let invalid_proto = BoundingBox {
            min: None,
            max: None,
        };
        assert!(proto_bbox_to_bounding_box_3d(&invalid_proto).is_none());

        // NaN coordinates
        let nan_proto = BoundingBox {
            min: Some(Vector3 {
                x: f32::NAN,
                y: 0.0,
                z: 0.0,
            }),
            max: Some(Vector3 {
                x: 10.0,
                y: 10.0,
                z: 10.0,
            }),
        };
        assert!(proto_bbox_to_bounding_box_3d(&nan_proto).is_none());

        // Inverted min/max (min.x > max.x)
        let inverted_proto = BoundingBox {
            min: Some(Vector3 {
                x: 20.0,
                y: 0.0,
                z: 0.0,
            }),
            max: Some(Vector3 {
                x: 10.0,
                y: 10.0,
                z: 10.0,
            }),
        };
        assert!(proto_bbox_to_bounding_box_3d(&inverted_proto).is_none());
    }

    #[tokio::test]
    async fn test_service_register_node() {
        let service = DirectorServiceImpl::default_service();

        let req = Request::new(RegisterNodeRequest {
            node_id: 0,
            listen_addr: "127.0.0.1:50051".to_string(),
            bounds: Some(bounding_box_3d_to_proto(&BoundingBox3D::new(
                (0.0, 0.0, 0.0),
                (100.0, 100.0, 100.0),
            ))),
        });

        let resp = service.register_node(req).await.unwrap().into_inner();
        assert!(resp.success);
        assert_eq!(resp.assigned_node_id, 1);

        // Second node
        let req2 = Request::new(RegisterNodeRequest {
            node_id: 0,
            listen_addr: "127.0.0.1:50052".to_string(),
            bounds: None,
        });
        let resp2 = service.register_node(req2).await.unwrap().into_inner();
        assert!(resp2.success);
        assert_eq!(resp2.assigned_node_id, 2);

        // Verify registry contains both nodes
        let reg = service.registry.read().await;
        assert_eq!(reg.len(), 2);
    }

    #[tokio::test]
    async fn test_service_heartbeat() {
        let service = DirectorServiceImpl::default_service();

        // Register node
        let reg_req = Request::new(RegisterNodeRequest {
            node_id: 1,
            listen_addr: "127.0.0.1:50051".to_string(),
            bounds: None,
        });
        service.register_node(reg_req).await.unwrap();

        // Normal heartbeat (< 50 entities) -> should_split = false
        let hb1 = Request::new(HeartbeatRequest {
            node_id: 1,
            tick_rate: 20.0,
            entity_count: 30,
            cpu_percent: 10.0,
            memory_bytes: 1024,
            timestamp: 1000,
            tick_duration_ms: 12.0,
            entity_centroid: None,
        });
        let resp1 = service.heartbeat(hb1).await.unwrap().into_inner();
        assert!(resp1.acknowledged);
        assert!(!resp1.should_split);

        // High load heartbeat (>= 50 entities) -> should_split = true
        let hb2 = Request::new(HeartbeatRequest {
            node_id: 1,
            tick_rate: 20.0,
            entity_count: 55,
            cpu_percent: 45.0,
            memory_bytes: 2048,
            timestamp: 2000,
            tick_duration_ms: 15.0,
            entity_centroid: None,
        });
        let resp2 = service.heartbeat(hb2).await.unwrap().into_inner();
        assert!(resp2.acknowledged);
        assert!(resp2.should_split);

        // Heartbeat for unknown (non-evicted) node -> acknowledged = false (prompts re-registration)
        let hb_unknown = Request::new(HeartbeatRequest {
            node_id: 999,
            tick_rate: 20.0,
            entity_count: 10,
            cpu_percent: 5.0,
            memory_bytes: 1024,
            timestamp: 3000,
            tick_duration_ms: 5.0,
            entity_centroid: None,
        });
        let resp_unknown = service.heartbeat(hb_unknown).await.unwrap().into_inner();
        assert!(!resp_unknown.acknowledged);
        assert!(!resp_unknown.should_split);
    }

    #[tokio::test]
    async fn test_service_report_split() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));
        let service = DirectorServiceImpl::new(
            Arc::new(RwLock::new(NodeRegistry::new())),
            Arc::new(RwLock::new(GlobalOctreeCoordinator::new(bounds))),
        );

        // Register node 1 and node 2
        service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 1,
                listen_addr: "127.0.0.1:50051".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&bounds)),
            }))
            .await
            .unwrap();

        service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 2,
                listen_addr: "127.0.0.1:50052".to_string(),
                bounds: None,
            }))
            .await
            .unwrap();

        // Valid split report
        let split_req = Request::new(SplitReportRequest {
            node_id: 1,
            original_bounds: Some(bounding_box_3d_to_proto(&bounds)),
            child_bounds: vec![],
            total_entities: 80,
        });
        let split_resp = service.report_split(split_req).await.unwrap().into_inner();
        assert!(split_resp.acknowledged);
        assert_eq!(split_resp.assigned_node_ids.len(), 8);

        // Invalid split report: missing original_bounds
        let invalid_req = Request::new(SplitReportRequest {
            node_id: 1,
            original_bounds: None,
            child_bounds: vec![],
            total_entities: 80,
        });
        let err = service.report_split(invalid_req).await.unwrap_err();
        assert_eq!(err.code(), tonic::Code::InvalidArgument);
    }

    #[tokio::test]
    async fn test_service_check_and_recover_dead_nodes_with_epoch_tracking() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));
        let service = DirectorServiceImpl::new(
            Arc::new(RwLock::new(NodeRegistry::new())),
            Arc::new(RwLock::new(GlobalOctreeCoordinator::new(bounds))),
        );

        // 1. Register node 1 (authoritative for root bounds)
        let reg_resp1 = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 1,
                listen_addr: "127.0.0.1:50051".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&bounds)),
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(reg_resp1.topology_epoch, 1);

        // 2. Register node 2
        let reg_resp2 = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 2,
                listen_addr: "127.0.0.1:50052".to_string(),
                bounds: None,
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(reg_resp2.topology_epoch, 1);

        // 3. Heartbeat from node 1
        let hb_resp = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 1,
                tick_rate: 20.0,
                entity_count: 5,
                cpu_percent: 10.0,
                memory_bytes: 1024,
                timestamp: 1000,
                tick_duration_ms: 10.0,
                entity_centroid: None,
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(hb_resp.topology_epoch, 1);

        // 4. Split bounds across node 1 and 2
        let split_resp = service
            .report_split(Request::new(SplitReportRequest {
                node_id: 1,
                original_bounds: Some(bounding_box_3d_to_proto(&bounds)),
                child_bounds: vec![],
                total_entities: 60,
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(split_resp.topology_epoch, 2);

        // 5. Expire node 1's heartbeat directly in registry
        {
            let mut reg = service.registry.write().await;
            reg.set_last_heartbeat(
                1,
                std::time::Instant::now() - std::time::Duration::from_secs(10),
            );
        }

        // 6. Recover dead nodes
        let recovery = service
            .check_and_recover_dead_nodes(std::time::Duration::from_secs(5))
            .await;
        assert!(!recovery.is_empty());
        assert_eq!(recovery[0].epoch, 3);
        assert_eq!(recovery[0].previous_node_id, 1);
        assert_eq!(recovery[0].new_node_id, 2);

        // 7. Verify subsequent heartbeat returns epoch 3
        let hb_node2 = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 2,
                tick_rate: 20.0,
                entity_count: 10,
                cpu_percent: 15.0,
                memory_bytes: 2048,
                timestamp: 2000,
                tick_duration_ms: 8.0,
                entity_centroid: None,
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(hb_node2.topology_epoch, 3);

        // 8. Evicted node 1 heartbeat must be rejected with FailedPrecondition (split-brain fencing)
        let hb_node1_evicted = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 1,
                tick_rate: 20.0,
                entity_count: 5,
                cpu_percent: 10.0,
                memory_bytes: 1024,
                timestamp: 2500,
                tick_duration_ms: 10.0,
                entity_centroid: None,
            }))
            .await;
        let err = hb_node1_evicted.unwrap_err();
        assert_eq!(err.code(), tonic::Code::FailedPrecondition);
        assert!(err.message().contains("fenced"));
    }

    #[tokio::test]
    async fn test_director_telemetry_metrics() {
        let telemetry = shardspan_core::TelemetryServer::init().unwrap();
        let service = DirectorServiceImpl::default_service();

        let bounds = BoundingBox3D::new((-50.0, -50.0, -50.0), (50.0, 50.0, 50.0));
        let reg_req = Request::new(RegisterNodeRequest {
            node_id: 1,
            listen_addr: "127.0.0.1:50052".to_string(),
            bounds: Some(bounding_box_3d_to_proto(&bounds)),
        });

        service.register_node(reg_req).await.unwrap();

        let render_reg = telemetry.render_metrics();
        assert!(render_reg.contains("mmo_director_active_nodes"));
        assert!(render_reg.contains("mmo_director_topology_epoch"));

        // Register node 2 and trigger split and recovery
        let reg_req2 = Request::new(RegisterNodeRequest {
            node_id: 2,
            listen_addr: "127.0.0.1:50053".to_string(),
            bounds: None,
        });
        service.register_node(reg_req2).await.unwrap();

        service
            .report_split(Request::new(SplitReportRequest {
                node_id: 1,
                original_bounds: Some(bounding_box_3d_to_proto(&bounds)),
                child_bounds: vec![],
                total_entities: 100,
            }))
            .await
            .unwrap();

        {
            let mut reg = service.registry.write().await;
            reg.set_last_heartbeat(
                1,
                std::time::Instant::now() - std::time::Duration::from_secs(10),
            );
        }

        let recovery = service
            .check_and_recover_dead_nodes(std::time::Duration::from_secs(5))
            .await;
        assert!(!recovery.is_empty());

        let render_recovery = telemetry.render_metrics();
        assert!(render_recovery.contains("mmo_director_partition_recoveries_total"));
    }

    #[tokio::test]
    async fn test_gateway_registration_and_heartbeat_service() {
        let service = DirectorServiceImpl::default_service();

        // 1. Register gateway
        let reg_res = service
            .register_gateway(Request::new(RegisterGatewayRequest {
                gateway_id: "gw-test-1".to_string(),
                region: "eu-central".to_string(),
                listen_addr: "127.0.0.1:8080".to_string(),
                grpc_addr: "127.0.0.1:50050".to_string(),
                probe_addr: "127.0.0.1:8081".to_string(),
                capacity: 500,
            }))
            .await
            .unwrap()
            .into_inner();

        assert!(reg_res.success);
        assert_eq!(reg_res.heartbeat_interval_ms, 1000);

        // Verify in registry
        {
            let reg = service.gateway_registry.read().await;
            assert_eq!(reg.gateway_count(), 1);
            let gw = reg.get_gateway("gw-test-1").unwrap();
            assert_eq!(gw.region, "eu-central");
            assert_eq!(gw.capacity, 500);
        }

        // 2. Send heartbeat
        let hb_res = service
            .gateway_heartbeat(Request::new(GatewayHeartbeatRequest {
                gateway_id: "gw-test-1".to_string(),
                active_sessions: 120,
                cpu_percent: 25.0,
                memory_percent: 30.0,
                timestamp_ms: 1234567,
            }))
            .await
            .unwrap()
            .into_inner();

        assert!(hb_res.acknowledged);

        {
            let reg = service.gateway_registry.read().await;
            let gw = reg.get_gateway("gw-test-1").unwrap();
            assert_eq!(gw.active_sessions, 120);
            assert_eq!(gw.status, crate::registry::GatewayStatus::Healthy);
        }

        // 3. Mark stale and recover
        {
            let mut reg = service.gateway_registry.write().await;
            reg.set_last_heartbeat(
                "gw-test-1",
                std::time::Instant::now() - std::time::Duration::from_secs(10),
            );
        }

        let stale = service
            .check_and_recover_stale_gateways(std::time::Duration::from_secs(3))
            .await;
        assert_eq!(stale, vec!["gw-test-1"]);

        {
            let reg = service.gateway_registry.read().await;
            let gw = reg.get_gateway("gw-test-1").unwrap();
            assert_eq!(gw.status, crate::registry::GatewayStatus::Offline);
        }
    }

    #[tokio::test]
    async fn test_service_instance_lifecycle_and_dead_node_eviction() {
        let service = DirectorServiceImpl::default_service();

        // 1. Register a simulation node
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let reg_resp = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 1,
                listen_addr: "127.0.0.1:50051".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&bounds)),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(reg_resp.success);

        // 2. Create dynamic instance
        let inst_bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (50.0, 50.0, 50.0));
        let create_resp = service
            .create_instance(Request::new(CreateInstanceRequest {
                instance_id: 9999,
                template_id: 101,
                bounds: Some(bounding_box_3d_to_proto(&inst_bounds)),
                idle_timeout_seconds: 60,
                preferred_node_id: 0,
            }))
            .await
            .unwrap()
            .into_inner();

        assert!(create_resp.success);
        assert_eq!(create_resp.instance_id, 9999);
        assert_eq!(create_resp.assigned_node_id, 1);
        assert_eq!(create_resp.node_address, "127.0.0.1:50051");

        // 3. Instance Heartbeat
        let hb_resp = service
            .instance_heartbeat(Request::new(InstanceHeartbeatRequest {
                instance_id: 9999,
                node_id: 1,
                player_count: 5,
                total_entity_count: 20,
                is_idle: false,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(hb_resp.acknowledged);
        assert!(!hb_resp.should_terminate);

        // 4. Dead node eviction cleans up hosted instances
        {
            let mut reg = service.registry.write().await;
            if let Some(node) = reg.get_node_mut(1) {
                node.last_heartbeat =
                    std::time::Instant::now() - std::time::Duration::from_secs(10);
            }
        }

        let _recovery = service
            .check_and_recover_dead_nodes(std::time::Duration::from_secs(2))
            .await;
        // Node 1 was evicted, so instance 9999 must also be removed
        let inst_reg = service.instance_registry.read().await;
        assert!(inst_reg.get_instance(9999).is_none());
        assert_eq!(inst_reg.len(), 0);
    }

    #[tokio::test]
    async fn test_service_realm_transfer_claim_rpc() {
        let service = DirectorServiceImpl::default_service();
        let realm_id = service
            .federation_authority
            .read()
            .await
            .realm_id()
            .to_string();

        // 1. Issue claim
        let issue_resp = service
            .issue_realm_transfer_claim(Request::new(IssueRealmTransferClaimRequest {
                guid: 12345,
                source_realm_id: realm_id.clone(),
                target_realm_id: realm_id.clone(),
                session_epoch: 1,
                ttl_ms: 10_000,
            }))
            .await
            .unwrap()
            .into_inner();

        assert!(issue_resp.success);
        assert!(issue_resp.nonce > 0);
        assert!(!issue_resp.signature.is_empty());

        // 2. Verify claim
        let verify_resp = service
            .verify_realm_transfer_claim(Request::new(VerifyRealmTransferClaimRequest {
                guid: 12345,
                source_realm_id: realm_id.clone(),
                target_realm_id: realm_id.clone(),
                session_epoch: 1,
                nonce: issue_resp.nonce,
                expires_at_epoch_ms: issue_resp.expires_at_epoch_ms,
                signature: issue_resp.signature.clone(),
            }))
            .await
            .unwrap()
            .into_inner();

        assert!(verify_resp.valid);

        // 3. Replay claim must be rejected
        let replay_resp = service
            .verify_realm_transfer_claim(Request::new(VerifyRealmTransferClaimRequest {
                guid: 12345,
                source_realm_id: realm_id.clone(),
                target_realm_id: realm_id,
                session_epoch: 1,
                nonce: issue_resp.nonce,
                expires_at_epoch_ms: issue_resp.expires_at_epoch_ms,
                signature: issue_resp.signature,
            }))
            .await
            .unwrap()
            .into_inner();

        assert!(!replay_resp.valid);
        assert!(replay_resp.error_message.contains("Replay"));
    }

    #[tokio::test]
    async fn test_service_deregister_node_lifecycle_and_partition_recovery() {
        let service = DirectorServiceImpl::default_service();

        // 1. Invalid node_id (0) rejected
        let invalid_req = Request::new(DeregisterNodeRequest { node_id: 0 });
        let err = service.deregister_node(invalid_req).await.unwrap_err();
        assert_eq!(err.code(), tonic::Code::InvalidArgument);

        // 2. Register node 1 and node 2
        let bounds = Some(bounding_box_3d_to_proto(&BoundingBox3D::new(
            (0.0, 0.0, 0.0),
            (100.0, 100.0, 100.0),
        )));
        let reg_req1 = Request::new(RegisterNodeRequest {
            node_id: 1,
            listen_addr: "127.0.0.1:50051".to_string(),
            bounds,
        });
        service.register_node(reg_req1).await.unwrap();

        let reg_req2 = Request::new(RegisterNodeRequest {
            node_id: 2,
            listen_addr: "127.0.0.1:50052".to_string(),
            bounds: None,
        });
        service.register_node(reg_req2).await.unwrap();
        assert_eq!(service.registry.read().await.len(), 2);

        // 3. Deregister node 1 cleanly
        let dereg_req = Request::new(DeregisterNodeRequest { node_id: 1 });
        let dereg_resp = service
            .deregister_node(dereg_req)
            .await
            .unwrap()
            .into_inner();
        assert!(dereg_resp.success);
        assert_eq!(service.registry.read().await.len(), 1);

        // Node 2 should now have the partition assigned via recovery
        {
            let reg = service.registry.read().await;
            let node2 = reg.get_node(2).expect("node 2 should exist");
            assert!(!node2.assigned_bounds.is_empty());
        }

        // 4. Repeated deregistration is idempotent (returns success = false)
        let repeat_req = Request::new(DeregisterNodeRequest { node_id: 1 });
        let repeat_resp = service
            .deregister_node(repeat_req)
            .await
            .unwrap()
            .into_inner();
        assert!(!repeat_resp.success);
    }

    #[tokio::test]
    async fn test_service_deregister_gateway_lifecycle() {
        let service = DirectorServiceImpl::default_service();

        // 1. Empty gateway_id rejected
        let invalid_req = Request::new(DeregisterGatewayRequest {
            gateway_id: "   ".to_string(),
        });
        let err = service.deregister_gateway(invalid_req).await.unwrap_err();
        assert_eq!(err.code(), tonic::Code::InvalidArgument);

        // 2. Register gateway
        let reg_req = Request::new(RegisterGatewayRequest {
            gateway_id: "gw-test-1".to_string(),
            region: "us-east".to_string(),
            listen_addr: "0.0.0.0:8080".to_string(),
            grpc_addr: "127.0.0.1:50050".to_string(),
            probe_addr: "0.0.0.0:8081".to_string(),
            capacity: 5000,
        });
        service.register_gateway(reg_req).await.unwrap();
        assert_eq!(service.gateway_registry.read().await.gateway_count(), 1);

        // 3. Deregister gateway
        let dereg_req = Request::new(DeregisterGatewayRequest {
            gateway_id: "gw-test-1".to_string(),
        });
        let resp = service
            .deregister_gateway(dereg_req)
            .await
            .unwrap()
            .into_inner();
        assert!(resp.success);
        assert_eq!(service.gateway_registry.read().await.gateway_count(), 0);

        // 4. Repeated deregistration is idempotent
        let repeat_req = Request::new(DeregisterGatewayRequest {
            gateway_id: "gw-test-1".to_string(),
        });
        let repeat_resp = service
            .deregister_gateway(repeat_req)
            .await
            .unwrap()
            .into_inner();
        assert!(!repeat_resp.success);
    }

    struct MockGatewayService {
        reassigned: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    }

    #[tonic::async_trait]
    impl shardspan_schema::cluster::gateway_service_server::GatewayService for MockGatewayService {
        async fn update_route(
            &self,
            _request: Request<shardspan_schema::cluster::RouteUpdateRequest>,
        ) -> Result<Response<shardspan_schema::cluster::RouteUpdateResponse>, Status> {
            Err(Status::unimplemented("mock"))
        }

        async fn update_batch_routes(
            &self,
            _request: Request<shardspan_schema::cluster::BatchRouteUpdateRequest>,
        ) -> Result<Response<shardspan_schema::cluster::BatchRouteUpdateResponse>, Status> {
            Err(Status::unimplemented("mock"))
        }

        async fn reassign_node_routes(
            &self,
            request: Request<shardspan_schema::cluster::ReassignNodeRoutesRequest>,
        ) -> Result<Response<shardspan_schema::cluster::ReassignNodeRoutesResponse>, Status>
        {
            let req = request.into_inner();
            self.reassigned
                .lock()
                .unwrap()
                .push((req.dead_node_address, req.new_node_address));
            Ok(Response::new(
                shardspan_schema::cluster::ReassignNodeRoutesResponse {
                    success: true,
                    reassigned_count: 3,
                },
            ))
        }

        async fn revoke_gateway_session(
            &self,
            _request: Request<shardspan_schema::cluster::RevokeGatewaySessionRequest>,
        ) -> Result<Response<shardspan_schema::cluster::RevokeGatewaySessionResponse>, Status>
        {
            Err(Status::unimplemented("mock"))
        }

        async fn broadcast_route(
            &self,
            _request: Request<shardspan_schema::cluster::MultiGatewayRouteBroadcastRequest>,
        ) -> Result<Response<shardspan_schema::cluster::MultiGatewayRouteBroadcastResponse>, Status>
        {
            Err(Status::unimplemented("mock"))
        }

        async fn deliver_broadcast_jobs(
            &self,
            _request: Request<shardspan_schema::cluster::DeliverBroadcastJobsRequest>,
        ) -> Result<Response<shardspan_schema::cluster::DeliverBroadcastJobsResponse>, Status>
        {
            Err(Status::unimplemented("mock"))
        }
    }

    #[tokio::test]
    async fn test_multi_gateway_route_broadcast_and_fallback() {
        let service = DirectorServiceImpl::default_service();

        // 1. When no gateways are registered, falls back to GATEWAY_GRPC_ADDR
        let fallback = service.resolve_gateway_endpoints("127.0.0.1:50050").await;
        assert_eq!(fallback, vec!["http://127.0.0.1:50050".to_string()]);

        // 2. Spawn two mock Gateway gRPC servers on ephemeral ports
        let listener1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr1 = listener1.local_addr().unwrap();
        let reassigned1 = Arc::new(std::sync::Mutex::new(Vec::new()));
        let r1_clone = Arc::clone(&reassigned1);
        tokio::spawn(async move {
            let incoming =
                tonic::transport::server::TcpIncoming::from_listener(listener1, true, None)
                    .unwrap();
            tonic::transport::Server::builder()
                .add_service(
                    shardspan_schema::cluster::gateway_service_server::GatewayServiceServer::new(
                        MockGatewayService {
                            reassigned: r1_clone,
                        },
                    ),
                )
                .serve_with_incoming(incoming)
                .await
                .unwrap();
        });

        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let reassigned2 = Arc::new(std::sync::Mutex::new(Vec::new()));
        let r2_clone = Arc::clone(&reassigned2);
        tokio::spawn(async move {
            let incoming =
                tonic::transport::server::TcpIncoming::from_listener(listener2, true, None)
                    .unwrap();
            tonic::transport::Server::builder()
                .add_service(
                    shardspan_schema::cluster::gateway_service_server::GatewayServiceServer::new(
                        MockGatewayService {
                            reassigned: r2_clone,
                        },
                    ),
                )
                .serve_with_incoming(incoming)
                .await
                .unwrap();
        });

        // 3. Register both gateways with Director
        service
            .register_gateway(Request::new(RegisterGatewayRequest {
                gateway_id: "gw-1".to_string(),
                region: "us-east".to_string(),
                listen_addr: "127.0.0.1:8080".to_string(),
                grpc_addr: addr1.to_string(),
                probe_addr: "127.0.0.1:8081".to_string(),
                capacity: 1000,
            }))
            .await
            .unwrap();

        service
            .register_gateway(Request::new(RegisterGatewayRequest {
                gateway_id: "gw-2".to_string(),
                region: "eu-central".to_string(),
                listen_addr: "127.0.0.1:8082".to_string(),
                grpc_addr: format!("http://{addr2}"),
                probe_addr: "127.0.0.1:8083".to_string(),
                capacity: 1000,
            }))
            .await
            .unwrap();

        // 4. Broadcast a partition recovery event across all active gateways
        let event = crate::coordinator::PartitionRecoveryEvent {
            bounds: BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0)),
            previous_node_id: 1,
            new_node_id: 2,
            previous_node_address: "mmo-node-0.mmo-node:50052".to_string(),
            new_node_address: "mmo-node-1.mmo-node:50052".to_string(),
            epoch: 5,
        };

        let succeeded = service
            .broadcast_route_reassignments(&[event], "http://127.0.0.1:59999")
            .await;
        assert_eq!(succeeded, 2);

        let rec1 = reassigned1.lock().unwrap().clone();
        let rec2 = reassigned2.lock().unwrap().clone();
        assert_eq!(
            rec1,
            vec![(
                "mmo-node-0.mmo-node:50052".to_string(),
                "mmo-node-1.mmo-node:50052".to_string()
            )]
        );
        assert_eq!(
            rec2,
            vec![(
                "mmo-node-0.mmo-node:50052".to_string(),
                "mmo-node-1.mmo-node:50052".to_string()
            )]
        );
    }

    #[tokio::test]
    async fn test_dead_node_failover_resolves_registered_addresses() {
        let service = DirectorServiceImpl::default_service();
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));

        let node1 = {
            let mut reg = service.registry.write().await;
            reg.register_node("10.42.0.15:50052".to_string(), vec![bounds])
        };
        let node2 = {
            let mut reg = service.registry.write().await;
            reg.register_node("10.42.0.16:50052".to_string(), vec![])
        };

        {
            let mut coord = service.coordinator.write().await;
            coord.assign_initial_node(node1);
        }

        // Expire node 1 heartbeat
        {
            let mut reg = service.registry.write().await;
            if let Some(n) = reg.get_node_mut(node1) {
                n.last_heartbeat = std::time::Instant::now() - std::time::Duration::from_secs(10);
            }
        }

        let events = service
            .check_and_recover_dead_nodes(std::time::Duration::from_millis(500))
            .await;

        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert_eq!(ev.previous_node_id, node1);
        assert_eq!(ev.new_node_id, node2);
        assert_eq!(ev.previous_node_address, "10.42.0.15:50052");
        assert_eq!(ev.new_node_address, "10.42.0.16:50052");
    }

    #[tokio::test]
    async fn test_graceful_deregistration_broadcasts_route_reassignments() {
        let service = DirectorServiceImpl::default_service();
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));

        // Spawn mock gateway
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gw_addr = listener.local_addr().unwrap();
        let reassigned = Arc::new(std::sync::Mutex::new(Vec::new()));
        let r_clone = Arc::clone(&reassigned);
        tokio::spawn(async move {
            let incoming =
                tonic::transport::server::TcpIncoming::from_listener(listener, true, None).unwrap();
            tonic::transport::Server::builder()
                .add_service(
                    shardspan_schema::cluster::gateway_service_server::GatewayServiceServer::new(
                        MockGatewayService {
                            reassigned: r_clone,
                        },
                    ),
                )
                .serve_with_incoming(incoming)
                .await
                .unwrap();
        });

        service
            .register_gateway(Request::new(RegisterGatewayRequest {
                gateway_id: "gw-test-dereg".to_string(),
                region: "us-east".to_string(),
                listen_addr: "127.0.0.1:8080".to_string(),
                grpc_addr: format!("http://{gw_addr}"),
                probe_addr: "127.0.0.1:8081".to_string(),
                capacity: 1000,
            }))
            .await
            .unwrap();

        let node1 = {
            let mut reg = service.registry.write().await;
            reg.register_node("10.42.0.15:50052".to_string(), vec![bounds])
        };
        let _node2 = {
            let mut reg = service.registry.write().await;
            reg.register_node("10.42.0.16:50052".to_string(), vec![])
        };

        {
            let mut coord = service.coordinator.write().await;
            coord.assign_initial_node(node1);
        }

        let resp = service
            .deregister_node(Request::new(DeregisterNodeRequest { node_id: node1 }))
            .await
            .unwrap()
            .into_inner();
        assert!(resp.success);

        // Wait briefly for route reassignment broadcast
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let rec = reassigned.lock().unwrap().clone();
        assert_eq!(
            rec,
            vec![(
                "10.42.0.15:50052".to_string(),
                "10.42.0.16:50052".to_string()
            )]
        );
    }

    #[test]
    fn test_federation_authority_from_env() {
        std::env::set_var("REALM_ID", "realm-custom-test");
        std::env::set_var(
            "FEDERATION_HMAC_SECRET",
            "super-secret-key-that-is-at-least-16-bytes",
        );

        let auth = DirectorServiceImpl::federation_authority_from_env();
        assert_eq!(auth.realm_id(), "realm-custom-test");

        std::env::remove_var("REALM_ID");
        std::env::remove_var("FEDERATION_HMAC_SECRET");
        std::env::remove_var("GATEWAY_GRPC_ADDR");

        let mut default_auth_1 = DirectorServiceImpl::federation_authority_from_env();
        let mut default_auth_2 = DirectorServiceImpl::federation_authority_from_env();
        assert_eq!(default_auth_1.realm_id(), "realm-default");

        // Ephemeral keys must be independently randomized when FEDERATION_HMAC_SECRET is unset
        let claim =
            default_auth_1.issue_claim(77, "realm-default", 1, std::time::Duration::from_secs(30));
        assert_eq!(
            default_auth_2.verify_and_redeem_claim(&claim),
            Err(crate::federation::FederationError::InvalidSignature)
        );

        // Short (< 16 bytes) secret must also trigger ephemeral random generation
        std::env::set_var("FEDERATION_HMAC_SECRET", "too-short");
        let mut short_auth_1 = DirectorServiceImpl::federation_authority_from_env();
        let mut short_auth_2 = DirectorServiceImpl::federation_authority_from_env();
        std::env::remove_var("FEDERATION_HMAC_SECRET");
        let short_claim =
            short_auth_1.issue_claim(78, "realm-default", 1, std::time::Duration::from_secs(30));
        assert_eq!(
            short_auth_2.verify_and_redeem_claim(&short_claim),
            Err(crate::federation::FederationError::InvalidSignature)
        );

        // Default GATEWAY_GRPC_ADDR must point to gateway port 50050 with http:// scheme
        assert_eq!(
            DirectorServiceImpl::fallback_gateway_addr_from_env(),
            "http://127.0.0.1:50050"
        );
    }

    #[tokio::test]
    async fn test_service_multi_node_registration_maps_sub_octant_bounds() {
        let root_bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));
        let octants = crate::coordinator::subdivide_bounds(&root_bounds);
        let service = DirectorServiceImpl::new(
            Arc::new(RwLock::new(NodeRegistry::new())),
            Arc::new(RwLock::new(GlobalOctreeCoordinator::new(root_bounds))),
        );

        // Register 3 nodes with distinct sub-octant bounds (simulating multi-node startup or re-registration)
        for (idx, octant_idx) in [(1u32, 0usize), (2u32, 1usize), (3u32, 7usize)] {
            let resp = service
                .register_node(Request::new(RegisterNodeRequest {
                    node_id: idx,
                    listen_addr: format!("127.0.0.1:5005{idx}"),
                    bounds: Some(bounding_box_3d_to_proto(&octants[octant_idx])),
                }))
                .await
                .unwrap()
                .into_inner();
            assert!(resp.success);
            assert_eq!(resp.assigned_node_id, idx);
        }

        let coord = service.coordinator.read().await;
        assert_eq!(coord.find_node_for_point((25.0, 25.0, 25.0)), Some(1));
        assert_eq!(coord.find_node_for_point((75.0, 25.0, 25.0)), Some(2));
        assert_eq!(coord.find_node_for_point((75.0, 75.0, 75.0)), Some(3));
        drop(coord);

        // Non-first node (node 2) can split its mapped sub-octant
        let split_resp = service
            .report_split(Request::new(SplitReportRequest {
                node_id: 2,
                original_bounds: Some(bounding_box_3d_to_proto(&octants[1])),
                child_bounds: vec![],
                total_entities: 80,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(split_resp.acknowledged);
        assert_eq!(split_resp.assigned_node_ids.len(), 8);
    }

    #[tokio::test]
    async fn test_service_partitions_and_normalized_addresses_across_rpcs() {
        let world_bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let service = DirectorServiceImpl::new(
            Arc::new(RwLock::new(NodeRegistry::new())),
            Arc::new(RwLock::new(GlobalOctreeCoordinator::new(world_bounds))),
        );

        // Register node 1 and standby node 2 both reporting unspecified listen addresses + world bounds
        let r1 = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 1,
                listen_addr: "0.0.0.0:50052".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&world_bounds)),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(r1.success);
        assert_eq!(r1.topology_epoch, 1);

        let r2 = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 2,
                listen_addr: "[::]:50052".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&world_bounds)),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(r2.success);
        assert_eq!(r2.topology_epoch, 1);

        // Standby node 2 has no assigned bounds and must not be told to split
        let hb2 = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 2,
                tick_rate: 20.0,
                entity_count: 100,
                cpu_percent: 50.0,
                memory_bytes: 1024,
                timestamp: 1000,
                tick_duration_ms: 45.0,
                entity_centroid: None,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(hb2.acknowledged);
        assert!(!hb2.should_split);
        assert_eq!(hb2.partitions.len(), 1);
        assert_eq!(hb2.partitions[0].node_id, 1);
        assert_eq!(hb2.partitions[0].node_address, "mmo-node-0.mmo-node:50052");

        // Unacknowledged heartbeat for unknown node returns empty partitions
        let hb_unknown = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 999,
                tick_rate: 20.0,
                entity_count: 10,
                cpu_percent: 5.0,
                memory_bytes: 1024,
                timestamp: 1500,
                tick_duration_ms: 5.0,
                entity_centroid: None,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(!hb_unknown.acknowledged);
        assert!(hb_unknown.partitions.is_empty());

        // Active node 1 triggers split and report_split returns balanced IDs, normalized addresses, and partitions
        let hb1 = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 1,
                tick_rate: 20.0,
                entity_count: 100,
                cpu_percent: 50.0,
                memory_bytes: 1024,
                timestamp: 2000,
                tick_duration_ms: 45.0,
                entity_centroid: None,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(hb1.acknowledged);
        assert!(hb1.should_split);

        let split_resp = service
            .report_split(Request::new(SplitReportRequest {
                node_id: 1,
                original_bounds: Some(bounding_box_3d_to_proto(&world_bounds)),
                child_bounds: vec![],
                total_entities: 100,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(split_resp.acknowledged);
        assert_eq!(split_resp.topology_epoch, 2);
        assert_eq!(split_resp.assigned_node_ids, vec![1, 2, 1, 2, 1, 2, 1, 2]);
        assert_eq!(
            split_resp.assigned_node_addresses,
            vec![
                "mmo-node-0.mmo-node:50052",
                "mmo-node-1.mmo-node:50052",
                "mmo-node-0.mmo-node:50052",
                "mmo-node-1.mmo-node:50052",
                "mmo-node-0.mmo-node:50052",
                "mmo-node-1.mmo-node:50052",
                "mmo-node-0.mmo-node:50052",
                "mmo-node-1.mmo-node:50052",
            ]
        );
        assert_eq!(split_resp.partitions.len(), 8);

        // Register gateway and verify gateway_heartbeat returns topology_epoch and all 8 partitions
        service
            .register_gateway(Request::new(RegisterGatewayRequest {
                gateway_id: "gw-part-test".to_string(),
                region: "us-east".to_string(),
                listen_addr: "127.0.0.1:8080".to_string(),
                grpc_addr: "127.0.0.1:50050".to_string(),
                probe_addr: "127.0.0.1:8081".to_string(),
                capacity: 1000,
            }))
            .await
            .unwrap();

        let gw_hb = service
            .gateway_heartbeat(Request::new(GatewayHeartbeatRequest {
                gateway_id: "gw-part-test".to_string(),
                active_sessions: 10,
                cpu_percent: 12.0,
                memory_percent: 20.0,
                timestamp_ms: 3000,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(gw_hb.acknowledged);
        assert_eq!(gw_hb.topology_epoch, 2);
        assert_eq!(gw_hb.partitions.len(), 8);
        assert!(gw_hb.partitions.iter().all(|p| p.bounds.is_some()
            && (p.node_address == "mmo-node-0.mmo-node:50052"
                || p.node_address == "mmo-node-1.mmo-node:50052")));
    }

    #[tokio::test]
    async fn test_heartbeat_triggers_automatic_partition_merge_when_underloaded() {
        let root_bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (1000.0, 1000.0, 1000.0));
        let mut coord_inner = GlobalOctreeCoordinator::with_full_thresholds(
            root_bounds,
            100,
            20,
            35.0,
            std::time::Duration::ZERO,
        );
        coord_inner.assign_initial_node(1);
        let coordinator = Arc::new(RwLock::new(coord_inner));
        let registry = Arc::new(RwLock::new(NodeRegistry::new()));
        let service = DirectorServiceImpl::new(registry, coordinator);

        let r1 = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 1,
                listen_addr: "127.0.0.1:50051".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&root_bounds)),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(r1.success);

        let r2 = service
            .register_node(Request::new(RegisterNodeRequest {
                node_id: 2,
                listen_addr: "127.0.0.1:50052".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&root_bounds)),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(r2.success);

        let split_resp = service
            .report_split(Request::new(SplitReportRequest {
                node_id: 1,
                original_bounds: Some(bounding_box_3d_to_proto(&root_bounds)),
                child_bounds: Vec::new(),
                total_entities: 100,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(split_resp.acknowledged);
        assert_eq!(split_resp.topology_epoch, 2);
        assert_eq!(split_resp.partitions.len(), 8);

        // Node 1 reports low entities, node 2 also reports low entities -> combined 10 <= 20 triggers merge
        let hb1 = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 1,
                entity_count: 6,
                tick_duration_ms: 4.0,
                ..Default::default()
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(hb1.acknowledged);
        assert!(!hb1.should_split);

        let hb2 = service
            .heartbeat(Request::new(HeartbeatRequest {
                node_id: 2,
                entity_count: 4,
                tick_duration_ms: 4.0,
                ..Default::default()
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(hb2.acknowledged);
        assert!(!hb2.should_split);
        assert_eq!(hb2.topology_epoch, 3);
        assert_eq!(hb2.partitions.len(), 1);
    }
}
