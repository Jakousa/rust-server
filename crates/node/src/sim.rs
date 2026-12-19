//! Simulation node tick loop and authoritative movement processing.
//!
//! Drives the fixed-frequency (20 Hz / 50ms) simulation game loop, entity iteration,
//! hook dispatches, and authoritative client movement validation.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use shardspan_core::{
    BoundingBox3D, ComponentCodecRegistry, EntityDespawnEvent, EntityStore, Event, EventQueue,
    GameplayPlugin, Guid, HookDispatcher, ModularPacketRouter, Octree, PluginManager, TickContext,
    TickSystem,
};

use crate::aoi::{AoiBroadcastJob, AoiManager, ObserverConfig, ObserverState};
use crate::kinematics::{EntityKinematicState, KinematicValidator, MotionMode};
use crate::network::{GhostBroadcaster, GhostStore, NodeServiceImpl};

/// Authoritative simulation node driving world ticks, spatial partitioning,
/// dynamic entity stores, and movement validation.
pub struct TickSimulation {
    pub node_id: u16,
    pub entity_store: EntityStore,
    pub octree: Octree,
    pub hooks: HookDispatcher,
    pub kinematics: KinematicValidator,
    pub collision_world:
        std::sync::Arc<std::sync::RwLock<dyn shardspan_core::collision::CollisionWorld>>,
    pub tick_counter: u64,
    pub ghost_store: GhostStore,
    pub codecs: ComponentCodecRegistry,
    pub event_queue: EventQueue,
    pub packets: ModularPacketRouter,
    pub tick_systems: Vec<Box<dyn TickSystem>>,
    pub plugin_manager: PluginManager,
    pub aoi: AoiManager,
    pub sectors: crate::sector::SectorManager,
    pub instances: crate::instance::InstanceDomainManager,
    pub next_world_object_seq: u32,
    pub pending_broadcast_jobs: Vec<AoiBroadcastJob>,
    pub kinematic_states: HashMap<Guid, EntityKinematicState>,
    pub migrating_leases: HashMap<Guid, Instant>,
    pub last_migration_ticks: HashMap<Guid, u64>,
    pub session_epochs: HashMap<Guid, u64>,
    pub tombstoned_entities: HashMap<Guid, Instant>,
    pub current_time: Instant,
    pub last_tick_duration: Duration,
    pub ack_sender: tokio::sync::mpsc::Sender<shardspan_schema::client::ClientAckPacket>,
    pub ack_receiver: tokio::sync::mpsc::Receiver<shardspan_schema::client::ClientAckPacket>,
    pub input_sender: tokio::sync::mpsc::Sender<QueuedClientInput>,
    pub input_receiver: tokio::sync::mpsc::Receiver<QueuedClientInput>,
    pub ability_compensation_sender: tokio::sync::mpsc::Sender<AbilityCompensation>,
    pub ability_compensation_receiver: tokio::sync::mpsc::Receiver<AbilityCompensation>,
    pub container_transfer_sender: tokio::sync::mpsc::Sender<ContainerTransferNotification>,
    pub container_transfer_receiver: tokio::sync::mpsc::Receiver<ContainerTransferNotification>,
    pub snapshot_sender: Option<tokio::sync::mpsc::Sender<crate::snapshotter::SnapshotPayload>>,
    pub snapshot_interval_ticks: u64,
    pub world_id: u64,
    pub world_snapshotter: Option<Arc<crate::world_snapshotter::WorldObjectWriteBehindSnapshotter>>,
    pub data_store: Arc<shardspan_storage::DataStore>,
    pub expected_migration_codecs: Vec<String>,
    last_snapshot_state: HashMap<Guid, SnapshotDigest>,
    pub history: crate::history::SpatialHistoryBuffer,
    pub script_reloader: Option<Arc<dyn shardspan_core::script::ScriptReloadable>>,
    pub combat_resolver: Arc<dyn shardspan_core::combat::CombatResolver>,
    pub default_spawn_position: (f32, f32, f32),
    pub default_collider_half_extents: (f32, f32, f32),
    pub default_motion_mode: MotionMode,
    pub owned_bounds: Vec<BoundingBox3D>,
    pub peer_partitions: Vec<(BoundingBox3D, u32, String)>,
    pub pending_migrations: Vec<Guid>,
    pub gateway_grpc_addr: String,
    pub is_draining: bool,
    pub rng_seed: u64,
    pub tick_recorder: Option<Box<dyn crate::replay::TickRecorder>>,
}

/// Lightweight state digest used to skip re-serializing unchanged entities during periodic snapshots.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SnapshotDigest {
    position: (f32, f32, f32),
    rotation: f32,
    state_flags: u32,
    component_revision: u64,
}

/// Ingress packet queued from a gateway client session, drained at tick boundaries.
#[derive(Debug, Clone)]
pub struct QueuedClientInput {
    pub session_id: u64,
    pub entity_guid: u64,
    pub session_epoch: u64,
    pub packet: shardspan_schema::client::ClientPacket,
}

/// Non-blocking enqueue into a bounded ingress channel; counts dropped packets on overflow.
#[allow(clippy::result_large_err)]
pub fn try_enqueue_client_input(
    sender: &tokio::sync::mpsc::Sender<QueuedClientInput>,
    input: QueuedClientInput,
) -> Result<(), tokio::sync::mpsc::error::TrySendError<QueuedClientInput>> {
    sender.try_send(input).inspect_err(|_| {
        metrics::counter!("mmo_node_ingress_dropped_total", "queue" => "input").increment(1);
    })
}

/// Compensation event for refunding caster resources and resetting cooldowns if a cross-node ability fails.
#[derive(Debug, Clone, PartialEq)]
pub struct AbilityCompensation {
    pub caster_guid: Guid,
    pub ability_id: u32,
    pub resource_name: Option<String>,
    pub resource_amount: f32,
}

/// Notification event dispatched when a container transfer is finalized or aborted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerTransferNotification {
    pub tx_id: String,
    pub src_container_id: u64,
    pub dst_container_id: u64,
    pub item_instance_id: String,
    pub success: bool,
    pub error_message: Option<String>,
}

impl shardspan_core::DomainEvent for ContainerTransferNotification {}

impl TickSimulation {
    /// Simulation tick rate: 20 Hz (20 ticks per second).
    pub const TICK_RATE_HZ: u32 = 20;
    /// Tick duration interval: 50 milliseconds.
    pub const TICK_INTERVAL: Duration = Duration::from_millis(50);
    /// Tick delta time in seconds: 0.05s.
    pub const TICK_DT_SEC: f32 = 0.05;
    /// Bounded capacity of the client packet ingress queue (excess packets are dropped).
    pub const INPUT_CHANNEL_CAPACITY: usize = 8192;
    /// Bounded capacity of the client ACK queue (excess ACKs are dropped).
    pub const ACK_CHANNEL_CAPACITY: usize = 8192;
    /// Bounded capacity of the ability compensation queue.
    pub const COMPENSATION_CHANNEL_CAPACITY: usize = 4096;
    /// Bounded capacity of the container transfer notification queue.
    pub const TRANSFER_CHANNEL_CAPACITY: usize = 4096;
    /// Time-to-live for active outbound migration leases on donor nodes (strictly exceeds RPC timeout).
    pub const MIGRATION_LEASE_TTL: Duration = Duration::from_secs(10);
    /// Time-to-live for entity tombstones preventing stale-packet rehydration after despawn/migration.
    pub const TOMBSTONE_TTL: Duration = Duration::from_secs(60);
    /// Maximum number of custom properties allowed on a `PlaceObjectPacket`.
    pub const MAX_PLACE_OBJECT_PROPERTIES: usize = 64;
    /// Maximum byte length allowed for a `PlaceObjectPacket` property key.
    pub const MAX_PLACE_OBJECT_KEY_LEN: usize = 256;
    /// Maximum byte length allowed for a `PlaceObjectPacket` property value.
    pub const MAX_PLACE_OBJECT_VALUE_LEN: usize = 1024;
    /// Default hysteresis margin (world units) beyond owned bounds before boundary migration triggers.
    pub const DEFAULT_BOUNDARY_HYSTERESIS_MARGIN: f32 = 1.0;
    /// Default cooldown period (ticks) between migrations for the same entity.
    pub const DEFAULT_MIGRATION_COOLDOWN_TICKS: u64 = 20;

    /// Creates a new `TickSimulation` instance with default kinematic validation.
    pub fn new(node_id: u16, bounds: BoundingBox3D) -> Self {
        Self::with_kinematics(node_id, bounds, KinematicValidator::default())
    }

    /// Creates a new `TickSimulation` instance with a custom `KinematicValidator`.
    pub fn with_kinematics(
        node_id: u16,
        bounds: BoundingBox3D,
        kinematics: KinematicValidator,
    ) -> Self {
        let mut codecs = ComponentCodecRegistry::new();
        codecs.register::<shardspan_core::ActionQueue>("action_queue");
        codecs.register::<shardspan_core::AttributeSet>("attribute_set");
        codecs.register::<shardspan_core::action::CooldownTracker>("cooldown_tracker");

        let tick_systems: Vec<Box<dyn shardspan_core::TickSystem>> = vec![
            Box::new(shardspan_core::ActionTickSystem::new()),
            Box::new(shardspan_core::AttributeTickSystem),
            Box::new(shardspan_core::action::ActionCooldownSystem),
        ];

        let (ack_sender, ack_receiver) = tokio::sync::mpsc::channel(Self::ACK_CHANNEL_CAPACITY);
        let (input_sender, input_receiver) =
            tokio::sync::mpsc::channel(Self::INPUT_CHANNEL_CAPACITY);
        let (ability_compensation_sender, ability_compensation_receiver) =
            tokio::sync::mpsc::channel(Self::COMPENSATION_CHANNEL_CAPACITY);
        let (container_transfer_sender, container_transfer_receiver) =
            tokio::sync::mpsc::channel(Self::TRANSFER_CHANNEL_CAPACITY);

        let mut event_queue = EventQueue::new();
        event_queue.register_ephemeral::<shardspan_core::ActionProgressEvent>();
        event_queue.register_ephemeral::<shardspan_core::EntityDamagedEvent>();

        Self {
            node_id,
            entity_store: EntityStore::new(),
            octree: Octree::new(bounds),
            hooks: HookDispatcher::new(),
            kinematics,
            collision_world: std::sync::Arc::new(std::sync::RwLock::new(
                shardspan_core::collision::AabbCollisionWorld::new(),
            )),
            tick_counter: 0,
            ghost_store: GhostStore::new(),
            codecs,
            event_queue,
            packets: ModularPacketRouter::new(),
            tick_systems,
            plugin_manager: PluginManager::new(),
            aoi: AoiManager::new(),
            sectors: crate::sector::SectorManager::new(),
            instances: crate::instance::InstanceDomainManager::new(),
            next_world_object_seq: 1,
            pending_broadcast_jobs: Vec::new(),
            kinematic_states: HashMap::new(),
            migrating_leases: HashMap::new(),
            last_migration_ticks: HashMap::new(),
            session_epochs: HashMap::new(),
            tombstoned_entities: HashMap::new(),
            current_time: Instant::now(),
            last_tick_duration: Duration::from_millis(0),
            ack_sender,
            ack_receiver,
            input_sender,
            input_receiver,
            ability_compensation_sender,
            ability_compensation_receiver,
            container_transfer_sender,
            container_transfer_receiver,
            snapshot_sender: None,
            snapshot_interval_ticks: 20,
            world_id: 1,
            world_snapshotter: None,
            data_store: Arc::new(shardspan_storage::DataStore::new()),
            expected_migration_codecs: Vec::new(),
            last_snapshot_state: HashMap::new(),
            history: crate::history::SpatialHistoryBuffer::default(),
            script_reloader: None,
            combat_resolver: Arc::new(crate::combat_pipeline::DefaultCombatResolver),
            default_spawn_position: (0.0, 0.0, 0.0),
            default_collider_half_extents: (0.4, 0.9, 0.4),
            default_motion_mode: MotionMode::DiscreteGround,
            owned_bounds: vec![bounds],
            peer_partitions: Vec::new(),
            pending_migrations: Vec::new(),
            gateway_grpc_addr: std::env::var("GATEWAY_GRPC_ADDR")
                .unwrap_or_else(|_| "http://127.0.0.1:50050".to_string()),
            is_draining: false,
            rng_seed: 0,
            tick_recorder: None,
        }
    }

    /// Attaches or clears an optional deterministic [`crate::replay::TickRecorder`] hook.
    pub fn set_tick_recorder(&mut self, recorder: Option<Box<dyn crate::replay::TickRecorder>>) {
        self.tick_recorder = recorder;
    }

    /// Returns a cloned sender for pushing client input packets into the simulation ingress queue.
    pub fn input_sender(&self) -> tokio::sync::mpsc::Sender<QueuedClientInput> {
        self.input_sender.clone()
    }

    /// Enqueues an inbound client packet for processing on the next simulation tick.
    ///
    /// Never blocks: returns an error (and increments a drop metric) if the bounded queue is full.
    #[allow(clippy::result_large_err)]
    pub fn queue_client_input(
        &self,
        input: QueuedClientInput,
    ) -> Result<(), tokio::sync::mpsc::error::TrySendError<QueuedClientInput>> {
        try_enqueue_client_input(&self.input_sender, input)
    }

    /// Drains and processes all queued client input packets.
    ///
    /// This is the single authoritative client packet handler: epoch fencing, tombstone checks,
    /// lazy player hydration, anti-spoofing and plugin hook fallbacks all live here so the network
    /// layer only has to enqueue into the bounded ingress channel.
    pub fn drain_client_inputs(&mut self) {
        while let Ok(input) = self.input_receiver.try_recv() {
            self.handle_client_input(input);
        }
    }

    fn handle_client_input(&mut self, input: QueuedClientInput) {
        let guid = Guid::from_raw(input.entity_guid);
        if !self.is_valid_upstream_epoch(guid, input.session_epoch) {
            metrics::counter!("mmo_node_stale_epoch_packets_dropped_total").increment(1);
            return;
        }

        if !self.entity_store.contains_guid(guid) {
            if self.tombstoned_entities.contains_key(&guid) {
                metrics::counter!("mmo_node_stale_epoch_packets_dropped_total").increment(1);
                return;
            }
            if guid.entity_type() != shardspan_core::EntityType::Player
                || matches!(
                    input.packet,
                    shardspan_schema::client::ClientPacket::ClientAck(_)
                )
            {
                return;
            }
            let initial_snapshot = match &input.packet {
                shardspan_schema::client::ClientPacket::Movement(m)
                    if self.is_spawn_position_traversable(
                        (m.position.x, m.position.y, m.position.z),
                        self.default_collider_half_extents,
                    ) =>
                {
                    Some(shardspan_storage::EntitySnapshot {
                        guid: guid.raw(),
                        position: (m.position.x, m.position.y, m.position.z),
                        rotation: m.yaw,
                        attributes: serde_json::Value::Null,
                        state_blob: None,
                        version: 1,
                        timestamp: 0,
                    })
                }
                _ => None,
            };
            let pos = self.hydrate_player_session(
                guid,
                input.session_id,
                input.session_epoch,
                initial_snapshot.as_ref(),
                80.0,
            );
            self.hooks.dispatch_with_entities(
                &shardspan_core::Event::OnSpawn {
                    entity: guid,
                    position: pos,
                },
                &mut self.entity_store,
            );
        }

        if self.is_migrating(guid) {
            return;
        }

        match input.packet {
            shardspan_schema::client::ClientPacket::ClientAck(ack) => {
                self.aoi.process_ack(
                    ack.session_id,
                    ack.observed_tick,
                    ack.ack_mask,
                    self.tick_counter,
                );
            }
            shardspan_schema::client::ClientPacket::Movement(m) => {
                if input.entity_guid != 0 && m.entity_id != input.entity_guid {
                    tracing::warn!("Spoofed movement entity_id rejected");
                    metrics::counter!("mmo_node_spoofed_packets_dropped_total").increment(1);
                    return;
                }
                match self.process_client_move_with_seq(
                    guid,
                    (m.position.x, m.position.y, m.position.z),
                    m.sequence,
                ) {
                    Ok(_) => {
                        metrics::counter!("mmo_node_client_movements_processed_total").increment(1);
                    }
                    Err(snap_back) => {
                        let correction = shardspan_schema::client::MovementCorrectionPacket {
                            entity_id: guid.raw(),
                            corrected_position: shardspan_schema::client::Vec3::new(
                                snap_back.0,
                                snap_back.1,
                                snap_back.2,
                            ),
                            corrected_velocity: shardspan_schema::client::Vec3::new(0.0, 0.0, 0.0),
                            sequence: m.sequence,
                            reason:
                                shardspan_schema::client::MovementCorrectionReason::KinematicViolation
                                    .into(),
                        };
                        self.pending_broadcast_jobs
                            .push(crate::aoi::AoiBroadcastJob {
                                session_id: input.session_id,
                                player_guid: guid,
                                packets: vec![
                                    shardspan_schema::client::ClientPacket::MovementCorrection(
                                        correction,
                                    ),
                                ],
                            });
                        metrics::counter!("mmo_node_movement_corrections_total").increment(1);
                    }
                }
            }
            shardspan_schema::client::ClientPacket::PlaceObject(po) => {
                match self.handle_place_object(guid, &po) {
                    Ok(_) => {
                        metrics::counter!("mmo_node_place_object_success_total").increment(1);
                    }
                    Err(_) => {
                        metrics::counter!("mmo_node_place_object_failed_total").increment(1);
                    }
                }
            }
            shardspan_schema::client::ClientPacket::InteractObject(io) => {
                if self.handle_interact_object(guid, &io) {
                    metrics::counter!("mmo_node_interact_object_success_total").increment(1);
                } else {
                    metrics::counter!("mmo_node_interact_object_failed_total").increment(1);
                }
            }
            shardspan_schema::client::ClientPacket::WorldObjectResync(resync) => {
                if let Some(spawn) = self.handle_world_object_resync(guid, &resync) {
                    self.pending_broadcast_jobs
                        .push(crate::aoi::AoiBroadcastJob {
                            session_id: input.session_id,
                            player_guid: guid,
                            packets: vec![
                                shardspan_schema::client::ClientPacket::WorldObjectSpawn(spawn),
                            ],
                        });
                    metrics::counter!("mmo_node_world_object_resync_success_total").increment(1);
                } else {
                    metrics::counter!("mmo_node_world_object_resync_dropped_total").increment(1);
                }
            }
            shardspan_schema::client::ClientPacket::Interaction(interact) => {
                if input.entity_guid != 0
                    && interact.source_guid != 0
                    && interact.source_guid != input.entity_guid
                {
                    tracing::warn!("Spoofed interaction source_guid rejected");
                    metrics::counter!("mmo_node_spoofed_packets_dropped_total").increment(1);
                    return;
                }
                let (module_id, sub_opcode) = if interact.action_id > 0xFFFF {
                    (
                        (interact.action_id >> 16) as u16,
                        (interact.action_id & 0xFFFF) as u16,
                    )
                } else {
                    (
                        interact.action_id as u16,
                        match interact.interaction_type {
                            shardspan_schema::client::InteractionType::Custom(sub) => sub as u16,
                            _ => 0,
                        },
                    )
                };
                if self.packets.has_module(module_id) {
                    match self.packets.dispatch_with_events(
                        module_id,
                        sub_opcode,
                        guid,
                        &interact.payload,
                        &mut self.entity_store,
                        &mut self.event_queue,
                    ) {
                        Ok(response_payload) => {
                            if let Some(payload) = response_payload {
                                self.pending_broadcast_jobs
                                    .push(crate::aoi::AoiBroadcastJob {
                                        session_id: input.session_id,
                                        player_guid: guid,
                                        packets: vec![
                                        shardspan_schema::client::ClientPacket::InteractionResult(
                                            shardspan_schema::client::InteractionResultPacket {
                                                action_id: interact.action_id,
                                                success: true,
                                                error_code: 0,
                                                payload,
                                            },
                                        ),
                                    ],
                                    });
                            }
                            metrics::counter!("mmo_node_modular_packet_success_total").increment(1);
                        }
                        Err(_) => {
                            metrics::counter!("mmo_node_modular_packet_error_total").increment(1);
                        }
                    }
                    self.flush_outbound_module_messages();
                } else {
                    let target = Guid::from_raw(interact.target_guid);
                    let ctx = self.hooks.dispatch_with_entities(
                        &shardspan_core::Event::BeforeInteract {
                            initiator: guid,
                            target,
                            action_id: interact.action_id,
                        },
                        &mut self.entity_store,
                    );
                    if ctx.is_canceled() {
                        return;
                    }
                    self.hooks.dispatch_with_entities(
                        &shardspan_core::Event::OnInteract {
                            initiator: guid,
                            target,
                            action_id: interact.action_id,
                        },
                        &mut self.entity_store,
                    );
                }
            }
            _ => {}
        }
    }

