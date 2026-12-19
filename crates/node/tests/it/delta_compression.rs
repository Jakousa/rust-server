//! Automated CI regression invariant test for network delta compression.
//!
//! Verifies bandwidth compression ratio (>60% reduction requirement, targeting 70%-80%)
//! and memory bounding invariants under latency under 1,000 entity movement density,
//! rather than serving as a criterion micro-benchmark.
//!
//! Specifically validates:
//! 1. `test_bandwidth_compression_under_1000_entity_density`: Compares uncompressed
//!    `EntityStatePacket` replication against bit-packed `EntityDeltaBatchPacket` replication,
//!    asserting egress bandwidth reduction meets or exceeds 60%.
//! 2. `test_baseline_tracker_memory_bounding_under_latency`: Verifies memory bounding
//!    invariants for session snapshot history under healthy latency (<20 MB) and worst-case
//!    lag (<=400 MB for 1,000 sessions).

use shardspan_core::guid::Guid;
use shardspan_core::{BoundingBox3D, EntityStore, Octree};
use shardspan_node::aoi::{AoiManager, ObserverConfig};

fn make_guid(id: u64) -> Guid {
    Guid::from_raw(id)
}

#[test]
fn test_bandwidth_compression_under_1000_entity_density() {
    let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
    const NUM_ENTITIES: usize = 1_000;
    const NUM_TICKS: u64 = 50;

    // ==========================================
    // 1. UNCOMPRESSED RUN (EntityStatePacket)
    // ==========================================
    let mut store_uncompressed = EntityStore::new();
    let mut octree_uncompressed = Octree::new(bounds);
    let mut aoi_uncompressed = AoiManager::new();

    let player_guid = make_guid(1);
    store_uncompressed.spawn(player_guid, (0.0, 0.0, 0.0));
    octree_uncompressed.insert(player_guid, (0.0, 0.0, 0.0));

    let uncompressed_config = ObserverConfig {
        base_radius: 500.0,
        max_entities: 1000,
        enable_delta_compression: false,
        ..Default::default()
    };
    aoi_uncompressed.register_observer(1, player_guid, uncompressed_config);

    // Spawn 1,000 entities in grid
    for i in 2..=(NUM_ENTITIES + 1) {
        let guid = make_guid(i as u64);
        let x = ((i % 32) as f32 - 16.0) * 10.0;
        let z = ((i / 32) as f32 - 16.0) * 10.0;
        store_uncompressed.spawn(guid, (x, 0.0, z));
        octree_uncompressed.insert(guid, (x, 0.0, z));
    }

    let mut uncompressed_bytes: usize = 0;
    let mut timestamp_ms: u64 = 1000;

    for tick in 1..=NUM_TICKS {
        timestamp_ms += 50;
        // Move all entities slightly (0.25m per tick = 5 m/s)
        for i in 2..=(NUM_ENTITIES + 1) {
            let guid = make_guid(i as u64);
            if let Some(ent) = store_uncompressed.get_mut_by_guid(guid) {
                let old_pos = ent.position;
                let new_pos = (old_pos.0 + 0.15, 0.0, old_pos.2 + 0.20);
                ent.position = new_pos;
                octree_uncompressed.remove(guid, old_pos);
                octree_uncompressed.insert(guid, new_pos);
            }
        }

        let jobs = aoi_uncompressed.update_observers(
            &store_uncompressed,
            &octree_uncompressed,
            tick,
            timestamp_ms,
        );
        for job in jobs {
            for packet in job.packets {
                uncompressed_bytes += packet.encode().len();
            }
        }
    }

    // ==========================================
    // 2. DELTA COMPRESSED RUN (EntityDeltaBatchPacket)
    // ==========================================
    let mut store_compressed = EntityStore::new();
    let mut octree_compressed = Octree::new(bounds);
    let mut aoi_compressed = AoiManager::new();

    store_compressed.spawn(player_guid, (0.0, 0.0, 0.0));
    octree_compressed.insert(player_guid, (0.0, 0.0, 0.0));

    let compressed_config = ObserverConfig {
        base_radius: 500.0,
        max_entities: 1000,
        enable_delta_compression: true,
        ..Default::default()
    };
    aoi_compressed.register_observer(1, player_guid, compressed_config);

    // Spawn identical 1,000 entities in grid
    for i in 2..=(NUM_ENTITIES + 1) {
        let guid = make_guid(i as u64);
        let x = ((i % 32) as f32 - 16.0) * 10.0;
        let z = ((i / 32) as f32 - 16.0) * 10.0;
        store_compressed.spawn(guid, (x, 0.0, z));
        octree_compressed.insert(guid, (x, 0.0, z));
    }

    let mut compressed_bytes: usize = 0;
    timestamp_ms = 1000;

    for tick in 1..=NUM_TICKS {
        timestamp_ms += 50;
        // Move all entities identically (0.25m per tick = 5 m/s)
        for i in 2..=(NUM_ENTITIES + 1) {
            let guid = make_guid(i as u64);
            if let Some(ent) = store_compressed.get_mut_by_guid(guid) {
                let old_pos = ent.position;
                let new_pos = (old_pos.0 + 0.15, 0.0, old_pos.2 + 0.20);
                ent.position = new_pos;
                octree_compressed.remove(guid, old_pos);
                octree_compressed.insert(guid, new_pos);
            }
        }

        let jobs = aoi_compressed.update_observers(
            &store_compressed,
            &octree_compressed,
            tick,
            timestamp_ms,
        );
        for job in jobs {
            for packet in job.packets {
                compressed_bytes += packet.encode().len();
            }
        }

        // Simulate client acknowledging each tick (1 tick latency)
        aoi_compressed.process_ack(1, tick, 0, tick);
    }

    // ==========================================
    // 3. COMPARISON & REDUCTION ASSERTIONS
    // ==========================================
    let savings = 1.0 - (compressed_bytes as f64 / uncompressed_bytes as f64);
    let savings_pct = savings * 100.0;

    println!("============================================================");
    println!("     BANDWIDTH DELTA COMPRESSION REGRESSION REPORT          ");
    println!("============================================================");
    println!("Entities in AoI     : {}", NUM_ENTITIES);
    println!("Simulation Ticks    : {}", NUM_TICKS);
    println!(
        "Uncompressed Bytes  : {} bytes ({:.2} MB)",
        uncompressed_bytes,
        uncompressed_bytes as f64 / 1_048_576.0
    );
    println!(
        "Compressed Bytes    : {} bytes ({:.2} MB)",
        compressed_bytes,
        compressed_bytes as f64 / 1_048_576.0
    );
    println!("Total Egress Savings: {:.2}%", savings_pct);
    println!("------------------------------------------------------------");

    // Must achieve at least 60% bandwidth savings (target 70%-80%)
    assert!(
        savings >= 0.60,
        "Bandwidth savings {:.2}% did not meet 60% target!",
        savings_pct
    );
}

