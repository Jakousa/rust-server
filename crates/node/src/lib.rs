//! Authoritative MMO Simulation Node.
//!
//! Provides the fixed 20 Hz simulation game loop, entity store integration,
//! spatial octree partitioning, synchronous hook dispatches, and kinematic movement validation.

#![forbid(unsafe_code)]

pub mod ability_dispatcher;
pub mod aoi;
pub mod combat_pipeline;
pub mod history;
pub mod instance;
pub mod kinematics;
pub mod network;
pub mod replay;
pub mod runner;
pub mod sector;
pub mod sim;
pub mod snapshotter;
pub mod world_snapshotter;

pub use ability_dispatcher::{
    cast_boundary_sphere_aoe, cast_cross_partition_ability, BoundaryAoeOutcome, CastOutcome,
    CrossNodeDispatcher, DEFAULT_DISPATCH_TIMEOUT,
};
pub use aoi::{AoiBroadcastJob, AoiManager, CachedEntityState, ObserverConfig, ObserverState};
pub use combat_pipeline::{apply_combat_effect, CombatEffectOutcome};
pub use history::{
    HistoricalEntityRecord, HistoricalHitResult, HistoricalQueryError, HistoricalTickFrame,
    SpatialHistoryBuffer,
};
pub use instance::{InstanceDomainManager, LocalInstanceDomain, NodeInstanceError};
pub use kinematics::{
    DiscreteKinematicIntegrator, EntityKinematicState, ImpulseAllowance, KinematicConfig,
    KinematicValidator, KinematicViolation, KinematicViolationReason, MotionIntegrator, MotionMode,
    Newtonian6DoFIntegrator,
};

pub use network::{
    execute_batch_entity_migration, execute_entity_migration, execute_remote_ability,
    extract_initiator, make_remote_command, BatchMigrationReport, BroadcastJob, EntityVelocity,
    GhostBroadcaster, GhostRecord, GhostStore, MigrationError, NetworkError, NodeServiceImpl,
    RemoteCommandErrorCode,
};
pub use replay::{
    compute_simulation_state_hash, BoundaryEvent, FileTickSink, RecordedClientInput, ReplayEngine,
    ReplayError, ReplayReport, ReplayTickResult, RollingRingRecorder, TickRecord, TickRecorder,
};
pub use runner::{
    configure_simulation_runtime, resolve_advertise_addr, run_node_daemon_with_config,
    run_node_daemon_with_sim, AttachedNodePersistence, NodeRunnerConfig,
};
pub use sector::{PlacementError, SectorManager, MAX_INTERACTION_DISTANCE};
pub use sim::{AbilityCompensation, ContainerTransferNotification, TickSimulation};
pub use snapshotter::{drain_and_shutdown_node, SnapshotPayload, WriteBehindSnapshotter};
pub use world_snapshotter::{WorldObjectWriteBehindSnapshotter, WorldSnapshotter};