    /// Configures an external or custom `CollisionWorld` implementation for authoritative simulation.
    pub fn with_collision_world(
        mut self,
        collision_world: std::sync::Arc<
            std::sync::RwLock<dyn shardspan_core::collision::CollisionWorld>,
        >,
    ) -> Self {
        self.collision_world = collision_world;
        self
    }

    /// Configures the default unobstructed spawn position for new player sessions.
    pub fn with_default_spawn_position(mut self, position: (f32, f32, f32)) -> Self {
        self.default_spawn_position = position;
        self
    }

    /// Updates the default unobstructed spawn position for new player sessions.
    pub fn set_default_spawn_position(&mut self, position: (f32, f32, f32)) {
        self.default_spawn_position = position;
    }

    /// Configures the default kinematic motion mode for newly tracked entities.
    pub fn with_default_motion_mode(mut self, mode: MotionMode) -> Self {
        self.default_motion_mode = mode;
        self
    }

    /// Updates the default kinematic motion mode for newly tracked entities.
    pub fn set_default_motion_mode(&mut self, mode: MotionMode) {
        self.default_motion_mode = mode;
    }

    /// Returns `true` if `pos` is finite, inside world bounds, and free of static obstacle collisions
    /// for an entity with `collider_half_extents`.
    pub fn is_spawn_position_traversable(
        &self,
        pos: (f32, f32, f32),
        collider_half_extents: (f32, f32, f32),
    ) -> bool {
        if !pos.0.is_finite() || !pos.1.is_finite() || !pos.2.is_finite() {
            return false;
        }
        if !self.octree.bounds.contains(pos) {
            return false;
        }
        let Ok(cw) = self.collision_world.read() else {
            return false;
        };
        let point = shardspan_core::Vec3::new(pos.0, pos.1, pos.2);
        if !cw.is_point_traversable(point) {
            return false;
        }
        if collider_half_extents.0 > 0.0
            && collider_half_extents.1 > 0.0
            && collider_half_extents.2 > 0.0
        {
            let aabb = BoundingBox3D::new(
                (
                    pos.0 - collider_half_extents.0,
                    pos.1 - collider_half_extents.1,
                    pos.2 - collider_half_extents.2,
                ),
                (
                    pos.0 + collider_half_extents.0,
                    pos.1 + collider_half_extents.1,
                    pos.2 + collider_half_extents.2,
                ),
            );
            if cw
                .sweep_test(
                    &aabb,
                    shardspan_core::Vec3::new(1e-4, 0.0, 0.0),
                    shardspan_core::SpatialQueryFilter::all(),
                )
                .is_some()
            {
                return false;
            }
        }
        true
    }

    /// Resolves a traversable spawn position from `candidate`, falling back to
    /// `self.default_spawn_position` or a nearby unobstructed XZ offset if obstructed.
    fn resolve_traversable_spawn_position(&self, candidate: (f32, f32, f32)) -> (f32, f32, f32) {
        let half_extents = self.default_collider_half_extents;
        if self.is_spawn_position_traversable(candidate, half_extents) {
            return candidate;
        }
        let base = self.default_spawn_position;
        if self.is_spawn_position_traversable(base, half_extents) {
            return base;
        }
        const RADII: [f32; 4] = [1.5, 3.0, 5.0, 8.0];
        const DIRS: [(f32, f32); 8] = [
            (0.0, 1.0),
            (1.0, 0.0),
            (0.0, -1.0),
            (-1.0, 0.0),
            (0.707_106_77, 0.707_106_77),
            (-0.707_106_77, 0.707_106_77),
            (0.707_106_77, -0.707_106_77),
            (-0.707_106_77, -0.707_106_77),
        ];
        for radius in RADII {
            for (dx, dz) in DIRS {
                let probe = (base.0 + dx * radius, base.1, base.2 + dz * radius);
                if self.is_spawn_position_traversable(probe, half_extents) {
                    return probe;
                }
            }
        }
        base
    }

    /// Authoritatively registers a world object and synchronizes its bounds with the collision world.
    pub fn insert_world_object(
        &mut self,
        obj: shardspan_core::world::WorldObject,
    ) -> Option<shardspan_core::world::WorldObject> {
        let id = obj.object_id;
        let bounds = obj.bounds;
        if let Some(ref ws) = self.world_snapshotter {
            ws.mark_object_dirty(self.world_id, &obj);
        }
        let prev = self.sectors.insert_object(obj);
        if let Ok(mut collision) = self.collision_world.write() {
            collision.register_obstacle(id, bounds);
        }
        prev
    }

    /// Authoritatively removes a world object and synchronizes its bounds with the collision world.
    pub fn remove_world_object(
        &mut self,
        object_id: Guid,
    ) -> Option<shardspan_core::world::WorldObject> {
        let prev = self.sectors.remove_object(object_id);
        if prev.is_some() {
            if let Ok(mut collision) = self.collision_world.write() {
                collision.unregister_obstacle(object_id);
            }
        }
        prev
    }

    /// Validates whether an incoming upstream packet from a gateway carries a valid (non-stale) session epoch.
    pub fn is_valid_upstream_epoch(&self, guid: Guid, packet_epoch: u64) -> bool {
        let current_epoch = *self.session_epochs.get(&guid).unwrap_or(&0);
        packet_epoch >= current_epoch
    }

    /// Returns a cloned sender for pushing client ACKs into the non-blocking channel.
    pub fn ack_sender(
        &self,
    ) -> tokio::sync::mpsc::Sender<shardspan_schema::client::ClientAckPacket> {
        self.ack_sender.clone()
    }

    /// Returns a cloned sender for container transfer notifications.
    pub fn container_transfer_sender(
        &self,
    ) -> tokio::sync::mpsc::Sender<ContainerTransferNotification> {
        self.container_transfer_sender.clone()
    }

    /// Enqueues a container transfer notification into the simulation node's non-blocking channel.
    pub fn queue_container_transfer(&self, notif: ContainerTransferNotification) {
        if self.container_transfer_sender.try_send(notif).is_err() {
            metrics::counter!("mmo_node_ingress_dropped_total", "queue" => "container_transfer")
                .increment(1);
        }
    }

    /// Queues a client ACK into the simulation's non-blocking channel.
    pub fn queue_client_ack(&self, ack: shardspan_schema::client::ClientAckPacket) {
        if self.ack_sender.try_send(ack).is_err() {
            metrics::counter!("mmo_node_ingress_dropped_total", "queue" => "ack").increment(1);
        }
    }

    /// Returns a cloned sender for pushing ability compensation events into the non-blocking channel.
    pub fn ability_compensation_sender(&self) -> tokio::sync::mpsc::Sender<AbilityCompensation> {
        self.ability_compensation_sender.clone()
    }

    /// Queues an ability compensation event into the simulation's non-blocking channel.
    pub fn queue_ability_compensation(&self, comp: AbilityCompensation) {
        if self.ability_compensation_sender.try_send(comp).is_err() {
            metrics::counter!("mmo_node_ingress_dropped_total", "queue" => "compensation")
                .increment(1);
        }
    }

    /// Sets or attaches the asynchronous snapshot sender pipeline.
    pub fn set_snapshot_sender(
        &mut self,
        sender: tokio::sync::mpsc::Sender<crate::snapshotter::SnapshotPayload>,
    ) {
        self.snapshot_sender = Some(sender);
    }

    /// Sets the interval (in simulation ticks) between periodic entity state snapshots.
    pub fn set_snapshot_interval_ticks(&mut self, ticks: u64) {
        self.snapshot_interval_ticks = ticks.max(1);
    }

    /// Attaches the asynchronous write-behind world object snapshotter for the given `world_id`.
    pub fn set_world_snapshotter(
        &mut self,
        world_id: u64,
        snapshotter: Arc<crate::world_snapshotter::WorldObjectWriteBehindSnapshotter>,
    ) {
        self.world_id = world_id;
        self.world_snapshotter = Some(snapshotter);
    }

    /// Replaces the attached schemaless `DataStore` (`DocumentStore`).
    pub fn set_data_store(&mut self, data_store: Arc<shardspan_storage::DataStore>) {
        self.data_store = data_store;
    }

    /// Returns a shared reference to the attached schemaless `DataStore` (`DocumentStore`).
    pub fn data_store(&self) -> &Arc<shardspan_storage::DataStore> {
        &self.data_store
    }

    /// Registers a component codec tag name that must be present for live entity migration.
    pub fn require_migration_codec(&mut self, tag: impl Into<String>) {
        let tag = tag.into();
        if !self.expected_migration_codecs.contains(&tag) {
            self.expected_migration_codecs.push(tag);
        }
    }

    /// Registers multiple component codec tag names required for live entity migration.
    pub fn require_migration_codecs<I, S>(&mut self, tags: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for tag in tags {
            self.require_migration_codec(tag);
        }
    }

    /// Returns the current simulation monotonic timestamp.
    pub fn current_time(&self) -> Instant {
        self.current_time
    }

    /// Overrides the current simulation monotonic timestamp.
    pub fn set_current_time(&mut self, time: Instant) {
        self.current_time = time;
    }

    /// Advances the simulation monotonic timestamp by the given duration.
    pub fn advance_time(&mut self, duration: Duration) {
        self.current_time += duration;
    }

    /// Returns an immutable reference to the ghost store.
    pub fn ghost_store(&self) -> &GhostStore {
        &self.ghost_store
    }

    /// Returns a mutable reference to the ghost store.
    pub fn ghost_store_mut(&mut self) -> &mut GhostStore {
        &mut self.ghost_store
    }

    /// Wraps this simulation instance in a shared asynchronous `RwLock`.
    pub fn into_shared(self) -> Arc<RwLock<Self>> {
        Arc::new(RwLock::new(self))
    }

    /// Creates a [`NodeServiceImpl`] backed by a shared simulation instance.
    pub async fn create_service(shared_sim: Arc<RwLock<Self>>) -> NodeServiceImpl {
        let (input_tx, ghost_store) = {
            let guard = shared_sim.read().await;
            (guard.input_sender(), guard.ghost_store.clone())
        };
        NodeServiceImpl::new(shared_sim, input_tx, ghost_store)
    }

    /// Creates a [`GhostBroadcaster`] configured for this simulation node.
    pub fn create_ghost_broadcaster(&self, boundary_margin: f32) -> GhostBroadcaster {
        GhostBroadcaster::new(self.node_id as u32, boundary_margin)
    }

    /// Checks whether an entity currently holds an active migration lease.
    pub fn is_migrating(&self, guid: Guid) -> bool {
        self.migrating_leases.contains_key(&guid)
    }

    /// Acquires a migration lease for an entity, freezing its movement and mutations.
    ///
    /// Returns `true` if the lease was acquired, or `false` if already migrating or entity not found.
    pub fn acquire_migration_lease(&mut self, guid: Guid) -> bool {
        if !self.entity_store.contains_guid(guid) || self.is_migrating(guid) {
            return false;
        }
        self.migrating_leases.insert(guid, self.current_time);
        true
    }

    /// Releases a migration lease for an entity.
    pub fn release_migration_lease(&mut self, guid: Guid) -> bool {
        self.migrating_leases.remove(&guid).is_some()
    }

    /// Sets the last migration tick for an entity to enforce cooldowns.
    pub fn set_last_migration_tick(&mut self, guid: Guid, tick: u64) {
        self.last_migration_ticks.insert(guid, tick);
    }

    /// Returns the last migration tick for an entity, if recorded.
    pub fn get_last_migration_tick(&self, guid: Guid) -> Option<u64> {
        self.last_migration_ticks.get(&guid).copied()
    }

    /// Checks whether an entity is currently in migration cooldown.
    pub fn is_in_migration_cooldown(&self, guid: Guid, cooldown_ticks: u64) -> bool {
        if let Some(&last_tick) = self.last_migration_ticks.get(&guid) {
            self.tick_counter < last_tick + cooldown_ticks
        } else {
            false
        }
    }

    /// Returns `true` if `pos` falls inside any spatial partition currently owned by this node.
    ///
    /// Standby nodes (empty `owned_bounds` with non-empty `peer_partitions`) own no positions.
    /// Unconfigured standalone simulations (both `owned_bounds` and `peer_partitions` empty)
    /// fall back to `self.octree.bounds.contains(pos)`.
    pub fn owns_position(&self, pos: (f32, f32, f32)) -> bool {
        if !self.owned_bounds.is_empty() {
            self.owned_bounds.iter().any(|b| b.contains(pos))
        } else if !self.peer_partitions.is_empty() {
            false
        } else {
            self.octree.bounds.contains(pos)
        }
    }

    /// Computes the minimum Euclidean distance from `pos` to this node's owned bounds.
    ///
    /// Returns `0.0` when `pos` lies inside or on the boundary of any owned partition.
    pub fn distance_to_owned_bounds(&self, pos: (f32, f32, f32)) -> f32 {
        if self.owned_bounds.is_empty() {
            self.octree.bounds.distance_to_point(pos)
        } else {
            self.owned_bounds
                .iter()
                .map(|b| b.distance_to_point(pos))
                .fold(f32::INFINITY, f32::min)
        }
    }

    /// Evaluates whether a proposed movement qualifies for boundary migration across partitions.
    ///
    /// Returns `true` if `new_pos` is outside local owned bounds by at least `margin` world units,
    /// the entity is not currently migrating, and migration cooldown has elapsed.
    pub fn check_boundary_migration(
        &self,
        guid: Guid,
        new_pos: (f32, f32, f32),
        margin: f32,
        cooldown_ticks: u64,
    ) -> bool {
        // Child entities attached to a parent platform never trigger independent boundary migration
        if let Some(entity) = self.entity_store.get_by_guid(guid) {
            if entity.parent_guid.is_some() {
                return false;
            }
        }
        if self.is_migrating(guid) || self.is_in_migration_cooldown(guid, cooldown_ticks) {
            return false;
        }
        self.distance_to_owned_bounds(new_pos) >= margin
    }

    /// Finds the peer node `(node_id, node_address)` responsible for `pos`.
    ///
    /// Prefers the first peer partition whose bounding box strictly contains `pos`, falling back
    /// to the nearest peer partition with a non-empty dialable address.
    pub fn find_peer_for_position(&self, pos: (f32, f32, f32)) -> Option<(u32, String)> {
        if let Some((_bounds, node_id, addr)) = self
            .peer_partitions
            .iter()
            .find(|(b, _nid, addr)| b.contains(pos) && !addr.trim().is_empty())
        {
            return Some((*node_id, addr.trim().to_string()));
        }

        self.peer_partitions
            .iter()
            .filter(|(_b, _nid, addr)| !addr.trim().is_empty())
            .min_by(|a, b| {
                a.0.distance_to_point(pos)
                    .total_cmp(&b.0.distance_to_point(pos))
            })
            .map(|(_b, node_id, addr)| (*node_id, addr.trim().to_string()))
    }

    /// Applies an authoritative topology partition layout received from the Director.
    ///
    /// Updates `owned_bounds` and `peer_partitions`, and expands `self.octree.bounds` (rebuilding
    /// the octree from `entity_store`) whenever any partition extends beyond current octree bounds.
    pub fn apply_topology_partitions(&mut self, partitions: &[(BoundingBox3D, u32, String)]) {
        if partitions.is_empty() {
            return;
        }

        let self_node_id = u32::from(self.node_id);
        let mut next_owned = Vec::new();
        let mut next_peers = Vec::new();
        let mut min = self.octree.bounds.min;
        let mut max = self.octree.bounds.max;

        for (bounds, nid, addr) in partitions {
            min.0 = min.0.min(bounds.min.0);
            min.1 = min.1.min(bounds.min.1);
            min.2 = min.2.min(bounds.min.2);
            max.0 = max.0.max(bounds.max.0);
            max.1 = max.1.max(bounds.max.1);
            max.2 = max.2.max(bounds.max.2);

            if *nid == self_node_id {
                next_owned.push(*bounds);
            } else if !addr.trim().is_empty() {
                next_peers.push((*bounds, *nid, addr.trim().to_string()));
            }
        }

        self.owned_bounds = next_owned;
        self.peer_partitions = next_peers;

        let expanded_bounds = BoundingBox3D::new(min, max);
        if expanded_bounds != self.octree.bounds {
            let mut rebuilt = Octree::with_config(
                expanded_bounds,
                self.octree.max_entities_per_leaf,
                self.octree.min_entities_to_merge,
            );
            for (_key, entity) in self.entity_store.iter() {
                rebuilt.insert(entity.guid, entity.position);
            }
            self.octree = rebuilt;
        }
    }

    /// Counts entities currently residing within this node's owned partitions.
    pub fn owned_entity_count(&self) -> u32 {
        if self.owned_bounds.is_empty() && !self.peer_partitions.is_empty() {
            return 0;
        }
        self.entity_store
            .iter()
            .filter(|(_key, entity)| self.owns_position(entity.position))
            .count() as u32
    }

    fn append_entity_migration_batch(
        &self,
        root_guid: Guid,
        include_owned: bool,
        seen_guids: &mut HashSet<Guid>,
        batches: &mut HashMap<(u32, String), Vec<Guid>>,
    ) {
        let Some(entity) = self.entity_store.get_by_guid(root_guid) else {
            return;
        };
        if entity.parent_guid.is_some()
            || self.sectors.get_object(root_guid).is_some()
            || self.is_migrating(root_guid)
            || self.tombstoned_entities.contains_key(&root_guid)
            || (!include_owned && self.owns_position(entity.position))
        {
            return;
        }
        let Some(peer) = self.find_peer_for_position(entity.position) else {
            return;
        };

        let group: Vec<Guid> = self
            .collect_migration_group(root_guid)
            .into_iter()
            .filter(|guid| {
                !self.is_migrating(*guid)
                    && !self.tombstoned_entities.contains_key(guid)
                    && self.sectors.get_object(*guid).is_none()
                    && seen_guids.insert(*guid)
            })
            .collect();

        if !group.is_empty() {
            batches.entry(peer).or_default().extend(group);
        }
    }