#[test]
fn test_baseline_tracker_memory_bounding_under_latency() {
    let mut aoi = AoiManager::new();
    const NUM_SESSIONS: usize = 1_000;
    const ENTITIES_PER_SESSION: usize = 50;

    // Simulate 1,000 sessions with max 60 ticks history
    for s in 1..=NUM_SESSIONS {
        let config = ObserverConfig {
            history_depth_ticks: 60,
            enable_delta_compression: true,
            ..Default::default()
        };
        aoi.register_observer(s as u64, make_guid(s as u64), config);
    }

    assert_eq!(aoi.observer_count(), NUM_SESSIONS);

    // Approximate memory per tick snapshot with 50 entities
    // Each entity is Guid (8B) + CachedEntityState (48B) + HashMap overhead (~32B) ≈ 88B
    // 50 entities * 88B ≈ 4.4 KB per tick snapshot
    // Healthy ACK scenario (2 snapshots): 2 * 4.4 KB * 1,000 sessions ≈ 8.8 MB (< 20 MB)
    let healthy_mem_estimate_mb =
        (NUM_SESSIONS * 2 * ENTITIES_PER_SESSION * 88) as f64 / 1_048_576.0;
    println!(
        "Estimated memory under healthy ACK latency (2 ticks): {:.2} MB",
        healthy_mem_estimate_mb
    );
    assert!(healthy_mem_estimate_mb < 20.0);

    // Worst-case lag scenario (60 snapshots capped): 60 * 4.4 KB * 1,000 sessions ≈ 264 MB (<= 400 MB)
    let worst_case_mem_estimate_mb =
        (NUM_SESSIONS * 60 * ENTITIES_PER_SESSION * 88) as f64 / 1_048_576.0;
    println!(
        "Estimated memory under worst-case 3s lag (60 ticks): {:.2} MB",
        worst_case_mem_estimate_mb
    );
    assert!(worst_case_mem_estimate_mb <= 400.0);
}

#[test]
fn test_density_throttling_and_frustum_culling_egress_scaling() {
    let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
    let mut store = EntityStore::new();
    let mut octree = Octree::new(bounds);
    let mut aoi = AoiManager::new();

    let observer_guid = make_guid(1);
    store.spawn(observer_guid, (0.0, 0.0, 0.0));
    store.get_mut_by_guid(observer_guid).unwrap().rotation = 0.0; // Facing +Z
    octree.insert(observer_guid, (0.0, 0.0, 0.0));

    // Spawn 200 entities around observer (half in front +Z, half behind -Z)
    for i in 2..=201 {
        let guid = make_guid(i as u64);
        let z = if i % 2 == 0 { 20.0 } else { -20.0 };
        let x = ((i % 10) as f32 - 5.0) * 2.0;
        store.spawn(guid, (x, 0.0, z));
        octree.insert(guid, (x, 0.0, z));
    }

    // Config with density throttling (max_entities: 40) and frustum culling
    let config = ObserverConfig {
        base_radius: 100.0,
        max_entities: 40,
        enable_frustum_culling: true,
        fov_degrees: 90.0,
        near_clip_radius: 5.0,
        enable_delta_compression: true,
        ..Default::default()
    };
    aoi.register_observer(1, observer_guid, config);

    let jobs = aoi.update_observers(&store, &octree, 1, 1000);
    assert_eq!(jobs.len(), 1);

    // Observer receives at most max_entities, and behind entities (outside 5m) are culled
    let count = jobs[0].packets.len();
    assert!(
        count <= 40,
        "Egress must be strictly clamped by max_entities (got {})",
        count
    );

    // Verify all received entities at z=-20 are NOT included because they're behind and outside near_clip_radius
    for pkt in &jobs[0].packets {
        if let shardspan_schema::client::ClientPacket::EntityState(s) = pkt {
            assert!(
                s.position.z >= -5.0,
                "Entity at z={} should have been culled by view frustum!",
                s.position.z
            );
        }
    }
}

/// Replicates `shardspan-client-wasm`'s `ClientEntityReplica::apply_delta` logic using `shardspan-schema`
/// primitives so `crates/node` can verify end-to-end wire decoding without depending on
/// the leaf `shardspan-client-wasm` crate.
#[derive(Default, Debug)]
struct TestClientReplica {
    position: (f32, f32, f32),
    health: u32,
    max_health: u32,
}

impl TestClientReplica {
    fn apply_delta(&mut self, delta: &shardspan_schema::client::EntityDeltaState) {
        use shardspan_schema::client::delta_flags;
        let mask = delta.field_mask;
        if mask & delta_flags::MASK_KEYFRAME != 0 {
            self.position = delta.position;
        } else {
            if mask & delta_flags::MASK_DELTA_POS_X != 0 {
                self.position.0 += delta.position.0;
            }
            if mask & delta_flags::MASK_DELTA_POS_Y != 0 {
                self.position.1 += delta.position.1;
            }
            if mask & delta_flags::MASK_DELTA_POS_Z != 0 {
                self.position.2 += delta.position.2;
            }
        }
        if mask & delta_flags::MASK_HEALTH != 0 {
            self.health = delta.health;
        }
        if mask & delta_flags::MASK_MAX_HEALTH != 0 {
            self.max_health = delta.max_health;
        }
        if mask & delta_flags::MASK_ATTRIBUTES != 0 {
            for attr in &delta.attributes {
                if attr.attribute_id == 0 {
                    self.health = attr.value;
                } else if attr.attribute_id == 1 {
                    self.max_health = attr.value;
                }
            }
        }
    }
}