    /// Collects all movable root entities (plus attached hierarchy descendants) currently outside
    /// `owned_bounds`, grouped by destination peer `(node_id, node_address)`.
    pub fn collect_entities_for_peer_partitions(&self) -> HashMap<(u32, String), Vec<Guid>> {
        let mut batches = HashMap::new();
        let mut seen_guids = HashSet::new();
        for (_key, entity) in self.entity_store.iter() {
            self.append_entity_migration_batch(entity.guid, false, &mut seen_guids, &mut batches);
        }
        batches
    }

    /// Collects all movable root entities (including those still within `owned_bounds`) plus their
    /// attached hierarchy descendants for graceful node drain, grouped by destination peer.
    pub fn collect_all_entities_for_drain(&self) -> HashMap<(u32, String), Vec<Guid>> {
        let mut batches = HashMap::new();
        let mut seen_guids = HashSet::new();
        for (_key, entity) in self.entity_store.iter() {
            self.append_entity_migration_batch(entity.guid, true, &mut seen_guids, &mut batches);
        }
        batches
    }

    /// Drains queued boundary-crossing entity GUIDs and groups deduplicated migration hierarchies
    /// by destination peer `(node_id, node_address)`.
    pub fn drain_boundary_migrations_by_peer(&mut self) -> HashMap<(u32, String), Vec<Guid>> {
        let pending = std::mem::take(&mut self.pending_migrations);
        let mut batches = HashMap::new();
        let mut seen_guids = HashSet::new();
        for root_guid in pending {
            self.append_entity_migration_batch(root_guid, false, &mut seen_guids, &mut batches);
        }
        batches
    }

    /// Collects an entity and all its transitive hierarchy descendants as an atomic migration group.
    pub fn collect_migration_group(&self, root_guid: Guid) -> Vec<Guid> {
        self.entity_store.collect_hierarchy_group(root_guid)
    }

    /// Collects all entity GUIDs currently residing inside the specified bounding box volume.
    pub fn find_entities_in_bounds(&self, bounds: &BoundingBox3D) -> Vec<Guid> {
        self.octree.query_range(bounds)
    }

    /// Spawns an entity into both `EntityStore` and `Octree`, dispatching `OnSpawn`.
    ///
    /// Returns `true` if the entity was successfully spawned within octree boundaries.
    pub fn spawn_entity(&mut self, guid: Guid, position: (f32, f32, f32)) -> bool {
        if !self.octree.bounds.contains(position) {
            return false;
        }

        self.entity_store.spawn(guid, position);
        self.octree.insert(guid, position);
        self.hooks.dispatch_with_entities(
            &Event::OnSpawn {
                entity: guid,
                position,
            },
            &mut self.entity_store,
        );
        true
    }

    /// Authoritatively handles a client `PlaceObject` request: validates rate limit, range,
    /// line of sight and non-penetration, then spawns the object into the sector index.
    ///
    /// Returns the new object's GUID on success.
    pub fn handle_place_object(
        &mut self,
        player: Guid,
        packet: &shardspan_schema::client::PlaceObjectPacket,
    ) -> Result<Guid, crate::sector::PlacementError> {
        use shardspan_core::container::ContainerOwner;
        use shardspan_core::world::{Transform3D, WorldObject};

        let player_pos = self
            .entity_store
            .get_by_guid(player)
            .map(|e| e.position)
            .unwrap_or((0.0, 0.0, 0.0));
        let pos = (packet.pos.x, packet.pos.y, packet.pos.z);
        if !pos.0.is_finite() || !pos.1.is_finite() || !pos.2.is_finite() {
            return Err(crate::sector::PlacementError::InvalidTransform(
                "Position coordinates must be finite".to_string(),
            ));
        }

        let rot = packet.rot;
        if !rot.0.is_finite() || !rot.1.is_finite() || !rot.2.is_finite() || !rot.3.is_finite() {
            return Err(crate::sector::PlacementError::InvalidTransform(
                "Rotation quaternion components must be finite".to_string(),
            ));
        }
        let rot_len_sq = rot.0 * rot.0 + rot.1 * rot.1 + rot.2 * rot.2 + rot.3 * rot.3;
        if (rot_len_sq - 1.0).abs() > 0.05 {
            return Err(crate::sector::PlacementError::InvalidTransform(
                "Rotation quaternion must be normalized".to_string(),
            ));
        }

        let scale_raw = (packet.scale.x, packet.scale.y, packet.scale.z);
        if !scale_raw.0.is_finite() || !scale_raw.1.is_finite() || !scale_raw.2.is_finite() {
            return Err(crate::sector::PlacementError::InvalidTransform(
                "Scale dimensions must be finite".to_string(),
            ));
        }
        // Clamp scale dimensions to safe bounds [0.01, 100.0] to prevent spatial index poisoning
        let scale = (
            scale_raw.0.abs().clamp(0.01, 100.0),
            scale_raw.1.abs().clamp(0.01, 100.0),
            scale_raw.2.abs().clamp(0.01, 100.0),
        );

        // Validate custom properties count and string lengths before spatial/rate checks
        if packet.properties.len() > Self::MAX_PLACE_OBJECT_PROPERTIES {
            return Err(crate::sector::PlacementError::InvalidProperties(format!(
                "Property count {} exceeds maximum of {}",
                packet.properties.len(),
                Self::MAX_PLACE_OBJECT_PROPERTIES
            )));
        }
        for (k, v) in &packet.properties {
            if k.len() > Self::MAX_PLACE_OBJECT_KEY_LEN {
                return Err(crate::sector::PlacementError::InvalidProperties(format!(
                    "Property key length {} exceeds maximum of {}",
                    k.len(),
                    Self::MAX_PLACE_OBJECT_KEY_LEN
                )));
            }
            if v.len() > Self::MAX_PLACE_OBJECT_VALUE_LEN {
                return Err(crate::sector::PlacementError::InvalidProperties(format!(
                    "Property value length {} exceeds maximum of {}",
                    v.len(),
                    Self::MAX_PLACE_OBJECT_VALUE_LEN
                )));
            }
        }

        // Prefab footprint is plugin-defined; core uses the scaled unit cube centered on pos.
        let half = (0.5 * scale.0, 0.5 * scale.1, 0.5 * scale.2);
        let bounds = BoundingBox3D::new(
            (pos.0 - half.0, pos.1 - half.1, pos.2 - half.2),
            (pos.0 + half.0, pos.1 + half.1, pos.2 + half.2),
        );
        self.sectors
            .validate_placement_at(player, player_pos, pos, &bounds, self.current_time)?;

        let seq = self.next_world_object_seq;
        self.next_world_object_seq = self.next_world_object_seq.wrapping_add(1);
        let object_id = Guid::new(shardspan_core::EntityType::DynamicObject, self.node_id, seq);
        let mut obj = WorldObject::new(
            object_id,
            packet.prefab_id,
            Transform3D::new(pos, rot, scale),
            bounds,
            ContainerOwner::Character(player.raw()),
        );
        obj.properties = packet.properties.clone();
        self.sectors.insert_object(obj);
        if let Ok(mut collision) = self.collision_world.write() {
            collision.register_obstacle(object_id, bounds);
        }
        Ok(object_id)
    }

    /// Handles a client `InteractObject` request, validating range, interactivity, and plugin hooks.
    /// Returns `true` if the interaction is permitted and not vetoed; plugins react via hooks/events.
    pub fn handle_interact_object(
        &mut self,
        player: Guid,
        packet: &shardspan_schema::client::InteractObjectPacket,
    ) -> bool {
        use shardspan_core::world::world_object_flags;
        let Some(ent) = self.entity_store.get_by_guid(player) else {
            return false;
        };
        let target_guid = Guid::from_raw(packet.object_id);
        let Some(obj) = self.sectors.get_object(target_guid) else {
            return false;
        };
        if !obj.has_flag(world_object_flags::INTERACTIVE)
            || obj.has_flag(world_object_flags::LOCKED)
        {
            return false;
        }
        if obj.bounds.distance_to_point(ent.position) > crate::sector::MAX_INTERACTION_DISTANCE {
            return false;
        }

        let ctx = self.hooks.dispatch_with_entities(
            &Event::BeforeInteract {
                initiator: player,
                target: target_guid,
                action_id: packet.action_type,
            },
            &mut self.entity_store,
        );
        if ctx.is_canceled() {
            return false;
        }

        self.hooks.dispatch_with_entities(
            &Event::OnInteract {
                initiator: player,
                target: target_guid,
                action_id: packet.action_type,
            },
            &mut self.entity_store,
        );

        true
    }

    /// Authoritatively handles a client `WorldObjectResync` request with token-bucket rate limiting,
    /// protecting the server against state-serialization DOS attacks.
    pub fn handle_world_object_resync(
        &mut self,
        player: Guid,
        packet: &shardspan_schema::client::WorldObjectResyncPacket,
    ) -> Option<shardspan_schema::client::WorldObjectSpawnPacket> {
        if !self.sectors.check_rate_limit_at(player, self.current_time) {
            return None;
        }
        let obj = self.sectors.get_object(Guid::from_raw(packet.object_id))?;
        Some(crate::aoi::build_spawn_packet(obj))
    }

    /// Despawns an entity by GUID from both `EntityStore` and `Octree`, dispatching `OnDespawn`.
    ///
    /// Returns `true` if the entity existed and was removed.
    pub fn despawn_entity(&mut self, guid: Guid) -> bool {
        self.kinematic_states.remove(&guid);
        self.migrating_leases.remove(&guid);
        self.last_migration_ticks.remove(&guid);
        self.session_epochs.remove(&guid);
        self.last_snapshot_state.remove(&guid);
        self.tombstoned_entities.insert(guid, self.current_time);
        self.aoi.unregister_by_guid(guid);
        self.sectors.clear_rate_limit(guid);
        self.instances.remove_entity_at(guid, self.current_time);
        if let Some(entity) = self.entity_store.despawn_by_guid(guid) {
            if !self.octree.remove(guid, entity.position) {
                self.octree.remove_by_guid(guid);
            }
            self.hooks.dispatch(&Event::OnDespawn { entity: guid });
            self.event_queue.push(EntityDespawnEvent { guid });
            true
        } else {
            false
        }
    }

    /// Updates and fences the session epoch for a player GUID.
    ///
    /// Returns `true` if `session_epoch` is greater than or equal to the current epoch.
    pub fn update_session_epoch(&mut self, guid: Guid, session_epoch: u64) -> bool {
        let current_epoch = *self.session_epochs.get(&guid).unwrap_or(&0);
        if session_epoch >= current_epoch {
            self.session_epochs.insert(guid, session_epoch);
            true
        } else {
            false
        }
    }

    /// Hydrates or restores a player entity session upon authentication/login.
    ///
    /// Restores position, rotation, and serialized components from `saved_snapshot` if provided,
    /// initializes kinematic tracking, registers AoI interest observer, and updates session epoch fencing.
    ///
    /// Returns the initial spawn/restored world position.
    pub fn hydrate_player_session(
        &mut self,
        guid: Guid,
        session_id: u64,
        session_epoch: u64,
        saved_snapshot: Option<&shardspan_storage::EntitySnapshot>,
        aoi_radius: f32,
    ) -> (f32, f32, f32) {
        self.tombstoned_entities.remove(&guid);
        if !self.update_session_epoch(guid, session_epoch) {
            return self
                .entity_store
                .get_by_guid(guid)
                .map(|e| e.position)
                .unwrap_or((0.0, 0.0, 0.0));
        }

        let (candidate_pos, rot) = saved_snapshot
            .map(|s| (s.position, s.rotation))
            .unwrap_or((self.default_spawn_position, 0.0));
        let pos = self.resolve_traversable_spawn_position(candidate_pos);

        let mut entity = shardspan_core::Entity::new(guid, pos);
        entity.rotation = rot;

        if let Some(snap) = saved_snapshot {
            if let Some(ref blob) = snap.state_blob {
                if !blob.is_empty() {
                    let _ = self
                        .codecs
                        .deserialize_binary_into(blob, &mut entity.components);
                }
            } else if !snap.attributes.is_null() {
                let _ = self
                    .codecs
                    .deserialize_into(&snap.attributes, &mut entity.components);
            }
        }

        self.octree.remove_by_guid(guid);
        self.entity_store.insert_entity(entity);
        self.octree.insert(guid, pos);

        let mut k_state = EntityKinematicState::new(self.current_time).with_position(pos);
        k_state.initialized = true;
        k_state.motion_mode = self.default_motion_mode;
        self.kinematic_states.insert(guid, k_state);

        let aoi_config = crate::aoi::ObserverConfig {
            base_radius: aoi_radius,
            ..Default::default()
        };
        self.aoi.register_observer(session_id, guid, aoi_config);
        pos
    }

    /// Cleanly captures a final snapshot, enqueues to the snapshotter if configured,
    /// and despawns the player entity upon disconnect/logout.
    ///
    /// Returns `Some(snapshot)` if the player existed and a valid session epoch was presented.
    pub fn disconnect_player_session(
        &mut self,
        guid: Guid,
        session_epoch: u64,
    ) -> Option<shardspan_storage::EntitySnapshot> {
        if !self.is_valid_upstream_epoch(guid, session_epoch) {
            return None;
        }

        let entity = self.entity_store.get_by_guid(guid)?;
        let position = entity.position;
        let rotation = entity.rotation;
        let attributes = self.codecs.serialize_all(&entity.components);
        let state_blob = self.codecs.serialize_all_binary(&entity.components).ok();

        let now_sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let snapshot = shardspan_storage::EntitySnapshot {
            guid: guid.0,
            position,
            rotation,
            attributes: attributes.clone(),
            state_blob: state_blob.clone(),
            version: self.tick_counter,
            timestamp: now_sec,
        };

        if let Some(ref sender) = self.snapshot_sender {
            let payload = crate::snapshotter::SnapshotPayload {
                guid,
                position,
                rotation,
                attributes,
                state_blob,
                version: self.tick_counter,
                timestamp: now_sec,
            };
            let _ = sender.try_send(payload);
        }

        self.despawn_entity(guid);
        Some(snapshot)
    }

    /// Disconnects a session by session ID, resolving its player GUID and session epoch.
    /// Captures a snapshot, cleans up all tracking stores, and tombstones the entity.
    pub fn disconnect_session_by_id(
        &mut self,
        session_id: u64,
    ) -> Option<shardspan_storage::EntitySnapshot> {
        let obs = self.unregister_aoi_observer(session_id)?;
        let player_guid = obs.player_guid;
        let epoch = self.session_epochs.get(&player_guid).copied().unwrap_or(0);
        if let Some(snap) = self.disconnect_player_session(player_guid, epoch) {
            Some(snap)
        } else {
            self.despawn_entity(player_guid);
            None
        }
    }

    /// Executes a single simulation step.
    ///
    /// Registers a gameplay plugin to be initialized in this simulation node.
    pub fn add_plugin(&mut self, plugin: Box<dyn GameplayPlugin>) {
        self.plugin_manager.add_plugin(plugin);
    }

    /// Initializes and builds all registered plugins.
    pub fn init_plugins(&mut self) {
        let mut combat_resolver_opt = None;
        self.plugin_manager.build_all(
            &mut self.hooks,
            &mut self.codecs,
            &mut self.event_queue,
            &mut self.packets,
            &mut self.tick_systems,
            &mut combat_resolver_opt,
        );
        if let Some(resolver) = combat_resolver_opt {
            self.combat_resolver = resolver;
        }
    }

    /// Sets the combat resolver for this simulation node.
    pub fn set_combat_resolver(
        &mut self,
        resolver: Arc<dyn shardspan_core::combat::CombatResolver>,
    ) {
        self.combat_resolver = resolver;
    }

    /// Returns a reference to the active combat resolver.
    pub fn combat_resolver(&self) -> &Arc<dyn shardspan_core::combat::CombatResolver> {
        &self.combat_resolver
    }

    /// Attaches a script hot-reloader coordinator to this simulation node.
    pub fn set_script_reloader(
        &mut self,
        reloader: Arc<dyn shardspan_core::script::ScriptReloadable>,
    ) {
        self.script_reloader = Some(reloader);
    }

    /// Atomically reloads a WASM script module by ID at runtime.
    pub fn reload_script(
        &self,
        module_id: &str,
        wasm_bytes: &[u8],
    ) -> Result<(), shardspan_core::ScriptError> {
        if let Some(reloader) = &self.script_reloader {
            reloader
                .reload_module(module_id, wasm_bytes)
                .map(|_| ())
                .map_err(shardspan_core::ScriptError::CompilationError)
        } else {
            Err(shardspan_core::ScriptError::ModuleNotFound(
                "No script reloader attached to simulation node".to_string(),
            ))
        }
    }

    /// Returns a reference to the active script reloader, if attached.
    pub fn script_reloader(&self) -> Option<&Arc<dyn shardspan_core::script::ScriptReloadable>> {
        self.script_reloader.as_ref()
    }

    /// Increments the `tick_counter`, runs batch tick systems, iterates through active entities
    /// in `EntityStore`, executes tick updates, and triggers synchronous hook dispatches (`Event::OnTick`).
    pub fn step(&mut self, dt_sec: f32) {
        let start = std::time::Instant::now();
        self.tick_counter += 1;
        self.advance_time(Duration::from_secs_f32(dt_sec));

        let is_recording = self.tick_recorder.is_some();
        let mut recorded_inputs = Vec::new();
        let mut boundary_events = Vec::new();

        // 0. Drain queued inbound client packets
        if is_recording {
            while let Ok(input) = self.input_receiver.try_recv() {
                recorded_inputs.push(crate::replay::RecordedClientInput::from_queued(&input));
                self.handle_client_input(input);
            }
        } else {
            self.drain_client_inputs();
        }

        // 0.1 Drain pending client baseline ACKs in batch without lock contention
        while let Ok(ack) = self.ack_receiver.try_recv() {
            if is_recording {
                boundary_events.push(crate::replay::BoundaryEvent::ClientAck {
                    session_id: ack.session_id,
                    observed_tick: ack.observed_tick,
                    ack_mask: ack.ack_mask,
                });
            }
            self.aoi.process_ack(
                ack.session_id,
                ack.observed_tick,
                ack.ack_mask,
                self.tick_counter,
            );
        }

        // 0.1 Drain pending cross-partition ability compensation refunds
        while let Ok(comp) = self.ability_compensation_receiver.try_recv() {
            if is_recording {
                boundary_events.push(crate::replay::BoundaryEvent::AbilityCompensation {
                    caster_guid: comp.caster_guid.raw(),
                    ability_id: comp.ability_id,
                    resource_name: comp.resource_name.clone(),
                    resource_amount: comp.resource_amount,
                });
            }
            if let Some(entity) = self.entity_store.get_mut_by_guid(comp.caster_guid) {
                if let Some(cd) =
                    entity.get_component_mut::<shardspan_core::action::CooldownTracker>()
                {
                    cd.reset_cooldown(comp.ability_id);
                    cd.reset_gcd();
                }
                if let Some(ref res_name) = comp.resource_name {
                    if let Some(attrs) = entity.get_component_mut::<shardspan_core::AttributeSet>()
                    {
                        let _ = attrs.modify_current(res_name, comp.resource_amount);
                    }
                }
            }
        }

        // 0.2 Drain pending container transfer notifications and forward to event queue
        while let Ok(notif) = self.container_transfer_receiver.try_recv() {
            if is_recording {
                boundary_events.push(crate::replay::BoundaryEvent::ContainerTransfer {
                    tx_id: notif.tx_id.clone(),
                    src_container_id: notif.src_container_id,
                    dst_container_id: notif.dst_container_id,
                    item_instance_id: notif.item_instance_id.clone(),
                    success: notif.success,
                    error_message: notif.error_message.clone(),
                });
            }
            self.event_queue.push(notif);
        }

        // 0.25 Sweep expired migrating leases older than 10 seconds
        let now = self.current_time;
        self.migrating_leases.retain(|_guid, start| {
            now.saturating_duration_since(*start) <= Self::MIGRATION_LEASE_TTL
        });

        // 0.255 Sweep expired entity tombstones older than 60 seconds
        self.tombstoned_entities
            .retain(|_guid, ts| now.saturating_duration_since(*ts) <= Self::TOMBSTONE_TTL);

        // 0.26 Advance ghost store tick and prune stale ghosts older than 20 ticks (1 sec at 20 Hz)
        self.ghost_store.advance_tick(self.tick_counter);
        self.ghost_store.prune_stale(self.tick_counter, 20);

        // 0.3 Reap idle instance domains and evict remaining non-player entities
        let reaped_instances = self.instances.reap_idle_instances_at(now);
        for (reaped_inst_id, evicted_guids) in reaped_instances {
            metrics::counter!("mmo_node_idle_instances_reaped_total").increment(1);
            for g in evicted_guids {
                self.despawn_entity(g);
            }
            eprintln!(
                "[Node {}] Reaped idle instance domain {}",
                self.node_id, reaped_inst_id
            );
        }

        // 0.4 Prune unhandled high-frequency events to prevent unbounded EventQueue growth
        self.event_queue.retain_recent(1024);

        // 1. Run batch tick systems registered by plugins
        {
            let collision_guard = self.collision_world.read().ok();
            let collision_ref = collision_guard.as_deref();
            let mut tick_ctx = TickContext {
                entities: &mut self.entity_store,
                octree: &mut self.octree,
                events: &mut self.event_queue,
                dt_sec,
                tick: self.tick_counter,
                collision_world: collision_ref,
            };
            for system in &mut self.tick_systems {
                system.update(&mut tick_ctx);
            }
        }

        // 2. Snapshot entity GUIDs to avoid borrowing conflicts during hook dispatch
        let guids: Vec<Guid> = self
            .entity_store
            .iter()
            .map(|(_, ent)| ent.guid)
            .filter(|g| !self.migrating_leases.contains_key(g))
            .collect();

        for guid in guids {
            self.hooks.dispatch(&Event::OnTick {
                entity: guid,
                tick: self.tick_counter,
                dt_sec,
            });
        }

        // 3. Update AoI observers and queue broadcast jobs
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let mut aoi_jobs = self.aoi.update_observers_with_ghosts(
            &self.entity_store,
            &self.octree,
            Some(&self.ghost_store),
            self.tick_counter,
            now_ms,
        );
        self.pending_broadcast_jobs.append(&mut aoi_jobs);

        let mut world_obj_jobs = self
            .aoi
            .update_world_object_observers(&self.entity_store, &self.sectors);
        self.pending_broadcast_jobs.append(&mut world_obj_jobs);

        // 3.5. Periodic asynchronous write-behind snapshot dispatch (staggered across ticks + dirty-filtered)
        if let Some(ref sender) = self.snapshot_sender {
            let interval = self.snapshot_interval_ticks.max(1);
            let target_bucket = self.tick_counter % interval;
            let mut now_sec_opt: Option<u64> = None;

            for (_key, entity) in self.entity_store.iter() {
                // Stagger serialization evenly across `interval` ticks to prevent 1Hz spikes
                if entity.guid.raw() % interval != target_bucket {
                    continue;
                }

                // Skip entities holding active migration leases
                if self.migrating_leases.contains_key(&entity.guid) {
                    continue;
                }

                let digest = SnapshotDigest {
                    position: entity.position,
                    rotation: entity.rotation,
                    state_flags: entity.state_flags,
                    component_revision: entity.components.revision(),
                };
                if self.last_snapshot_state.get(&entity.guid) == Some(&digest) {
                    continue;
                }

                let now_sec = *now_sec_opt.get_or_insert_with(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                });

                let attributes = self.codecs.serialize_all(&entity.components);
                let state_blob = self.codecs.serialize_all_binary(&entity.components).ok();
                let payload = crate::snapshotter::SnapshotPayload {
                    guid: entity.guid,
                    position: entity.position,
                    rotation: entity.rotation,
                    attributes,
                    state_blob,
                    version: self.tick_counter,
                    timestamp: now_sec,
                };

                match sender.try_send(payload) {
                    Ok(()) => {
                        self.last_snapshot_state.insert(entity.guid, digest);
                    }
                    Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                        metrics::counter!("mmo_node_snapshot_dropped_channel_full").increment(1);
                    }
                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {}
                }
            }
        }

        // 3.6. Record historical spatial tick frame in zero-allocation ring buffer
        let Self {
            ref entity_store,
            ref migrating_leases,
            ref mut history,
            tick_counter,
            current_time,
            ..
        } = *self;

        let entity_records = entity_store.iter().filter_map(|(_key, entity)| {
            if migrating_leases.contains_key(&entity.guid) {
                return None;
            }
            let half = 0.5f32;
            let bounds = BoundingBox3D::new(
                (
                    entity.position.0 - half,
                    entity.position.1 - half,
                    entity.position.2 - half,
                ),
                (
                    entity.position.0 + half,
                    entity.position.1 + half,
                    entity.position.2 + half,
                ),
            );
            Some(crate::history::HistoricalEntityRecord {
                guid: entity.guid,
                position: entity.position,
                bounds,
                velocity: (0.0, 0.0, 0.0),
                yaw: entity.rotation,
                pitch: 0.0,
            })
        });
        history.push_frame(tick_counter, current_time, now_ms, entity_records);

        // 3.7. Execute end-of-tick lifecycle hooks and clear ephemeral events
        {
            let collision_guard = self.collision_world.read().ok();
            let collision_ref = collision_guard.as_deref();
            let mut tick_ctx = TickContext {
                entities: &mut self.entity_store,
                octree: &mut self.octree,
                events: &mut self.event_queue,
                dt_sec,
                tick: self.tick_counter,
                collision_world: collision_ref,
            };
            for system in &mut self.tick_systems {
                system.end_of_tick(&mut tick_ctx);
            }
        }
        self.flush_outbound_module_messages();
        self.event_queue.clear_ephemeral();

        // 3.8. Detect entities that crossed partition boundaries beyond hysteresis margin
        if !self.peer_partitions.is_empty() {
            let candidates: Vec<Guid> = self
                .entity_store
                .iter()
                .filter_map(|(_key, entity)| {
                    if entity.parent_guid.is_none()
                        && self.sectors.get_object(entity.guid).is_none()
                        && !self.tombstoned_entities.contains_key(&entity.guid)
                        && self.check_boundary_migration(
                            entity.guid,
                            entity.position,
                            Self::DEFAULT_BOUNDARY_HYSTERESIS_MARGIN,
                            Self::DEFAULT_MIGRATION_COOLDOWN_TICKS,
                        )
                        && !self.pending_migrations.contains(&entity.guid)
                    {
                        Some(entity.guid)
                    } else {
                        None
                    }
                })
                .collect();
            self.pending_migrations.extend(candidates);
        }

        if is_recording {
            let state_hash = crate::replay::compute_simulation_state_hash(self);
            let record = crate::replay::TickRecord {
                tick: self.tick_counter,
                dt_sec,
                rng_seed: self.rng_seed,
                client_inputs: recorded_inputs,
                boundary_events,
                state_hash,
            };
            if let Some(ref mut recorder) = self.tick_recorder {
                recorder.record_tick(record);
            }
        }

        // 4. Record simulation loop metrics
        let duration = start.elapsed();
        self.last_tick_duration = duration;
        let duration_sec = duration.as_secs_f64();
        let node_id_str = self.node_id.to_string();

        metrics::histogram!("mmo_node_tick_duration_seconds", "node_id" => node_id_str.clone())
            .record(duration_sec);
        if duration > Self::TICK_INTERVAL {
            metrics::counter!("mmo_node_tick_overruns_total", "node_id" => node_id_str.clone())
                .increment(1);
        }
        metrics::gauge!("mmo_node_active_entities", "node_id" => node_id_str.clone())
            .set(self.entity_store.count() as f64);
        metrics::gauge!("mmo_node_aoi_observers", "node_id" => node_id_str)
            .set(self.aoi.observer_count() as f64);
    }

    /// Returns the execution duration of the last tick in milliseconds.
    pub fn last_tick_duration_ms(&self) -> f32 {
        self.last_tick_duration.as_secs_f32() * 1000.0
    }

    /// Computes spatial centroid of all active local entities, clamping each entity's
    /// coordinates to the node's assigned bounding box to prevent malicious centroid spoofing.
    pub fn compute_clamped_centroid(&self, bounds: &BoundingBox3D) -> (f32, f32, f32) {
        if self.entity_store.is_empty() {
            return bounds.center();
        }

        let mut sum_x = 0.0f32;
        let mut sum_y = 0.0f32;
        let mut sum_z = 0.0f32;
        let count = self.entity_store.count() as f32;

        for (_key, entity) in self.entity_store.iter() {
            let cx = entity.position.0.clamp(bounds.min.0, bounds.max.0);
            let cy = entity.position.1.clamp(bounds.min.1, bounds.max.1);
            let cz = entity.position.2.clamp(bounds.min.2, bounds.max.2);
            sum_x += cx;
            sum_y += cy;
            sum_z += cz;
        }

        (sum_x / count, sum_y / count, sum_z / count)
    }

    /// Drains and returns all queued AoI broadcast jobs accumulated during ticks.
    pub fn drain_broadcast_jobs(&mut self) -> Vec<AoiBroadcastJob> {
        std::mem::take(&mut self.pending_broadcast_jobs)
    }

    /// Drains any deferred [`shardspan_core::plugin::OutboundModuleMessage`]s from `event_queue`
    /// and converts them into [`AoiBroadcastJob`]s addressed to the resolved observer sessions.
    fn flush_outbound_module_messages(&mut self) {
        let messages = self
            .event_queue
            .drain::<shardspan_core::plugin::OutboundModuleMessage>();
        for msg in messages {
            let packet = shardspan_schema::client::ClientPacket::InteractionResult(
                shardspan_schema::client::InteractionResultPacket {
                    action_id: msg.action_id,
                    success: true,
                    error_code: 0,
                    payload: msg.payload,
                },
            );
            match msg.target {
                shardspan_core::plugin::OutboundModuleTarget::Entities(guids) => {
                    let mut seen = HashSet::new();
                    for target_guid in guids {
                        if !seen.insert(target_guid) {
                            continue;
                        }
                        if let Some(session_id) = self.aoi.get_session_by_guid(target_guid) {
                            self.pending_broadcast_jobs.push(AoiBroadcastJob {
                                session_id,
                                player_guid: target_guid,
                                packets: vec![packet.clone()],
                            });
                        }
                    }
                }
                shardspan_core::plugin::OutboundModuleTarget::BroadcastAll => {
                    for (session_id, player_guid) in self.aoi.iter_observers() {
                        self.pending_broadcast_jobs.push(AoiBroadcastJob {
                            session_id,
                            player_guid,
                            packets: vec![packet.clone()],
                        });
                    }
                }
            }
        }
    }

    /// Registers a player session as an AoI observer.
    pub fn register_aoi_observer(
        &mut self,
        session_id: u64,
        player_guid: Guid,
        config: ObserverConfig,
    ) {
        self.aoi.register_observer(session_id, player_guid, config);
    }

    /// Unregisters an AoI observer by session ID.
    pub fn unregister_aoi_observer(&mut self, session_id: u64) -> Option<ObserverState> {
        self.aoi.unregister_observer(session_id)
    }

    /// Convenience helper executing a standard 20 Hz (50ms) simulation tick step.
    pub fn step_tick(&mut self) {
        self.step(Self::TICK_DT_SEC);
    }

    /// Performs an authoritative lag-compensated raycast against historical entity bounding boxes.
    pub fn raycast_historical(
        &self,
        origin: (f32, f32, f32),
        direction: (f32, f32, f32),
        max_distance: f32,
        target_time: Instant,
        exclude_guid: Option<Guid>,
    ) -> Option<crate::history::HistoricalHitResult> {
        self.history.raycast_historical(
            origin,
            direction,
            max_distance,
            target_time,
            self.current_time,
            exclude_guid,
        )
    }

    /// Performs a lag-compensated raycast using millisecond timestamps.
    pub fn raycast_historical_ms(
        &self,
        origin: (f32, f32, f32),
        direction: (f32, f32, f32),
        max_distance: f32,
        target_ms: u64,
        current_ms: u64,
        exclude_guid: Option<Guid>,
    ) -> Option<crate::history::HistoricalHitResult> {
        self.history.raycast_historical_ms(
            origin,
            direction,
            max_distance,
            target_ms,
            current_ms,
            exclude_guid,
        )
    }

    /// Authoritatively validates whether a target entity was within range at historical timestamp `target_time`.
    pub fn validate_historical_range(
        &self,
        attacker_pos: (f32, f32, f32),
        target_guid: Guid,
        target_time: Instant,
        max_range: f32,
    ) -> Result<f32, crate::history::HistoricalQueryError> {
        self.history.validate_historical_range(
            attacker_pos,
            target_guid,
            target_time,
            self.current_time,
            max_range,
        )
    }

    /// Maximum number of consecutive catch-up ticks executed per cycle before yielding to Tokio.
    pub const MAX_CATCHUP_TICKS: usize = 3;

    /// Runs a fixed number of 20 Hz simulation ticks asynchronously using a clamped tick accumulator.
    ///
    /// Executes at most [`Self::MAX_CATCHUP_TICKS`] catch-up ticks per cycle to prevent the "spiral of death"
    /// and starvation of Tokio asynchronous I/O tasks.
    pub async fn run_ticks(&mut self, count: usize) -> u64 {
        let tick_duration = Self::TICK_INTERVAL;
        let mut next_tick = tokio::time::Instant::now() + tick_duration;
        let mut completed = 0;

        while completed < count {
            let now = tokio::time::Instant::now();
            if now < next_tick {
                tokio::time::sleep_until(next_tick).await;
            }

            let mut catchup = 0;
            while tokio::time::Instant::now() >= next_tick
                && completed < count
                && catchup < Self::MAX_CATCHUP_TICKS
            {
                self.step_tick();
                completed += 1;
                catchup += 1;
                next_tick += tick_duration;
            }

            // Clamp residual lag to prevent spiral of death
            let now_after = tokio::time::Instant::now();
            if now_after >= next_tick {
                next_tick = now_after + tick_duration;
            }
        }

        self.tick_counter
    }

    /// Calculates the server-authoritative delta time for an entity movement.
    ///
    /// If the entity is moving for the first time on this node, returns nominal [`Self::TICK_DT_SEC`].
    /// If the elapsed time since last move exceeds 1.0 second (idle time gap), clamps to
    /// [`Self::TICK_DT_SEC`] to prevent time-banking speed exploits.
    /// For sub-microsecond intervals (such as synchronous test calls), floors to nominal [`Self::TICK_DT_SEC`].
    pub fn compute_server_dt(&mut self, guid: Guid) -> f32 {
        self.compute_server_dt_with_seq(guid, 1)
    }

    /// Calculates server-authoritative delta time with jitter tolerance based on sequence delta.
    pub fn compute_server_dt_with_seq(&mut self, guid: Guid, seq_delta: u32) -> f32 {
        let now = self.current_time;
        let default_motion_mode = self.default_motion_mode;
        let state = self.kinematic_states.entry(guid).or_insert_with(|| {
            let mut s = EntityKinematicState::new(now);
            s.motion_mode = default_motion_mode;
            s
        });

        if !state.initialized {
            state.initialized = true;
            state.last_move_time = now;
            state.time_credit = 0.2;
            return Self::TICK_DT_SEC;
        }

        let elapsed = now.duration_since(state.last_move_time).as_secs_f32();
        state.last_move_time = now;
        state.time_credit = (state.time_credit + elapsed).min(0.2);

        (Self::TICK_DT_SEC * (seq_delta.max(1) as f32)).min(0.2)
    }

    /// Validates and processes a client-reported movement packet with sequence monotonicity checking.
    ///
    /// The server strictly computes elapsed delta time from internal monotonic clocks and ignores
    /// any client-provided delta time, protecting against speed hacks and spoofed teleports.
    pub fn process_client_move_with_seq(
        &mut self,
        guid: Guid,
        new_pos: (f32, f32, f32),
        sequence: u32,
    ) -> Result<(f32, f32, f32), (f32, f32, f32)> {
        // 0. Migration lease check: movement is strictly frozen while migrating
        if self.is_migrating(guid) {
            return match self.entity_store.get_by_guid(guid) {
                Some(e) => Err(e.position),
                None => Err(new_pos),
            };
        }

        // 1. Fetch current entity coordinates
        let current_pos = match self.entity_store.get_by_guid(guid) {
            Some(entity) => entity.position,
            None => return Err(new_pos),
        };

        // 2. Monotonic sequence check using RFC 1982 modular sequence arithmetic
        let seq_delta = if let Some(state) = self.kinematic_states.get(&guid) {
            if state.initialized {
                let diff = sequence.wrapping_sub(state.last_sequence) as i32;
                if diff <= 0 {
                    return Err(current_pos);
                }
                diff as u32
            } else {
                1
            }
        } else {
            1
        };

        // 3. Compute server-authoritative delta time and verify replenishing time credit
        let now = self.current_time;
        let dt_nominal = (Self::TICK_DT_SEC * (seq_delta.max(1) as f32)).min(0.2);
        let default_motion_mode = self.default_motion_mode;
        {
            let state = self.kinematic_states.entry(guid).or_insert_with(|| {
                let mut s = EntityKinematicState::new(now);
                s.motion_mode = default_motion_mode;
                s
            });

            if !state.initialized {
                state.initialized = true;
                state.last_move_time = now;
                state.time_credit = 0.2;
            } else {
                let elapsed = now.duration_since(state.last_move_time).as_secs_f32();
                state.last_move_time = now;
                state.time_credit = (state.time_credit + elapsed).min(0.2);
            }

            if state.time_credit < dt_nominal {
                // Rate limit packet bursts exceeding accumulated time credit without draining credit
                return Err(current_pos);
            }
        }
        let dt_sec = dt_nominal;

        // 4. Kinematic & Collision validation (speed caps, teleport threshold, NaN/Inf, dt bounds, obstacle collision)
        let kin_state = self.kinematic_states.get_mut(&guid);
        if let Ok(collision_guard) = self.collision_world.read() {
            if let Err(violation) = self.kinematics.validate_move_with_collision(
                current_pos,
                new_pos,
                dt_sec,
                &*collision_guard,
                Some(guid),
                kin_state,
                self.tick_counter,
            ) {
                return Err(violation.snap_back);
            }
        } else if let Err(violation) = self.kinematics.validate_move(current_pos, new_pos, dt_sec) {
            return Err(violation.snap_back);
        }

        // 5. Spatial world boundary check
        if !self.octree.bounds.contains(new_pos) {
            return Err(current_pos);
        }

        // 5.5. Entity state check (incapacitated or movement locked)
        if let Some(entity) = self.entity_store.get_by_guid(guid) {
            if entity.is_incapacitated() || entity.is_movement_locked() {
                return Err(current_pos);
            }
        }

        // 6. Synchronous BeforeMove hook dispatch (veto / cancel support)
        let ctx = self.hooks.dispatch_with_entities(
            &Event::BeforeMove {
                entity: guid,
                from: current_pos,
                to: new_pos,
            },
            &mut self.entity_store,
        );
        if ctx.is_canceled() {
            return Err(current_pos);
        }

        // Synchronous Action Interruption on movement
        let dx = new_pos.0 - current_pos.0;
        let dy = new_pos.1 - current_pos.1;
        let dz = new_pos.2 - current_pos.2;
        let moved = (dx * dx + dy * dy + dz * dz) > 1e-4;
        if moved {
            if let Some(entity) = self.entity_store.get_mut_by_guid(guid) {
                if let Some(queue) = entity.get_component_mut::<shardspan_core::ActionQueue>() {
                    let should_interrupt = queue
                        .current()
                        .map(|a| a.interrupt_flags.cancel_on_movement)
                        .unwrap_or(false);
                    if should_interrupt {
                        queue.interrupt(
                            guid,
                            shardspan_core::InterruptReason::Movement,
                            &mut self.event_queue,
                        );
                    }
                }
            }
        }

        // 7. Update EntityStore position
        if let Some(entity) = self.entity_store.get_mut_by_guid(guid) {
            entity.position = new_pos;
        }

        // 8. Update Octree spatial index
        if !self.octree.remove(guid, current_pos) {
            self.octree.remove_by_guid(guid);
        }
        self.octree.insert(guid, new_pos);

        // 9. Update kinematic sequence and deduct consumed time credit
        if let Some(state) = self.kinematic_states.get_mut(&guid) {
            state.last_sequence = sequence;
            state.time_credit = (state.time_credit - dt_nominal).max(0.0);
        }

        // 9.5. Update parent-child hierarchy
        let parent_transform = self
            .entity_store
            .get_by_guid(guid)
            .and_then(|c| c.parent_guid)
            .and_then(|p_guid| {
                self.entity_store
                    .get_by_guid(p_guid)
                    .map(|p| (p.position, p.rotation))
            });
        if let Some((parent_pos, parent_rot)) = parent_transform {
            if let Some(child) = self.entity_store.get_mut_by_guid(guid) {
                child.local_position =
                    shardspan_core::entity::world_to_local(parent_pos, parent_rot, new_pos);
            }
        }

        let has_children = self
            .entity_store
            .get_by_guid(guid)
            .map(|e| !e.children.is_empty())
            .unwrap_or(false);
        if has_children {
            let moved_children = self.entity_store.propagate_hierarchy_transforms(guid);
            for (child_guid, old_pos, child_new_pos) in moved_children {
                if !self.octree.remove(child_guid, old_pos) {
                    self.octree.remove_by_guid(child_guid);
                }
                self.octree.insert(child_guid, child_new_pos);
                if let Some(child_k_state) = self.kinematic_states.get_mut(&child_guid) {
                    child_k_state.last_position = child_new_pos;
                }
            }
        }

        // 10. Dispatch OnMove hook
        self.hooks.dispatch(&Event::OnMove {
            entity: guid,
            position: new_pos,
        });

        Ok(new_pos)
    }

    /// Processes a client-reported movement packet authoritatively.
    ///
    /// Accepts `_client_dt_sec` for interface compatibility, but calculates delta time
    /// strictly on the server to prevent client spoofing exploits.
    pub fn process_client_move(
        &mut self,
        guid: Guid,
        new_pos: (f32, f32, f32),
        _client_dt_sec: f32,
    ) -> Result<(f32, f32, f32), (f32, f32, f32)> {
        let next_seq = self
            .kinematic_states
            .get(&guid)
            .map(|s| s.last_sequence.wrapping_add(1))
            .unwrap_or(1);
        self.process_client_move_with_seq(guid, new_pos, next_seq)
    }

    /// Explicit deterministic move validation bypassing server monotonic clocks.
    /// Used for synthetic kinematic test suites and regression verifications.
    pub fn process_client_move_deterministic(
        &mut self,
        guid: Guid,
        new_pos: (f32, f32, f32),
        dt_sec: f32,
    ) -> Result<(f32, f32, f32), (f32, f32, f32)> {
        let current_pos = match self.entity_store.get_by_guid(guid) {
            Some(entity) => entity.position,
            None => return Err(new_pos),
        };

        let kin_state = self.kinematic_states.get_mut(&guid);
        if let Ok(collision_guard) = self.collision_world.read() {
            if let Err(violation) = self.kinematics.validate_move_with_collision(
                current_pos,
                new_pos,
                dt_sec,
                &*collision_guard,
                Some(guid),
                kin_state,
                self.tick_counter,
            ) {
                return Err(violation.snap_back);
            }
        } else if let Err(violation) = self.kinematics.validate_move(current_pos, new_pos, dt_sec) {
            return Err(violation.snap_back);
        }

        if !self.octree.bounds.contains(new_pos) {
            return Err(current_pos);
        }

        if let Some(entity) = self.entity_store.get_by_guid(guid) {
            if entity.is_incapacitated() || entity.is_movement_locked() {
                return Err(current_pos);
            }
        }

        let ctx = self.hooks.dispatch_with_entities(
            &Event::BeforeMove {
                entity: guid,
                from: current_pos,
                to: new_pos,
            },
            &mut self.entity_store,
        );
        if ctx.is_canceled() {
            return Err(current_pos);
        }

        if let Some(entity) = self.entity_store.get_mut_by_guid(guid) {
            entity.position = new_pos;
        }

        if !self.octree.remove(guid, current_pos) {
            self.octree.remove_by_guid(guid);
        }
        self.octree.insert(guid, new_pos);

        // Update parent-child hierarchy
        let parent_transform = self
            .entity_store
            .get_by_guid(guid)
            .and_then(|c| c.parent_guid)
            .and_then(|p_guid| {
                self.entity_store
                    .get_by_guid(p_guid)
                    .map(|p| (p.position, p.rotation))
            });
        if let Some((parent_pos, parent_rot)) = parent_transform {
            if let Some(child) = self.entity_store.get_mut_by_guid(guid) {
                child.local_position =
                    shardspan_core::entity::world_to_local(parent_pos, parent_rot, new_pos);
            }
        }

        let has_children = self
            .entity_store
            .get_by_guid(guid)
            .map(|e| !e.children.is_empty())
            .unwrap_or(false);
        if has_children {
            let moved_children = self.entity_store.propagate_hierarchy_transforms(guid);
            for (child_guid, old_pos, child_new_pos) in moved_children {
                if !self.octree.remove(child_guid, old_pos) {
                    self.octree.remove_by_guid(child_guid);
                }
                self.octree.insert(child_guid, child_new_pos);
                if let Some(child_k_state) = self.kinematic_states.get_mut(&child_guid) {
                    child_k_state.last_position = child_new_pos;
                }
            }
        }

        self.hooks.dispatch(&Event::OnMove {
            entity: guid,
            position: new_pos,
        });

        Ok(new_pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::guid::EntityType;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    fn test_bounds() -> BoundingBox3D {
        BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0))
    }

    #[test]
    fn test_tick_simulation_initialization() {
        let sim = TickSimulation::new(1, test_bounds());
        assert_eq!(sim.node_id, 1);
        assert_eq!(sim.tick_counter, 0);
        assert_eq!(sim.entity_store.count(), 0);
        assert_eq!(sim.octree.len(), 0);
        assert!(sim.octree.is_empty());
        assert_eq!(sim.ghost_store.len(), 0);
        assert!(sim.ghost_store.is_empty());
    }

    #[test]
    fn test_process_client_move_normal_pass() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 100);
        let start_pos = (0.0, 0.0, 0.0);
        assert!(sim.spawn_entity(guid, start_pos));

        // Move 0.4 units over dt = 0.05s (speed = 8.0 units/s <= max 10.0)
        let target_pos = (0.4, 0.0, 0.0);
        let result = sim.process_client_move(guid, target_pos, 0.05);

        assert_eq!(result, Ok(target_pos));

        // EntityStore updated
        let entity = sim
            .entity_store
            .get_by_guid(guid)
            .expect("entity must exist");
        assert_eq!(entity.position, target_pos);

        // Octree updated
        let nearby = sim.octree.query_radius(target_pos, 0.1);
        assert_eq!(nearby, vec![guid]);
    }

    #[test]
    fn test_process_client_move_speed_hack_rejection_and_snapback() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 200);
        let start_pos = (5.0, 5.0, 0.0);
        assert!(sim.spawn_entity(guid, start_pos));

        // Attempt to move 5 units in 0.05s (speed = 100.0 units/s > max 10.0)
        let hack_pos = (10.0, 5.0, 0.0);
        let result = sim.process_client_move(guid, hack_pos, 0.05);

        // Expect rejection with snap-back to start_pos
        assert_eq!(result, Err(start_pos));

        // Authoritative entity store remains unchanged
        let entity = sim
            .entity_store
            .get_by_guid(guid)
            .expect("entity must exist");
        assert_eq!(entity.position, start_pos);

        // Octree index still reflects original position
        let old_pos_query = sim.octree.query_radius(start_pos, 0.1);
        assert_eq!(old_pos_query, vec![guid]);

        let hack_pos_query = sim.octree.query_radius(hack_pos, 0.1);
        assert!(hack_pos_query.is_empty());
    }

    #[test]
    fn test_process_client_move_out_of_bounds_snap_back() {
        let bounds = BoundingBox3D::new((-10.0, -10.0, -10.0), (10.0, 10.0, 10.0));
        let mut sim = TickSimulation::new(1, bounds);
        let guid = Guid::new(EntityType::Player, 1, 300);
        let start_pos = (9.8, 0.0, 0.0);
        assert!(sim.spawn_entity(guid, start_pos));

        // Move 0.3 units in 0.05s -> reaches 10.1 (outside bounds [-10, 10])
        let out_pos = (10.1, 0.0, 0.0);
        let result = sim.process_client_move(guid, out_pos, 0.05);

        assert_eq!(result, Err(start_pos));
        let entity = sim.entity_store.get_by_guid(guid).unwrap();
        assert_eq!(entity.position, start_pos);
    }

    #[test]
    fn test_process_client_move_hook_veto_snap_back() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 400);
        let start_pos = (0.0, 0.0, 0.0);
        assert!(sim.spawn_entity(guid, start_pos));

        // Register a hook that vetos any movement (e.g. stunned / rooted debuff)
        sim.hooks.register_fn(|event, ctx| {
            if let Event::BeforeMove { entity, .. } = event {
                ctx.cancel(format!("Entity {entity} is rooted"));
            }
        });

        let target_pos = (0.2, 0.0, 0.0);
        let result = sim.process_client_move(guid, target_pos, 0.05);

        assert_eq!(result, Err(start_pos));
        let entity = sim.entity_store.get_by_guid(guid).unwrap();
        assert_eq!(entity.position, start_pos);
    }

    #[test]
    fn test_movement_hooks_dispatched() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 500);
        let start_pos = (0.0, 0.0, 0.0);
        assert!(sim.spawn_entity(guid, start_pos));

        let before_count = Arc::new(AtomicUsize::new(0));
        let on_move_count = Arc::new(AtomicUsize::new(0));

        let b_clone = before_count.clone();
        let m_clone = on_move_count.clone();

        sim.hooks.register_fn(move |event, _| match event {
            Event::BeforeMove { .. } => {
                b_clone.fetch_add(1, Ordering::SeqCst);
            }
            Event::OnMove { .. } => {
                m_clone.fetch_add(1, Ordering::SeqCst);
            }
            _ => {}
        });

        let target_pos = (0.3, 0.0, 0.0);
        let res = sim.process_client_move(guid, target_pos, 0.05);
        assert!(res.is_ok());

        assert_eq!(before_count.load(Ordering::SeqCst), 1);
        assert_eq!(on_move_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_step_iterates_entities_and_dispatches_tick_hooks() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let g1 = Guid::new(EntityType::Player, 1, 601);
        let g2 = Guid::new(EntityType::Npc, 1, 602);
        sim.spawn_entity(g1, (1.0, 1.0, 1.0));
        sim.spawn_entity(g2, (2.0, 2.0, 2.0));

        let tick_events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let t_clone = tick_events.clone();

        sim.hooks.register_fn(move |event, _| {
            if let Event::OnTick {
                entity,
                tick,
                dt_sec,
            } = event
            {
                t_clone.lock().unwrap().push((*entity, *tick, *dt_sec));
            }
        });

        assert_eq!(sim.tick_counter, 0);

        // Execute step 1 (50ms = 0.05s)
        sim.step(0.05);
        assert_eq!(sim.tick_counter, 1);

        {
            let events = tick_events.lock().unwrap();
            assert_eq!(events.len(), 2);
            assert!(events.contains(&(g1, 1, 0.05)));
            assert!(events.contains(&(g2, 1, 0.05)));
        }

        // Execute step 2
        sim.step(0.05);
        assert_eq!(sim.tick_counter, 2);

        {
            let events = tick_events.lock().unwrap();
            assert_eq!(events.len(), 4);
            assert!(events.contains(&(g1, 2, 0.05)));
            assert!(events.contains(&(g2, 2, 0.05)));
        }
    }

    #[tokio::test]
    async fn test_20hz_timed_tick_execution() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 700);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));

        let start = Instant::now();
        // Run 4 ticks at 20 Hz (50ms each = ~200ms total)
        let total_ticks = sim.run_ticks(4).await;
        let elapsed = start.elapsed();

        assert_eq!(total_ticks, 4);
        assert_eq!(sim.tick_counter, 4);
        // Expect at least 150ms elapsed given 50ms intervals
        assert!(
            elapsed >= Duration::from_millis(150),
            "Expected elapsed >= 150ms for 4 ticks, got {:?}",
            elapsed
        );
    }

    #[test]
    fn test_tick_simulation_aoi_broadcast_integration() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let player = Guid::new(EntityType::Player, 1, 100);
        let npc = Guid::new(EntityType::Npc, 1, 200);

        sim.spawn_entity(player, (10.0, 10.0, 10.0));
        sim.register_aoi_observer(1, player, ObserverConfig::default());

        // Step 1: Only player present, no other entities -> no broadcast jobs
        sim.step_tick();
        assert!(sim.drain_broadcast_jobs().is_empty());

        // Spawn NPC within AoI radius
        sim.spawn_entity(npc, (15.0, 10.0, 10.0));

        // Step 2: NPC enters AoI -> broadcast job generated with EntityDeltaBatch (default delta compression)
        sim.step_tick();
        let jobs = sim.drain_broadcast_jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].session_id, 1);
        assert_eq!(jobs[0].player_guid, player);
        assert_eq!(jobs[0].packets.len(), 1);
        match &jobs[0].packets[0] {
            shardspan_schema::client::ClientPacket::EntityDeltaBatch(batch) => {
                assert_eq!(batch.deltas.len(), 1);
                assert_eq!(batch.deltas[0].entity_id, npc.raw());
            }
            other => panic!("Expected EntityDeltaBatch on enter, got {:?}", other),
        }

        // Queue drained
        assert!(sim.drain_broadcast_jobs().is_empty());

        // Step 3: Despawn NPC
        sim.despawn_entity(npc);
        sim.step_tick();
        let jobs = sim.drain_broadcast_jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].packets.len(), 1);
        match &jobs[0].packets[0] {
            shardspan_schema::client::ClientPacket::EntityDeltaBatch(batch) => {
                assert_eq!(batch.despawns, vec![npc.raw()]);
            }
            other => panic!("Expected EntityDeltaBatch with despawn, got {:?}", other),
        }
    }

    #[test]
    fn test_process_client_move_spoofed_dt_rejected_and_snapback() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 991);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));

        // Malicious client tries to teleport 40.0 units while claiming dt_sec = 100.0
        // (40.0 / 100.0 = 0.4 <= 10.0 max speed).
        // The server MUST ignore the client's dt_sec and calculate elapsed time internally.
        let spoof_pos = (40.0, 0.0, 0.0);
        let result = sim.process_client_move(guid, spoof_pos, 100.0);

        // Verify speed hack is caught and snap back to origin is returned
        assert_eq!(result, Err((0.0, 0.0, 0.0)));
        assert_eq!(
            sim.entity_store.get_by_guid(guid).unwrap().position,
            (0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn test_idle_entity_time_banking_prevented() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 992);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));

        // Initial valid small move establishing baseline
        let init_pos = (0.2, 0.0, 0.0);
        assert_eq!(sim.process_client_move(guid, init_pos, 0.05), Ok(init_pos));

        // Simulate entity standing idle for 10 seconds without moving
        sim.advance_time(Duration::from_secs(10));

        // Client attempts to "bank" 10 seconds of idle time and move 40 units at once
        let dash_pos = (40.2, 0.0, 0.0);
        let result = sim.process_client_move(guid, dash_pos, 10.0);

        // Server clamps idle gap > 1.0s to 0.05s nominal tick duration, catching the exploit!
        assert_eq!(result, Err(init_pos));
        assert_eq!(
            sim.entity_store.get_by_guid(guid).unwrap().position,
            init_pos
        );
    }

    #[test]
    fn test_process_client_move_sequence_monotonicity() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 993);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));

        // Packet 1: sequence = 1, valid displacement (0.2 units)
        let pos1 = (0.2, 0.0, 0.0);
        assert_eq!(sim.process_client_move_with_seq(guid, pos1, 1), Ok(pos1));

        // Advance 50ms
        sim.advance_time(Duration::from_millis(50));

        // Replay of sequence = 1 should be rejected
        let replay_pos = (0.4, 0.0, 0.0);
        assert_eq!(
            sim.process_client_move_with_seq(guid, replay_pos, 1),
            Err(pos1)
        );

        // Out-of-order sequence = 0 (or smaller than 1) should be rejected
        assert_eq!(
            sim.process_client_move_with_seq(guid, replay_pos, 0),
            Err(pos1)
        );

        // Advance 50ms and send monotonic sequence = 2
        sim.advance_time(Duration::from_millis(50));
        let pos2 = (0.6, 0.0, 0.0);
        assert_eq!(sim.process_client_move_with_seq(guid, pos2, 2), Ok(pos2));

        // Stale sequence = 2 sent again should be rejected
        sim.advance_time(Duration::from_millis(50));
        let pos3 = (0.8, 0.0, 0.0);
        assert_eq!(sim.process_client_move_with_seq(guid, pos3, 2), Err(pos2));
    }

    #[test]
    fn test_process_client_move_sequence_wraparound_rfc1982() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 994);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));

        // 1. Initialize near u32::MAX
        let init_pos = (0.1, 0.0, 0.0);
        assert_eq!(
            sim.process_client_move_with_seq(guid, init_pos, u32::MAX - 1),
            Ok(init_pos)
        );

        // 2. Advance and step to u32::MAX
        sim.advance_time(Duration::from_millis(50));
        let pos_max = (0.2, 0.0, 0.0);
        assert_eq!(
            sim.process_client_move_with_seq(guid, pos_max, u32::MAX),
            Ok(pos_max)
        );

        // 3. Advance and wrap around to sequence 0 (diff: 0.wrapping_sub(u32::MAX) as i32 = 1 > 0)
        sim.advance_time(Duration::from_millis(50));
        let pos_wrapped_0 = (0.3, 0.0, 0.0);
        assert_eq!(
            sim.process_client_move_with_seq(guid, pos_wrapped_0, 0),
            Ok(pos_wrapped_0)
        );

        // 4. Stale sequence replay of u32::MAX or u32::MAX - 1 must be rejected
        let stale_pos = (0.35, 0.0, 0.0);
        assert_eq!(
            sim.process_client_move_with_seq(guid, stale_pos, u32::MAX),
            Err(pos_wrapped_0)
        );
        assert_eq!(
            sim.process_client_move_with_seq(guid, stale_pos, 0),
            Err(pos_wrapped_0)
        );

        // 5. Advance and step to sequence 1
        sim.advance_time(Duration::from_millis(50));
        let pos_wrapped_1 = (0.4, 0.0, 0.0);
        assert_eq!(
            sim.process_client_move_with_seq(guid, pos_wrapped_1, 1),
            Ok(pos_wrapped_1)
        );

        // 6. Test process_client_move with wrapping_add(1)
        // Set last_sequence back to u32::MAX
        sim.kinematic_states.get_mut(&guid).unwrap().last_sequence = u32::MAX;
        sim.advance_time(Duration::from_millis(50));
        let auto_pos = (0.5, 0.0, 0.0);
        assert_eq!(sim.process_client_move(guid, auto_pos, 0.05), Ok(auto_pos));
        // Sequence wrapped to 0
        assert_eq!(sim.kinematic_states.get(&guid).unwrap().last_sequence, 0);
    }

    #[test]
    fn test_step_tick_telemetry_metrics() {
        let server = shardspan_core::TelemetryServer::init().unwrap();
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 999);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));
        sim.step_tick();

        let render = server.render_metrics();
        assert!(render.contains("mmo_node_active_entities"));
        assert!(render.contains("mmo_node_tick_duration_seconds"));
    }

    #[test]
    fn test_migration_lease_lifecycle_and_freeze() {
        let mut sim = TickSimulation::new(1, test_bounds());
        let guid = Guid::new(EntityType::Player, 1, 101);
        let start_pos = (5.0, 5.0, 5.0);
        assert!(sim.spawn_entity(guid, start_pos));

        assert!(!sim.is_migrating(guid));

        // Acquire lease
        assert!(sim.acquire_migration_lease(guid));
        assert!(sim.is_migrating(guid));
        // Double acquisition fails
        assert!(!sim.acquire_migration_lease(guid));

        // Movement is strictly frozen while under lease
        let move_pos = (5.2, 5.0, 5.0);
        let move_res = sim.process_client_move(guid, move_pos, 0.05);
        assert_eq!(move_res, Err(start_pos));
        assert_eq!(
            sim.entity_store.get_by_guid(guid).unwrap().position,
            start_pos
        );

        // Step tick does not crash or dispatch mutations to migrating entity
        sim.step_tick();

        // Release lease
        assert!(sim.release_migration_lease(guid));
        assert!(!sim.is_migrating(guid));

        // Movement passes after lease release
        let valid_res = sim.process_client_move(guid, move_pos, 0.05);
        assert_eq!(valid_res, Ok(move_pos));
    }

    #[test]
    fn test_boundary_migration_hysteresis_and_cooldown() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (10.0, 10.0, 10.0));
        let mut sim = TickSimulation::new(1, bounds);
        let guid = Guid::new(EntityType::Player, 1, 102);
        assert!(sim.spawn_entity(guid, (9.5, 5.0, 5.0)));

        const MARGIN: f32 = 1.0;
        const COOLDOWN: u64 = 20;

        // Position slightly outside boundary (10.3) < margin (1.0) -> false
        let shallow_outside = (10.3, 5.0, 5.0);
        assert!(!sim.check_boundary_migration(guid, shallow_outside, MARGIN, COOLDOWN));

        // Position deep outside boundary (11.5) >= margin (1.0) -> true
        let deep_outside = (11.5, 5.0, 5.0);
        assert!(sim.check_boundary_migration(guid, deep_outside, MARGIN, COOLDOWN));

        // Set cooldown tick
        sim.set_last_migration_tick(guid, sim.tick_counter);
        assert!(sim.is_in_migration_cooldown(guid, COOLDOWN));

        // During cooldown, boundary migration is suppressed
        assert!(!sim.check_boundary_migration(guid, deep_outside, MARGIN, COOLDOWN));

        // Advance simulation ticks past cooldown
        for _ in 0..COOLDOWN + 1 {
            sim.step_tick();
        }
        assert!(!sim.is_in_migration_cooldown(guid, COOLDOWN));
        assert!(sim.check_boundary_migration(guid, deep_outside, MARGIN, COOLDOWN));
    }

    #[test]
    fn test_process_client_move_compressed_jitter_burst_accepted() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);
        let guid = Guid::new(EntityType::Player, 1, 999);
        assert!(sim.spawn_entity(guid, (50.0, 50.0, 0.0)));

        // Initial move at seq=1
        let res1 = sim.process_client_move_with_seq(guid, (50.5, 50.0, 0.0), 1);
        assert_eq!(res1, Ok((50.5, 50.0, 0.0)));

        // Second packet arrives in rapid jitter burst (e.g. 1ms elapsed) with seq=2
        // advancing another 0.5 units (within normal 10.0 m/s speed over nominal 50ms)
        sim.advance_time(std::time::Duration::from_millis(1));
        let res2 = sim.process_client_move_with_seq(guid, (51.0, 50.0, 0.0), 2);
        assert_eq!(res2, Ok((51.0, 50.0, 0.0)));
    }

    #[test]
    fn test_process_client_move_high_frequency_burst_rate_limiting() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (200.0, 200.0, 200.0));
        let mut sim = TickSimulation::new(1, bounds);
        let guid = Guid::new(EntityType::Player, 1, 994);
        assert!(sim.spawn_entity(guid, (10.0, 10.0, 0.0)));

        let mut accepted = 0;
        let mut rejected = 0;
        let mut current_x = 10.0;

        // Client attempts 100 packets spaced 2ms apart (200ms total elapsed real time)
        // Each packet attempts to advance by 0.5 units (at 10 m/s nominal speed)
        for seq in 1..=100 {
            sim.advance_time(std::time::Duration::from_millis(2));
            let target_x = current_x + 0.5;
            match sim.process_client_move_with_seq(guid, (target_x, 10.0, 0.0), seq) {
                Ok(pos) => {
                    accepted += 1;
                    current_x = pos.0;
                }
                Err(_) => {
                    rejected += 1;
                }
            }
        }

        // Over 200ms, with 0.2s initial burst credit + 0.2s elapsed = 0.4s total budget,
        // at 0.05s per nominal step, at most 8 steps (4.0 units) can succeed.
        assert!(
            accepted <= 8,
            "Expected <= 8 accepted packets, got {accepted}"
        );
        assert!(
            rejected >= 92,
            "Expected >= 92 rejected packets, got {rejected}"
        );
        let final_pos = sim.entity_store.get_by_guid(guid).unwrap().position;
        assert!(
            final_pos.0 <= 14.5,
            "Final position x={:.2} exceeded bounded movement distance (14.5)",
            final_pos.0
        );
    }

    #[test]
    fn test_process_client_move_interrupts_active_action() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);
        let guid = Guid::new(EntityType::Player, 1, 888);
        assert!(sim.spawn_entity(guid, (50.0, 50.0, 0.0)));

        // Attach an active ActionQueue with cancel_on_movement: true
        let mut queue = shardspan_core::ActionQueue::new();
        let action = shardspan_core::TimedAction::new(
            999,
            5.0,
            shardspan_core::ActionInterruptFlags {
                cancel_on_movement: true,
                cancel_on_damage: true,
                cancel_on_stun: true,
                cancel_on_target_lost: true,
            },
            None,
        );
        let mut events = shardspan_core::EventQueue::new();
        queue
            .start_action(
                guid,
                action,
                shardspan_core::QueuePolicy::Replace,
                &mut events,
            )
            .unwrap();
        sim.entity_store
            .get_mut_by_guid(guid)
            .unwrap()
            .add_component(queue);

        // Move entity within valid speed cap (0.3 units <= 0.5 max displacement per nominal tick)
        let move_res = sim.process_client_move_with_seq(guid, (50.3, 50.0, 0.0), 1);
        assert_eq!(move_res, Ok((50.3, 50.0, 0.0)));

        // ActionQueue should now be empty (aborted)
        let ent = sim.entity_store.get_by_guid(guid).unwrap();
        let q = ent.get_component::<shardspan_core::ActionQueue>().unwrap();
        assert!(!q.is_busy());

        // EventQueue should contain ActionInterruptedEvent
        let interrupted = sim
            .event_queue
            .drain::<shardspan_core::ActionInterruptedEvent>();
        assert_eq!(interrupted.len(), 1);
        assert_eq!(interrupted[0].action_id, 999);
        assert_eq!(
            interrupted[0].reason,
            shardspan_core::InterruptReason::Movement
        );
    }

    #[test]
    fn test_compute_clamped_centroid() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        // Empty store returns bounds center
        assert_eq!(sim.compute_clamped_centroid(&bounds), (50.0, 50.0, 50.0));

        let g1 = Guid::new(EntityType::Player, 1, 101);
        let g2 = Guid::new(EntityType::Player, 1, 102);

        sim.spawn_entity(g1, (20.0, 30.0, 40.0));
        // Directly spawn into entity_store with spoofed coordinates outside bounds (e.g. 500.0)
        sim.entity_store.spawn(g2, (500.0, 100.0, 0.0));

        // Coordinate (500.0) should be clamped to bounds.max.0 (100.0)
        // Average X: (20.0 + 100.0) / 2 = 60.0
        // Average Y: (30.0 + 100.0) / 2 = 65.0
        // Average Z: (40.0 + 0.0) / 2 = 20.0
        let centroid = sim.compute_clamped_centroid(&bounds);
        assert!((centroid.0 - 60.0).abs() < 0.001);
        assert!((centroid.1 - 65.0).abs() < 0.001);
        assert!((centroid.2 - 20.0).abs() < 0.001);

        // Step updates last_tick_duration
        sim.step(0.05);
        assert!(sim.last_tick_duration_ms() >= 0.0);
    }

    #[test]
    fn test_place_object_anti_cheat_float_and_quaternion_validation() {
        use shardspan_schema::client::{PlaceObjectPacket, Vec3};
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (200.0, 200.0, 200.0));
        let mut sim = TickSimulation::new(1, bounds);
        let player = Guid::new(EntityType::Player, 1, 777);
        sim.spawn_entity(player, (10.0, 10.0, 10.0));
        let sector = shardspan_core::world::SectorCoord3D::from_world_pos((10.0, 10.0, 10.0));
        sim.sectors.mark_sector_loaded(sector);

        // 1. NaN position rejected
        let nan_packet = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(f32::NAN, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: std::collections::HashMap::new(),
        };
        assert!(matches!(
            sim.handle_place_object(player, &nan_packet),
            Err(crate::sector::PlacementError::InvalidTransform(_))
        ));

        // 2. Unnormalized quaternion rejected
        let bad_quat_packet = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(12.0, 10.0, 10.0),
            rot: (5.0, 5.0, 5.0, 5.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: std::collections::HashMap::new(),
        };
        assert!(matches!(
            sim.handle_place_object(player, &bad_quat_packet),
            Err(crate::sector::PlacementError::InvalidTransform(_))
        ));

        // 3. Valid placement succeeds and clamps massive scale
        let valid_packet = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(12.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(500.0, 0.0001, 1.0),
            properties: std::collections::HashMap::new(),
        };
        let obj_id = sim.handle_place_object(player, &valid_packet).unwrap();
        let obj = sim.sectors.get_object(obj_id).unwrap();
        assert_eq!(obj.transform.scale.0, 100.0); // clamped to MAX_SCALE
        assert_eq!(obj.transform.scale.1, 0.01); // clamped to MIN_SCALE
    }

    #[test]
    fn test_world_object_resync_rate_limiting() {
        use shardspan_schema::client::{PlaceObjectPacket, Vec3, WorldObjectResyncPacket};
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (200.0, 200.0, 200.0));
        let mut sim = TickSimulation::new(1, bounds);
        let player = Guid::new(EntityType::Player, 1, 555);
        sim.spawn_entity(player, (10.0, 10.0, 10.0));
        let sector = shardspan_core::world::SectorCoord3D::from_world_pos((10.0, 10.0, 10.0));
        sim.sectors.mark_sector_loaded(sector);

        let place_pkt = PlaceObjectPacket {
            prefab_id: 10,
            pos: Vec3::new(11.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: std::collections::HashMap::new(),
        };
        let obj_id = sim.handle_place_object(player, &place_pkt).unwrap();

        let resync_pkt = WorldObjectResyncPacket {
            object_id: obj_id.raw(),
        };

        // First resync succeeds
        let res1 = sim.handle_world_object_resync(player, &resync_pkt);
        assert!(res1.is_some());
        assert_eq!(res1.unwrap().object_id, obj_id.raw());

        // Exhaust token bucket
        for _ in 0..15 {
            sim.handle_world_object_resync(player, &resync_pkt);
        }

        // Subsequent resync is rate-limited and rejected
        let res_exhausted = sim.handle_world_object_resync(player, &resync_pkt);
        assert!(
            res_exhausted.is_none(),
            "Resync should be rejected when token bucket exhausted"
        );
    }

    #[test]
    fn test_sim_movement_blocked_by_placed_world_object() {
        use shardspan_schema::client::{PlaceObjectPacket, Vec3};

        let mut sim = TickSimulation::new(
            1,
            BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0)),
        );
        let player = Guid::new(EntityType::Player, 1, 1);
        sim.spawn_entity(player, (5.0, 10.0, 10.0));

        let sector = shardspan_core::world::SectorCoord3D::from_world_pos((10.0, 10.0, 10.0));
        sim.sectors.mark_sector_loaded(sector);

        // Place object at (7.0, 10.0, 10.0) with scale 1.0
        let place_pkt = PlaceObjectPacket {
            prefab_id: 10,
            pos: Vec3::new(7.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: std::collections::HashMap::new(),
        };
        let obj_id = sim.handle_place_object(player, &place_pkt).unwrap();

        // Player attempts to move through the placed object from 5.0 to 9.0
        let res = sim.process_client_move_deterministic(player, (9.0, 10.0, 10.0), 1.0);
        assert!(res.is_err());
        assert_eq!(res.unwrap_err(), (5.0, 10.0, 10.0));

        // Now remove the object
        let removed = sim.remove_world_object(obj_id);
        assert!(removed.is_some());

        // Now unobstructed move succeeds
        let res2 = sim.process_client_move_deterministic(player, (6.0, 10.0, 10.0), 0.5);
        assert!(res2.is_ok());
    }

    #[test]
    fn test_sim_tick_history_recording_and_raycast() {
        let mut sim = TickSimulation::new(
            1,
            BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0)),
        );
        let target = Guid::new(EntityType::Player, 1, 10);
        let shooter = Guid::new(EntityType::Player, 1, 20);
        sim.spawn_entity(target, (10.0, 0.0, 0.0));
        sim.spawn_entity(shooter, (0.0, 0.0, 0.0));

        // Step 1
        sim.step_tick();
        assert_eq!(sim.history.len(), 1);
        let t0 = sim.current_time();

        // Move target to (20.0, 0.0, 0.0)
        let _ = sim.process_client_move_deterministic(target, (20.0, 0.0, 0.0), 1.0);
        sim.step_tick();
        assert_eq!(sim.history.len(), 2);
        let _t1 = sim.current_time();

        // Historical raycast directed at target's position at t0 (10.0, 0.0, 0.0)
        let hit = sim.raycast_historical((0.0, 0.0, 0.0), (1.0, 0.0, 0.0), 50.0, t0, Some(shooter));
        assert!(hit.is_some());
        let hit_res = hit.unwrap();
        assert_eq!(hit_res.target_guid, target);
        assert!((hit_res.distance - 9.5).abs() < 1e-3);

        // Historical range validation
        let range_res = sim.validate_historical_range((0.0, 0.0, 0.0), target, t0, 15.0);
        assert!(range_res.is_ok());
        assert!((range_res.unwrap() - 10.0).abs() < 1e-3);
    }

    #[test]
    fn test_sim_script_hot_reload_and_interact_lifecycle() {
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (1000.0, 1000.0, 1000.0));
        let mut sim = TickSimulation::new(1, bounds);

        let engine = Arc::new(shardspan_gameplay::WasmScriptEngine::new().unwrap());
        let runtime = Arc::new(shardspan_gameplay::WasmRuntime::new(engine).unwrap());
        let reloader = Arc::new(shardspan_gameplay::ScriptHotReloader::new(runtime.clone()));

        sim.set_script_reloader(reloader);
        sim.add_plugin(Box::new(shardspan_gameplay::WasmScriptPlugin::new(runtime)));
        sim.init_plugins();

        let e1 = Guid::new(shardspan_core::EntityType::Player, 1, 10);
        let e2 = Guid::new(shardspan_core::EntityType::Player, 1, 20);
        sim.spawn_entity(e1, (10.0, 10.0, 10.0));
        sim.spawn_entity(e2, (20.0, 20.0, 20.0));

        // Version 1 of the script: vetoes interaction
        let wat_v1 = r#"
            (module
                (func (export "on_before_interact") (param i64 i64 i32) (result i32)
                    i32.const 1
                )
            )
        "#;
        assert!(sim.reload_script("interact", wat_v1.as_bytes()).is_ok());

        let ctx = sim.hooks.dispatch_with_entities(
            &Event::BeforeInteract {
                initiator: e1,
                target: e2,
                action_id: 10,
            },
            &mut sim.entity_store,
        );
        assert!(ctx.is_canceled());
        assert_eq!(ctx.cancel_reason(), Some("script_veto"));

        // Version 2 of the script: allows interaction
        let wat_v2 = r#"
            (module
                (func (export "on_before_interact") (param i64 i64 i32) (result i32)
                    i32.const 0
                )
            )
        "#;
        assert!(sim.reload_script("interact", wat_v2.as_bytes()).is_ok());

        let ctx2 = sim.hooks.dispatch_with_entities(
            &Event::BeforeInteract {
                initiator: e1,
                target: e2,
                action_id: 10,
            },
            &mut sim.entity_store,
        );
        assert!(!ctx2.is_canceled());

        // Version 3: runaway loop fails closed
        let wat_v3 = r#"
            (module
                (func (export "on_before_interact") (param i64 i64 i32) (result i32)
                    (loop (br 0))
                    i32.const 0
                )
            )
        "#;
        assert!(sim.reload_script("interact", wat_v3.as_bytes()).is_ok());

        let ctx3 = sim.hooks.dispatch_with_entities(
            &Event::BeforeInteract {
                initiator: e1,
                target: e2,
                action_id: 10,
            },
            &mut sim.entity_store,
        );
        assert!(ctx3.is_canceled());
        assert!(ctx3
            .cancel_reason()
            .unwrap()
            .contains("script_error: out of fuel"));

        // Simulation step continues unharmed
        sim.step(0.05);
        assert_eq!(sim.tick_counter, 1);
    }

    #[test]
    fn test_tick_simulation_world_object_aoi_streaming() {
        let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
        let mut sim = TickSimulation::new(1, bounds);

        let player = Guid::new(shardspan_core::EntityType::Player, 1, 10);
        sim.spawn_entity(player, (10.0, 0.0, 10.0));
        sim.aoi.register_observer(
            1,
            player,
            ObserverConfig {
                base_radius: 100.0,
                ..Default::default()
            },
        );

        // Insert a world object in the player's vicinity
        let obj_guid = Guid::new(shardspan_core::EntityType::DynamicObject, 1, 999);
        let obj = shardspan_core::world::WorldObject::new(
            obj_guid,
            1,
            shardspan_core::world::Transform3D::new(
                (15.0, 0.0, 15.0),
                (0.0, 0.0, 0.0, 1.0),
                (1.0, 1.0, 1.0),
            ),
            BoundingBox3D::new((14.0, -1.0, 14.0), (16.0, 1.0, 16.0)),
            shardspan_core::container::ContainerOwner::Character(10),
        );
        sim.insert_world_object(obj);

        assert!(sim.pending_broadcast_jobs.is_empty());

        // Step simulation tick: world object AoI jobs should be queued!
        sim.step(0.05);

        assert!(!sim.pending_broadcast_jobs.is_empty());
        let has_world_obj_spawn = sim.pending_broadcast_jobs.iter().any(|job| {
            job.packets.iter().any(|pkt| {
                matches!(
                    pkt,
                    shardspan_schema::client::ClientPacket::WorldObjectSpawn(_)
                )
            })
        });
        assert!(
            has_world_obj_spawn,
            "WorldObjectSpawn packet must be queued in AoI broadcast jobs"
        );
    }

    #[test]
    fn test_despawn_entity_cleans_up_all_tracking_stores() {
        let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
        let mut sim = TickSimulation::new(1, bounds);

        let guid = Guid::new(shardspan_core::EntityType::Player, 1, 55);
        sim.spawn_entity(guid, (0.0, 0.0, 0.0));
        sim.aoi
            .register_observer(100, guid, ObserverConfig::default());
        sim.last_migration_ticks.insert(guid, 10);
        sim.session_epochs.insert(guid, 3);
        sim.sectors.check_rate_limit(guid);

        assert!(sim.entity_store.contains_guid(guid));
        assert!(sim.aoi.get_observer(100).is_some());
        assert!(sim.session_epochs.contains_key(&guid));
        assert!(sim.last_migration_ticks.contains_key(&guid));

        // Despawn entity
        assert!(sim.despawn_entity(guid));

        assert!(!sim.entity_store.contains_guid(guid));
        assert!(
            sim.aoi.get_observer(100).is_none(),
            "AoI observer must be unregistered"
        );
        assert!(
            !sim.session_epochs.contains_key(&guid),
            "session epoch must be removed"
        );
        assert!(
            !sim.last_migration_ticks.contains_key(&guid),
            "last migration tick must be removed"
        );
    }

    #[test]
    fn test_handle_interact_object_hooks_and_veto() {
        let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
        let mut sim = TickSimulation::new(1, bounds);

        let player = Guid::new(shardspan_core::EntityType::Player, 1, 10);
        sim.spawn_entity(player, (0.0, 0.0, 0.0));

        let obj_guid = Guid::new(shardspan_core::EntityType::DynamicObject, 1, 200);
        let mut obj = shardspan_core::world::WorldObject::new(
            obj_guid,
            1,
            shardspan_core::world::Transform3D::new(
                (2.0, 0.0, 0.0),
                (0.0, 0.0, 0.0, 1.0),
                (1.0, 1.0, 1.0),
            ),
            BoundingBox3D::new((1.5, -0.5, -0.5), (2.5, 0.5, 0.5)),
            shardspan_core::container::ContainerOwner::Character(10),
        );
        obj.state_flags |= shardspan_core::world::world_object_flags::INTERACTIVE;
        sim.insert_world_object(obj);

        let pkt = shardspan_schema::client::InteractObjectPacket {
            object_id: obj_guid.raw(),
            action_type: 1,
        };

        // Without veto, interaction succeeds
        assert!(sim.handle_interact_object(player, &pkt));

        // Register a veto hook
        sim.hooks.register_fn(|event, ctx| {
            if let shardspan_core::Event::BeforeInteract { .. } = event {
                ctx.cancel("forbidden");
            }
        });

        // Now interaction is vetoed
        assert!(!sim.handle_interact_object(player, &pkt));
    }

    #[test]
    fn test_passenger_walking_on_fast_moving_ship_and_atomic_migration_group() {
        let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
        let mut sim = TickSimulation::new(1, bounds);
        sim.kinematics = KinematicValidator::new(7.0); // 7.0 m/s base speed cap

        let ship_guid = Guid::new(shardspan_core::EntityType::DynamicObject, 1, 100);
        let passenger_guid = Guid::new(shardspan_core::EntityType::Player, 1, 101);

        sim.spawn_entity(ship_guid, (0.0, 0.0, 0.0));
        sim.spawn_entity(passenger_guid, (0.0, 0.0, 0.0));

        let now = std::time::Instant::now();
        sim.kinematic_states.insert(
            ship_guid,
            EntityKinematicState::new(now).with_position((0.0, 0.0, 0.0)),
        );
        sim.kinematic_states.insert(
            passenger_guid,
            EntityKinematicState::new(now).with_position((0.0, 0.0, 0.0)),
        );

        // Attach passenger to ship at local position (1.0, 0.0, 0.0)
        assert!(sim
            .entity_store
            .attach_child(passenger_guid, ship_guid, (1.0, 0.0, 0.0), 0.0));
        sim.kinematic_states
            .get_mut(&passenger_guid)
            .unwrap()
            .last_position = (1.0, 0.0, 0.0);

        // Grant impulse allowance to the ship for high-speed travel (50 m/s)
        sim.kinematics.grant_impulse(
            sim.kinematic_states.get_mut(&ship_guid).unwrap(),
            50.0,
            10,
            sim.tick_counter,
        );

        // Ship advances 2.5m in a 50ms tick (50 m/s)
        let ship_new_pos = (2.5, 0.0, 0.0);
        let res_ship = sim.process_client_move_deterministic(ship_guid, ship_new_pos, 0.05);
        assert!(
            res_ship.is_ok(),
            "Ship movement within impulse allowance must pass"
        );

        // Hierarchy transform propagation should have automatically updated passenger world pos and kinematic last_position
        let passenger = sim.entity_store.get_by_guid(passenger_guid).unwrap();
        assert_eq!(passenger.position, (3.5, 0.0, 0.0)); // 2.5 + 1.0 = 3.5
        let passenger_k_state = sim.kinematic_states.get(&passenger_guid).unwrap();
        assert_eq!(passenger_k_state.last_position, (3.5, 0.0, 0.0));

        // Passenger walks locally 0.3m on deck in 50ms (from local 1.0 to 1.3 -> world 3.5 to 3.8)
        // Local speed: 0.3 / 0.05 = 6.0 m/s <= 7.0 m/s
        let passenger_new_world_pos = (3.8, 0.0, 0.0);
        let res_passenger =
            sim.process_client_move_deterministic(passenger_guid, passenger_new_world_pos, 0.05);
        assert!(
            res_passenger.is_ok(),
            "Passenger walking 0.3m locally on moving ship must pass kinematic validation"
        );

        let passenger = sim.entity_store.get_by_guid(passenger_guid).unwrap();
        assert!((passenger.local_position.0 - 1.3).abs() < 1e-4);

        // Boundary Migration: passenger must NEVER migrate independently
        assert!(
            !sim.check_boundary_migration(passenger_guid, (600.0, 0.0, 0.0), 1.0, 20),
            "Child entity must not trigger independent boundary migration"
        );

        // Ship crossing boundary triggers migration and collects atomic group [ship, passenger]
        assert!(
            sim.check_boundary_migration(ship_guid, (600.0, 0.0, 0.0), 1.0, 20),
            "Parent ship qualifies for boundary migration"
        );
        let group = sim.collect_migration_group(ship_guid);
        assert_eq!(group, vec![ship_guid, passenger_guid]);
    }

    #[test]
    fn test_player_session_hydration_disconnect_and_rehydration_roundtrip() {
        let mut sim = TickSimulation::new(
            1,
            BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0)),
        );
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        sim.set_snapshot_sender(tx);

        let player_guid = Guid::new(EntityType::Player, 1, 42);
        let session_id = 1001;
        let session_epoch = 1;

        // 1. Initial login hydration without prior snapshot (fresh character spawn at origin)
        let spawn_pos =
            sim.hydrate_player_session(player_guid, session_id, session_epoch, None, 50.0);
        assert_eq!(spawn_pos, (0.0, 0.0, 0.0));
        assert!(sim.entity_store.get_by_guid(player_guid).is_some());
        assert!(sim.kinematic_states.contains_key(&player_guid));
        assert!(sim.aoi.get_observer(session_id).is_some());

        // 2. Player moves and rotates
        let move_res = sim.process_client_move_deterministic(player_guid, (10.0, 0.0, 5.0), 2.0);
        assert!(move_res.is_ok());
        sim.entity_store
            .get_mut_by_guid(player_guid)
            .unwrap()
            .rotation = 1.57;

        // 3. Player disconnects -> captures snapshot, enqueues to snapshotter, despawns entity
        let snap = sim
            .disconnect_player_session(player_guid, session_epoch)
            .expect("should capture final snapshot on disconnect");
        assert_eq!(snap.guid, player_guid.0);
        assert_eq!(snap.position, (10.0, 0.0, 5.0));
        assert_eq!(snap.rotation, 1.57);
        assert!(sim.entity_store.get_by_guid(player_guid).is_none());
        assert!(sim.aoi.get_observer(session_id).is_none());

        let payload = rx
            .try_recv()
            .expect("should have enqueued snapshot payload to channel");
        assert_eq!(payload.guid, player_guid);
        assert_eq!(payload.position, (10.0, 0.0, 5.0));
        assert_eq!(payload.rotation, 1.57);

        // 4. Re-hydrate player with new session epoch = 2 using the captured snapshot
        let new_session_id = 1002;
        let new_session_epoch = 2;
        let restored_pos = sim.hydrate_player_session(
            player_guid,
            new_session_id,
            new_session_epoch,
            Some(&snap),
            50.0,
        );
        assert_eq!(restored_pos, (10.0, 0.0, 5.0));
        let rehydrated_ent = sim.entity_store.get_by_guid(player_guid).unwrap();
        assert_eq!(rehydrated_ent.position, (10.0, 0.0, 5.0));
        assert_eq!(rehydrated_ent.rotation, 1.57);
        assert!(sim.aoi.get_observer(new_session_id).is_some());
        assert!(sim.aoi.get_observer(session_id).is_none());

        // 5. Stale session epoch disconnect must be rejected
        assert!(
            sim.disconnect_player_session(player_guid, 1).is_none(),
            "stale session epoch disconnect must be rejected"
        );
    }

    #[test]
    fn test_container_transfer_notification_forwarding_and_lease_sweeping() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        // Queue container transfer notification
        let notif = ContainerTransferNotification {
            tx_id: "tx-test-123".to_string(),
            src_container_id: 10,
            dst_container_id: 20,
            item_instance_id: "item-456".to_string(),
            success: true,
            error_message: None,
        };
        sim.queue_container_transfer(notif.clone());

        // Insert an expired lease (>10s old) and a recent lease (<10s old)
        let expired_guid = Guid::new(EntityType::Player, 1, 901);
        let active_guid = Guid::new(EntityType::Player, 1, 902);
        sim.migrating_leases
            .insert(expired_guid, sim.current_time - Duration::from_secs(11));
        sim.migrating_leases.insert(active_guid, sim.current_time);

        // Step simulation
        sim.step(0.05);

        // Verify container transfer notification was forwarded to event queue
        let drained = sim.event_queue.drain::<ContainerTransferNotification>();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0], notif);

        // Verify expired lease was swept, while active lease remains
        assert!(!sim.is_migrating(expired_guid));
        assert!(sim.is_migrating(active_guid));
    }

    #[test]
    fn test_disconnect_session_by_id_captures_snapshot_and_tombstones() {
        let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
        let mut sim = TickSimulation::new(1, bounds);
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        sim.set_snapshot_sender(tx);

        let player_guid = Guid::new(EntityType::Player, 1, 777);
        let session_id = 4242;
        let session_epoch = 1;

        sim.hydrate_player_session(player_guid, session_id, session_epoch, None, 50.0);
        assert!(sim.entity_store.get_by_guid(player_guid).is_some());
        assert!(sim.aoi.get_observer(session_id).is_some());
        assert!(!sim.tombstoned_entities.contains_key(&player_guid));

        // Disconnect by session ID
        let snap = sim
            .disconnect_session_by_id(session_id)
            .expect("must return snapshot on session disconnect");
        assert_eq!(snap.guid, player_guid.0);

        // Verify entity despawned, observer unregistered, snapshot enqueued, and tombstoned
        assert!(sim.entity_store.get_by_guid(player_guid).is_none());
        assert!(sim.aoi.get_observer(session_id).is_none());
        assert!(!sim.kinematic_states.contains_key(&player_guid));
        assert!(sim.tombstoned_entities.contains_key(&player_guid));

        let payload = rx.try_recv().expect("snapshot payload must be sent");
        assert_eq!(payload.guid, player_guid);

        // Second disconnect on already removed session returns None
        assert!(sim.disconnect_session_by_id(session_id).is_none());
    }

    #[test]
    fn test_sim_step_ephemeral_events_cleared_at_tick_boundary() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        let guid = Guid::new(EntityType::Player, 1, 1001);
        assert!(sim.spawn_entity(guid, (0.0, 0.0, 0.0)));

        // Add action queue with channeling action
        let mut queue = shardspan_core::ActionQueue::new();
        let action = shardspan_core::TimedAction::new(
            1,
            2.0,
            shardspan_core::ActionInterruptFlags::default(),
            None,
        );
        let mut events = shardspan_core::EventQueue::new();
        queue
            .start_action(
                guid,
                action,
                shardspan_core::QueuePolicy::Replace,
                &mut events,
            )
            .unwrap();
        sim.entity_store
            .get_mut_by_guid(guid)
            .unwrap()
            .add_component(queue);

        // Step simulation: ActionTickSystem advances action and emits ActionProgressEvent
        sim.step(0.05);

        // At end of tick, ephemeral ActionProgressEvent should be purged from event_queue
        let progress_events = sim
            .event_queue
            .drain::<shardspan_core::ActionProgressEvent>();
        assert!(
            progress_events.is_empty(),
            "ActionProgressEvent must be cleared at tick boundary"
        );
    }

    #[test]
    fn test_hydrate_player_session_falls_back_from_obstructed_spawn() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds).with_default_spawn_position((0.0, 0.0, 5.0));

        // Register a static obstacle at the origin (mimicking the Village Well)
        let obstacle_guid = Guid::new(EntityType::DynamicObject, 1, 1);
        if let Ok(mut cw) = sim.collision_world.write() {
            cw.register_obstacle(
                obstacle_guid,
                BoundingBox3D::new((-1.25, -1.0, -1.25), (1.25, 1.0, 1.25)),
            );
        }

        // 1. Fresh session without snapshot should spawn at default_spawn_position (0, 0, 5)
        let player_guid = Guid::new(EntityType::Player, 1, 101);
        let pos = sim.hydrate_player_session(player_guid, 5001, 1, None, 50.0);
        assert_eq!(pos, (0.0, 0.0, 5.0));

        // Forward movement from (0, 0, 5) should succeed without kinematic violation
        assert!(sim
            .process_client_move_deterministic(player_guid, (0.0, 0.0, 5.35), 0.05)
            .is_ok());

        // 2. Session with an obstructed saved snapshot at (0, 0, 0) must also fall back to (0, 0, 5)
        let player_guid_2 = Guid::new(EntityType::Player, 1, 102);
        let obstructed_snap = shardspan_storage::EntitySnapshot {
            guid: player_guid_2.raw(),
            position: (0.0, 0.0, 0.0),
            rotation: 0.0,
            attributes: serde_json::Value::Null,
            state_blob: None,
            version: 1,
            timestamp: 0,
        };
        let pos_2 =
            sim.hydrate_player_session(player_guid_2, 5002, 1, Some(&obstructed_snap), 50.0);
        assert_eq!(pos_2, (0.0, 0.0, 5.0));
    }

    #[test]
    fn test_process_client_input_rejects_obstructed_initial_movement_spawn() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds).with_default_spawn_position((0.0, 0.0, 5.0));

        let obstacle_guid = Guid::new(EntityType::DynamicObject, 1, 1);
        if let Ok(mut cw) = sim.collision_world.write() {
            cw.register_obstacle(
                obstacle_guid,
                BoundingBox3D::new((-1.25, -1.0, -1.25), (1.25, 1.0, 1.25)),
            );
        }

        let player_guid = Guid::new(EntityType::Player, 1, 202);
        let input = QueuedClientInput {
            session_id: 6001,
            entity_guid: player_guid.raw(),
            session_epoch: 1,
            packet: shardspan_schema::client::ClientPacket::Movement(
                shardspan_schema::client::MovementPacket {
                    entity_id: player_guid.raw(),
                    position: shardspan_schema::client::Vec3::new(0.0, 0.0, 0.0),
                    velocity: shardspan_schema::client::Vec3::new(0.0, 0.0, 0.0),
                    yaw: 0.0,
                    pitch: 0.0,
                    timestamp: 0,
                    sequence: 1,
                },
            ),
        };
        sim.handle_client_input(input);

        // Player entity must be placed at the unobstructed default spawn, not inside the obstacle
        let ent = sim
            .entity_store
            .get_by_guid(player_guid)
            .expect("player should be hydrated");
        assert_eq!(ent.position, (0.0, 0.0, 5.0));

        // Client at (0,0,0) should receive a MovementCorrection snapping it to (0,0,5)
        let has_correction = sim.pending_broadcast_jobs.iter().any(|job| {
            job.packets.iter().any(|pkt| {
                matches!(
                    pkt,
                    shardspan_schema::client::ClientPacket::MovementCorrection(corr)
                        if (corr.corrected_position.x, corr.corrected_position.y, corr.corrected_position.z)
                            == (0.0, 0.0, 5.0)
                )
            })
        });
        assert!(
            has_correction,
            "expected MovementCorrection to (0.0, 0.0, 5.0)"
        );
    }

    #[test]
    fn test_tombstoned_entities_ttl_sweep() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        let expired_guid = Guid::new(EntityType::Npc, 1, 501);
        let active_guid = Guid::new(EntityType::Npc, 1, 502);

        assert!(sim.spawn_entity(expired_guid, (0.0, 0.0, 0.0)));
        assert!(sim.spawn_entity(active_guid, (5.0, 0.0, 0.0)));

        assert!(sim.despawn_entity(expired_guid));
        // Backdate expired_guid tombstone by 61 seconds
        sim.tombstoned_entities
            .insert(expired_guid, sim.current_time - Duration::from_secs(61));
        assert!(sim.despawn_entity(active_guid));

        sim.step(0.05);

        assert!(!sim.tombstoned_entities.contains_key(&expired_guid));
        assert!(sim.tombstoned_entities.contains_key(&active_guid));
    }

    #[test]
    fn test_migrating_lease_10s_ttl_exceeds_rpc_timeout() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        let g_recent = Guid::new(EntityType::Player, 1, 601);
        let g_expired = Guid::new(EntityType::Player, 1, 602);
        sim.spawn_entity(g_recent, (0.0, 0.0, 0.0));
        sim.spawn_entity(g_expired, (5.0, 0.0, 0.0));

        // Lease acquired 6 seconds ago must STILL be retained under 10s TTL
        sim.migrating_leases
            .insert(g_recent, sim.current_time - Duration::from_secs(6));
        // Lease acquired 11 seconds ago must be swept
        sim.migrating_leases
            .insert(g_expired, sim.current_time - Duration::from_secs(11));

        sim.step(0.05);

        assert!(sim.is_migrating(g_recent));
        assert!(!sim.is_migrating(g_expired));
    }

    #[test]
    fn test_place_object_property_bounds() {
        use shardspan_schema::client::{PlaceObjectPacket, Vec3};
        let bounds = BoundingBox3D::new((0.0, 0.0, 0.0), (200.0, 200.0, 200.0));
        let mut sim = TickSimulation::new(1, bounds);
        let player = Guid::new(EntityType::Player, 1, 888);
        sim.spawn_entity(player, (10.0, 10.0, 10.0));
        let sector = shardspan_core::world::SectorCoord3D::from_world_pos((10.0, 10.0, 10.0));
        sim.sectors.mark_sector_loaded(sector);

        // 1. Too many properties (> 64) rejected
        let mut too_many = std::collections::HashMap::new();
        for i in 0..=TickSimulation::MAX_PLACE_OBJECT_PROPERTIES {
            too_many.insert(format!("k{i}"), "v".to_string());
        }
        let pkt_too_many = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(12.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: too_many,
        };
        assert!(matches!(
            sim.handle_place_object(player, &pkt_too_many),
            Err(crate::sector::PlacementError::InvalidProperties(_))
        ));

        // 2. Oversized key (> 256 bytes) rejected
        let mut long_key = std::collections::HashMap::new();
        long_key.insert(
            "k".repeat(TickSimulation::MAX_PLACE_OBJECT_KEY_LEN + 1),
            "v".to_string(),
        );
        let pkt_long_key = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(12.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: long_key,
        };
        assert!(matches!(
            sim.handle_place_object(player, &pkt_long_key),
            Err(crate::sector::PlacementError::InvalidProperties(_))
        ));

        // 3. Oversized value (> 1024 bytes) rejected
        let mut long_val = std::collections::HashMap::new();
        long_val.insert(
            "k".to_string(),
            "v".repeat(TickSimulation::MAX_PLACE_OBJECT_VALUE_LEN + 1),
        );
        let pkt_long_val = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(12.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: long_val,
        };
        assert!(matches!(
            sim.handle_place_object(player, &pkt_long_val),
            Err(crate::sector::PlacementError::InvalidProperties(_))
        ));

        // 4. Exact boundary (64 keys, 256-byte key, 1024-byte value) succeeds
        let mut boundary = std::collections::HashMap::new();
        boundary.insert(
            "a".repeat(TickSimulation::MAX_PLACE_OBJECT_KEY_LEN),
            "b".repeat(TickSimulation::MAX_PLACE_OBJECT_VALUE_LEN),
        );
        for i in 1..TickSimulation::MAX_PLACE_OBJECT_PROPERTIES {
            boundary.insert(format!("k{i}"), "ok".to_string());
        }
        let pkt_boundary = PlaceObjectPacket {
            prefab_id: 1,
            pos: Vec3::new(12.0, 10.0, 10.0),
            rot: (0.0, 0.0, 0.0, 1.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            properties: boundary,
        };
        assert!(sim.handle_place_object(player, &pkt_boundary).is_ok());
    }

    #[test]
    fn test_topology_partitions_ownership_and_octree_expansion() {
        let initial = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, initial);
        assert!(sim.owns_position((0.0, 0.0, 0.0)));
        assert_eq!(sim.distance_to_owned_bounds((0.0, 0.0, 0.0)), 0.0);

        let e_left = Guid::new(EntityType::Player, 1, 1);
        let e_right = Guid::new(EntityType::Npc, 1, 2);
        assert!(sim.spawn_entity(e_left, (-25.0, 0.0, 0.0)));
        assert!(sim.spawn_entity(e_right, (25.0, 0.0, 0.0)));
        assert_eq!(sim.owned_entity_count(), 2);

        let p1 = BoundingBox3D::new((-100.0, -100.0, -100.0), (0.0, 100.0, 100.0));
        let p2 = BoundingBox3D::new((0.0, -100.0, -100.0), (150.0, 100.0, 100.0));
        sim.apply_topology_partitions(&[
            (p1, 1, "mmo-node-0.mmo-node:50052".to_string()),
            (p2, 2, "mmo-node-1.mmo-node:50052".to_string()),
        ]);

        assert_eq!(sim.owned_bounds, vec![p1]);
        assert_eq!(sim.peer_partitions.len(), 1);
        assert_eq!(
            sim.octree.bounds,
            BoundingBox3D::new((-100.0, -100.0, -100.0), (150.0, 100.0, 100.0))
        );
        assert!(sim.owns_position((-25.0, 0.0, 0.0)));
        assert!(!sim.owns_position((25.0, 0.0, 0.0)));
        assert_eq!(sim.owned_entity_count(), 1);
        assert!((sim.distance_to_owned_bounds((5.0, 0.0, 0.0)) - 5.0).abs() < 1e-4);
        assert_eq!(
            sim.find_peer_for_position((25.0, 0.0, 0.0)),
            Some((2, "mmo-node-1.mmo-node:50052".to_string()))
        );
        // Nearest peer fallback when outside both boxes on Y axis
        assert_eq!(
            sim.find_peer_for_position((25.0, 120.0, 0.0)),
            Some((2, "mmo-node-1.mmo-node:50052".to_string()))
        );
        // Octree rebuilt with existing entities intact
        assert_eq!(sim.octree.query_range(&sim.octree.bounds).len(), 2);

        // Standby node configuration (0 owned partitions, non-empty peer partitions)
        let mut standby = TickSimulation::new(3, initial);
        assert!(standby.spawn_entity(Guid::new(EntityType::Player, 3, 1), (25.0, 0.0, 0.0)));
        standby.apply_topology_partitions(&[
            (p1, 1, "mmo-node-0.mmo-node:50052".to_string()),
            (p2, 2, "mmo-node-1.mmo-node:50052".to_string()),
        ]);
        assert!(standby.owned_bounds.is_empty());
        assert!(!standby.owns_position((-25.0, 0.0, 0.0)));
        assert!(!standby.owns_position((25.0, 0.0, 0.0)));
        assert_eq!(standby.owned_entity_count(), 0);
        let standby_batches = standby.collect_entities_for_peer_partitions();
        assert_eq!(
            standby_batches
                .get(&(2, "mmo-node-1.mmo-node:50052".to_string()))
                .map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn test_collect_entities_for_peer_partitions_hierarchy_and_dedup() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        let p1 = BoundingBox3D::new((-100.0, -100.0, -100.0), (0.0, 100.0, 100.0));
        let p2 = BoundingBox3D::new((0.0, -100.0, -100.0), (100.0, 100.0, 100.0));

        let owned_player = Guid::new(EntityType::Player, 1, 1);
        let ship_guid = Guid::new(EntityType::DynamicObject, 1, 2);
        let passenger_guid = Guid::new(EntityType::Player, 1, 3);
        assert!(sim.spawn_entity(owned_player, (-10.0, 0.0, 0.0)));
        assert!(sim.spawn_entity(ship_guid, (20.0, 0.0, 0.0)));
        assert!(sim.spawn_entity(passenger_guid, (21.0, 1.0, 0.0)));
        assert!(sim
            .entity_store
            .attach_child(passenger_guid, ship_guid, (1.0, 1.0, 0.0), 0.0));

        // Static WorldObject in sectors should never be included even if its GUID appears in entity_store
        let static_obj_guid = Guid::new(EntityType::DynamicObject, 1, 99);
        let world_obj = shardspan_core::WorldObject::new(
            static_obj_guid,
            7,
            shardspan_core::Transform3D::new(
                (25.0, 0.0, 0.0),
                (0.0, 0.0, 0.0, 1.0),
                (1.0, 1.0, 1.0),
            ),
            BoundingBox3D::new((24.0, -1.0, -1.0), (26.0, 1.0, 1.0)),
            shardspan_core::ContainerOwner::System("test".to_string()),
        );
        sim.insert_world_object(world_obj);
        assert!(sim.spawn_entity(static_obj_guid, (25.0, 0.0, 0.0)));

        sim.apply_topology_partitions(&[
            (p1, 1, "127.0.0.1:50051".to_string()),
            (p2, 2, "127.0.0.1:50052".to_string()),
        ]);

        let batches = sim.collect_entities_for_peer_partitions();
        assert_eq!(batches.len(), 1);
        let guids = batches
            .get(&(2, "127.0.0.1:50052".to_string()))
            .expect("peer batch present");
        assert_eq!(guids.len(), 2);
        assert!(guids.contains(&ship_guid));
        assert!(guids.contains(&passenger_guid));
        assert!(!guids.contains(&owned_player));
        assert!(!guids.contains(&static_obj_guid));
    }

    #[test]
    fn test_step_detects_boundary_crossing_and_drain_respects_hysteresis_and_cooldown() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);
        let p1 = BoundingBox3D::new((-100.0, -100.0, -100.0), (0.0, 100.0, 100.0));
        let p2 = BoundingBox3D::new((0.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        sim.apply_topology_partitions(&[
            (p1, 1, "127.0.0.1:50051".to_string()),
            (p2, 2, "127.0.0.1:50052".to_string()),
        ]);

        let runner = Guid::new(EntityType::Player, 1, 1);
        // Inside hysteresis zone (0.5 < 1.0)
        assert!(sim.spawn_entity(runner, (0.5, 0.0, 0.0)));
        // Advance past initial cooldown window
        sim.tick_counter = TickSimulation::DEFAULT_MIGRATION_COOLDOWN_TICKS + 1;
        sim.step_tick();
        assert!(sim.pending_migrations.is_empty());

        // Move past hysteresis margin (1.5 >= 1.0)
        if let Some(ent) = sim.entity_store.get_mut_by_guid(runner) {
            ent.position = (1.5, 0.0, 0.0);
        }
        sim.step_tick();
        assert_eq!(sim.pending_migrations, vec![runner]);

        // Cooldown prevents re-queueing immediately if recently migrated
        let drained = sim.drain_boundary_migrations_by_peer();
        assert!(sim.pending_migrations.is_empty());
        assert_eq!(
            drained.get(&(2, "127.0.0.1:50052".to_string())),
            Some(&vec![runner])
        );

        sim.set_last_migration_tick(runner, sim.tick_counter);
        sim.step_tick();
        assert!(sim.pending_migrations.is_empty());
    }

    #[test]
    fn test_collect_all_entities_for_drain_includes_owned_hierarchies_and_skips_static_objects() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let mut sim = TickSimulation::new(1, bounds);

        let p1 = BoundingBox3D::new((-100.0, -100.0, -100.0), (0.0, 100.0, 100.0));
        let p2 = BoundingBox3D::new((0.0, -100.0, -100.0), (100.0, 100.0, 100.0));

        let owned_ship = Guid::new(EntityType::DynamicObject, 1, 10);
        let passenger = Guid::new(EntityType::Player, 1, 11);
        let static_obj = Guid::new(EntityType::DynamicObject, 1, 12);
        let tombstoned = Guid::new(EntityType::Player, 1, 13);

        assert!(sim.spawn_entity(owned_ship, (-20.0, 0.0, 0.0)));
        assert!(sim.spawn_entity(passenger, (-20.0, 1.0, 0.0)));
        assert!(sim
            .entity_store
            .attach_child(passenger, owned_ship, (0.0, 1.0, 0.0), 0.0));
        assert!(sim.spawn_entity(static_obj, (-10.0, 0.0, 0.0)));
        assert!(sim.spawn_entity(tombstoned, (-30.0, 0.0, 0.0)));
        sim.tombstoned_entities
            .insert(tombstoned, std::time::Instant::now());

        let obj = shardspan_core::WorldObject::new(
            static_obj,
            1,
            shardspan_core::Transform3D::new(
                (-10.0, 0.0, 0.0),
                (0.0, 0.0, 0.0, 1.0),
                (1.0, 1.0, 1.0),
            ),
            BoundingBox3D::new((-11.0, -1.0, -1.0), (-9.0, 1.0, 1.0)),
            shardspan_core::ContainerOwner::System("test".to_string()),
        );
        sim.insert_world_object(obj);

        sim.apply_topology_partitions(&[
            (p1, 1, "127.0.0.1:50051".to_string()),
            (p2, 2, "127.0.0.1:50052".to_string()),
        ]);

        let batches = sim.collect_all_entities_for_drain();
        assert_eq!(batches.len(), 1);
        let guids = batches
            .get(&(2, "127.0.0.1:50052".to_string()))
            .expect("peer 2 batch must exist");
        assert!(guids.contains(&owned_ship));
        assert!(guids.contains(&passenger));
        assert!(!guids.contains(&static_obj));
        assert!(!guids.contains(&tombstoned));
    }

    #[test]
    fn test_default_motion_mode_propagation() {
        let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let default_sim = TickSimulation::new(1, bounds);
        assert_eq!(default_sim.default_motion_mode, MotionMode::DiscreteGround);

        let mode_6dof = MotionMode::Newtonian6DoF {
            max_acceleration: 250.0,
            linear_damping: 0.2,
        };
        let mut sim = TickSimulation::new(1, bounds).with_default_motion_mode(mode_6dof);
        assert_eq!(sim.default_motion_mode, mode_6dof);

        // 1. hydrate_player_session propagates default_motion_mode
        let p1 = Guid::new(EntityType::Player, 1, 1);
        sim.hydrate_player_session(p1, 1001, 1, None, 80.0);
        assert_eq!(sim.kinematic_states[&p1].motion_mode, mode_6dof);

        // 2. compute_server_dt_with_seq propagates default_motion_mode
        let p2 = Guid::new(EntityType::Player, 1, 2);
        sim.spawn_entity(p2, (0.0, 0.0, 0.0));
        sim.compute_server_dt_with_seq(p2, 1);
        assert_eq!(sim.kinematic_states[&p2].motion_mode, mode_6dof);

        // 3. process_client_move_with_seq propagates updated set_default_motion_mode
        let custom_mode = MotionMode::Newtonian6DoF {
            max_acceleration: 120.0,
            linear_damping: 0.1,
        };
        sim.set_default_motion_mode(custom_mode);
        let p3 = Guid::new(EntityType::Player, 1, 3);
        sim.spawn_entity(p3, (0.0, 0.0, 0.0));
        // (0.1, 0.1, 0.1) in 0.05s => speed ~3.46 m/s, accel ~69.3 m/s^2 <= 120 * 1.1
        let res = sim.process_client_move_with_seq(p3, (0.1, 0.1, 0.1), 1);
        assert!(res.is_ok());
        assert_eq!(sim.kinematic_states[&p3].motion_mode, custom_mode);
    }

    #[test]
    fn test_village_chat_end_to_end_proximity_and_shout_broadcast_jobs() {
        use shardspan_gameplay::village::{
            VillageChatChannel, VillageChatEventResponse, VillageChatRequest, VillagePlugin,
            VILLAGE_CHAT_ACTION_ID, VILLAGE_CHAT_SUB_OPCODE,
        };
        use shardspan_schema::client::{ClientPacket, InteractionPacket, InteractionType};

        let bounds = BoundingBox3D::new((-200.0, -200.0, -200.0), (200.0, 200.0, 200.0));
        let mut sim = TickSimulation::new(1, bounds);
        sim.add_plugin(Box::new(VillagePlugin::new()));
        sim.init_plugins();

        let p1 = Guid::new(EntityType::Player, 1, 1);
        let p2 = Guid::new(EntityType::Player, 1, 2);
        let p3 = Guid::new(EntityType::Player, 1, 3);

        // p1 and p2 nearby (10m apart), p3 far away (60m away)
        sim.hydrate_player_session(p1, 101, 1, None, 80.0);
        sim.hydrate_player_session(p2, 102, 1, None, 80.0);
        sim.hydrate_player_session(p3, 103, 1, None, 80.0);
        sim.entity_store.get_mut_by_guid(p1).unwrap().position = (0.0, 0.0, 0.0);
        sim.entity_store.get_mut_by_guid(p2).unwrap().position = (10.0, 0.0, 0.0);
        sim.entity_store.get_mut_by_guid(p3).unwrap().position = (60.0, 0.0, 0.0);

        // Clear any initial broadcast jobs
        sim.drain_broadcast_jobs();

        // 1. Proximity chat from p1 -> delivered only to sessions 101 (p1) and 102 (p2)
        let prox_payload = serde_json::to_vec(&VillageChatRequest {
            message: "Hey neighbor!".to_string(),
        })
        .unwrap();
        sim.handle_client_input(QueuedClientInput {
            session_id: 101,
            entity_guid: p1.raw(),
            session_epoch: 1,
            packet: ClientPacket::Interaction(InteractionPacket {
                source_guid: p1.raw(),
                target_guid: 0,
                interaction_type: InteractionType::Custom(VILLAGE_CHAT_SUB_OPCODE as u8),
                action_id: VILLAGE_CHAT_ACTION_ID,
                payload: bytes::Bytes::from(prox_payload),
            }),
        });

        let jobs = sim.drain_broadcast_jobs();
        let prox_sessions: HashSet<u64> = jobs.iter().map(|j| j.session_id).collect();
        assert_eq!(prox_sessions, HashSet::from([101, 102]));
        for job in &jobs {
            assert_eq!(job.packets.len(), 1);
            match &job.packets[0] {
                ClientPacket::InteractionResult(res) => {
                    assert_eq!(res.action_id, VILLAGE_CHAT_ACTION_ID);
                    assert!(res.success);
                    let decoded: VillageChatEventResponse =
                        serde_json::from_slice(&res.payload).unwrap();
                    assert_eq!(decoded.chat_message.channel, VillageChatChannel::Proximity);
                    assert_eq!(decoded.chat_message.text, "Hey neighbor!");
                }
                other => panic!("Expected InteractionResult, got {:?}", other),
            }
        }

        // 2. /shout from p1 -> delivered to all 3 sessions (101, 102, 103)
        let shout_payload = serde_json::to_vec(&VillageChatRequest {
            message: "/shout Hear ye!".to_string(),
        })
        .unwrap();
        sim.handle_client_input(QueuedClientInput {
            session_id: 101,
            entity_guid: p1.raw(),
            session_epoch: 1,
            packet: ClientPacket::Interaction(InteractionPacket {
                source_guid: p1.raw(),
                target_guid: 0,
                interaction_type: InteractionType::Custom(VILLAGE_CHAT_SUB_OPCODE as u8),
                action_id: VILLAGE_CHAT_ACTION_ID,
                payload: bytes::Bytes::from(shout_payload),
            }),
        });

        let shout_jobs = sim.drain_broadcast_jobs();
        let shout_sessions: HashSet<u64> = shout_jobs.iter().map(|j| j.session_id).collect();
        assert_eq!(shout_sessions, HashSet::from([101, 102, 103]));
        for job in &shout_jobs {
            assert_eq!(job.packets.len(), 1);
            match &job.packets[0] {
                ClientPacket::InteractionResult(res) => {
                    assert_eq!(res.action_id, VILLAGE_CHAT_ACTION_ID);
                    assert!(res.success);
                    let decoded: VillageChatEventResponse =
                        serde_json::from_slice(&res.payload).unwrap();
                    assert_eq!(decoded.chat_message.channel, VillageChatChannel::Shout);
                    assert_eq!(decoded.chat_message.text, "Hear ye!");
                }
                other => panic!("Expected InteractionResult, got {:?}", other),
            }
        }
    }
}