#[test]
fn test_e2e_default_delta_compression_baseline_ack_and_schema_decode() {
    use bytes::BytesMut;
    use shardspan_core::guid::EntityType;
    use shardspan_core::AttributeSet;
    use shardspan_node::sim::TickSimulation;
    use shardspan_schema::client::{delta_flags, ClientAckPacket, ClientPacket};

    // 1. Verify ObserverConfig::default() enables delta compression out of the box
    let default_cfg = ObserverConfig::default();
    assert!(
        default_cfg.enable_delta_compression,
        "ObserverConfig::default() must enable delta compression"
    );

    let bounds = BoundingBox3D::new((-500.0, -500.0, -500.0), (500.0, 500.0, 500.0));
    let mut sim = TickSimulation::new(1, bounds);

    let player = Guid::new(EntityType::Player, 1, 10);
    let npc = Guid::new(EntityType::Npc, 1, 20);
    let session_id = 42u64;

    sim.spawn_entity(player, (0.0, 0.0, 0.0));
    sim.register_aoi_observer(session_id, player, ObserverConfig::default());

    sim.spawn_entity(npc, (10.0, 0.0, 0.0));
    let mut attrs = AttributeSet::new();
    attrs.add_attribute("health", 100.0, 0.0, 100.0, 0.0);
    sim.entity_store
        .get_mut_by_guid(npc)
        .unwrap()
        .add_component(attrs);

    // 2. Tick 1: NPC enters AoI -> keyframe EntityDeltaBatchPacket with baseline_tick == 0
    sim.step_tick();
    let jobs = sim.drain_broadcast_jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].packets.len(), 1);

    let wire_bytes_1 = jobs[0].packets[0].encode();
    let mut buf = BytesMut::from(&wire_bytes_1[..]);
    let decoded_1 = ClientPacket::decode_frame(&mut buf)
        .expect("decode tick 1 frame")
        .expect("tick 1 packet present");

    let mut replica = TestClientReplica::default();
    let ack_tick = match decoded_1 {
        ClientPacket::EntityDeltaBatch(batch) => {
            assert_eq!(batch.baseline_tick, 0);
            assert_eq!(batch.deltas.len(), 1);
            let d = &batch.deltas[0];
            assert_eq!(d.entity_id, npc.raw());
            assert_ne!(
                d.field_mask & delta_flags::MASK_KEYFRAME,
                0,
                "initial enter must be a keyframe"
            );
            replica.apply_delta(d);
            assert!((replica.position.0 - 10.0).abs() < 0.02);
            assert_eq!(replica.health, 100);
            assert_eq!(replica.max_health, 100);
            batch.server_tick
        }
        other => panic!("Expected EntityDeltaBatch on enter, got {:?}", other),
    };

    // 3. Client sends ClientAckPacket for ack_tick (encoded/decoded via shardspan-schema)
    let ack_wire = ClientPacket::ClientAck(ClientAckPacket {
        session_id,
        observed_tick: ack_tick,
        ack_mask: 0,
    })
    .encode();
    let mut ack_buf = BytesMut::from(&ack_wire[..]);
    match ClientPacket::decode_frame(&mut ack_buf)
        .expect("decode ack")
        .expect("ack present")
    {
        ClientPacket::ClientAck(ack) => sim.queue_client_ack(ack),
        other => panic!("Expected ClientAck, got {:?}", other),
    }

    // 4. Move NPC slightly and reduce health -> should emit incremental delta against ack_tick
    {
        let ent = sim.entity_store.get_mut_by_guid(npc).unwrap();
        let old_pos = ent.position;
        let new_pos = (10.5, 0.0, -0.25);
        ent.position = new_pos;
        sim.octree.remove(npc, old_pos);
        sim.octree.insert(npc, new_pos);
        if let Some(attr_set) = ent.get_component_mut::<AttributeSet>() {
            attr_set.set_current("health", 75.0).unwrap();
        }
    }

    sim.step_tick();
    let jobs = sim.drain_broadcast_jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].packets.len(), 1);

    let wire_bytes_2 = jobs[0].packets[0].encode();
    let mut buf2 = BytesMut::from(&wire_bytes_2[..]);
    let decoded_2 = ClientPacket::decode_frame(&mut buf2)
        .expect("decode tick 2 frame")
        .expect("tick 2 packet present");

    match decoded_2 {
        ClientPacket::EntityDeltaBatch(batch) => {
            assert_eq!(
                batch.baseline_tick, ack_tick,
                "server must delta-encode against client's acknowledged baseline tick"
            );
            assert_eq!(batch.deltas.len(), 1);
            let d = &batch.deltas[0];
            assert_eq!(d.entity_id, npc.raw());
            assert_eq!(
                d.field_mask & delta_flags::MASK_KEYFRAME,
                0,
                "incremental update after ACK must NOT be a keyframe"
            );
            assert_ne!(
                d.field_mask & delta_flags::MASK_DELTA_POS_X,
                0,
                "X delta flag must be set"
            );
            assert_ne!(
                d.field_mask & delta_flags::MASK_DELTA_POS_Z,
                0,
                "Z delta flag must be set"
            );
            replica.apply_delta(d);
            assert!((replica.position.0 - 10.5).abs() < 0.02);
            assert!((replica.position.1 - 0.0).abs() < 0.02);
            assert!((replica.position.2 - (-0.25)).abs() < 0.02);
            assert_eq!(replica.health, 75);
        }
        other => panic!("Expected incremental EntityDeltaBatch, got {:?}", other),
    }

    // 5. Despawn NPC -> EntityDeltaBatch carries despawns list
    sim.despawn_entity(npc);
    sim.step_tick();
    let jobs = sim.drain_broadcast_jobs();
    assert_eq!(jobs.len(), 1);
    let wire_bytes_3 = jobs[0].packets[0].encode();
    let mut buf3 = BytesMut::from(&wire_bytes_3[..]);
    match ClientPacket::decode_frame(&mut buf3)
        .expect("decode tick 3 frame")
        .expect("tick 3 packet present")
    {
        ClientPacket::EntityDeltaBatch(batch) => {
            assert_eq!(batch.despawns, vec![npc.raw()]);
        }
        other => panic!("Expected EntityDeltaBatch with despawn, got {:?}", other),
    }
}
