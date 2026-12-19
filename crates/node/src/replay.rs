//! Deterministic tick recording and headless time-travel replay for `TickSimulation`.
//!
//! Captures ordered client inputs, RNG seeds, and cross-node boundary events per 20 Hz tick
//! into bounded in-memory ring buffers ([`RollingRingRecorder`]) or compact JSONL files
//! ([`FileTickSink`]). [`ReplayEngine`] replays recorded windows tick-by-tick and verifies
//! canonical state-hash parity via [`compute_simulation_state_hash`].

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use shardspan_core::{AttributeSet, Entity, Guid};
use shardspan_schema::client::{ClientCodecError, ClientPacket};
use thiserror::Error;

use crate::sim::{
    AbilityCompensation, ContainerTransferNotification, QueuedClientInput, TickSimulation,
};

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

fn default_dt_sec() -> f32 {
    TickSimulation::TICK_DT_SEC
}

/// Errors emitted while loading or replaying deterministic tick logs.
#[derive(Debug, Error)]
pub enum ReplayError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON parse error on line {line}: {source}")]
    JsonParse {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("failed to decode recorded ClientPacket at tick {tick}: {source}")]
    PacketDecode {
        tick: u64,
        #[source]
        source: ClientCodecError,
    },
    #[error("tick sequence mismatch: expected tick {expected}, found {actual}")]
    TickSequenceMismatch { expected: u64, actual: u64 },
    #[error(
        "state hash divergence at tick {tick}: expected 0x{expected:016x}, got 0x{actual:016x}"
    )]
    StateHashMismatch {
        tick: u64,
        expected: u64,
        actual: u64,
    },
    #[error("failed to enqueue replayed input at tick {tick}: {reason}")]
    QueueFailure { tick: u64, reason: String },
}

/// Compact, serializable representation of a [`QueuedClientInput`] captured at a tick boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedClientInput {
    pub session_id: u64,
    pub entity_guid: u64,
    pub session_epoch: u64,
    /// Wire-encoded `ClientPacket` payload (`ClientPacket::encode`).
    pub packet_bytes: Vec<u8>,
}

impl RecordedClientInput {
    /// Serializes a live [`QueuedClientInput`] into a [`RecordedClientInput`].
    pub fn from_queued(input: &QueuedClientInput) -> Self {
        Self {
            session_id: input.session_id,
            entity_guid: input.entity_guid,
            session_epoch: input.session_epoch,
            packet_bytes: input.packet.encode(),
        }
    }

    /// Decodes this recorded input back into a [`QueuedClientInput`].
    pub fn to_queued(&self) -> Result<QueuedClientInput, ClientCodecError> {
        let packet = ClientPacket::decode(&self.packet_bytes)?;
        Ok(QueuedClientInput {
            session_id: self.session_id,
            entity_guid: self.entity_guid,
            session_epoch: self.session_epoch,
            packet,
        })
    }
}

/// Cross-node or external boundary event captured during a simulation tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BoundaryEvent {
    ClientAck {
        session_id: u64,
        observed_tick: u64,
        ack_mask: u32,
    },
    AbilityCompensation {
        caster_guid: u64,
        ability_id: u32,
        resource_name: Option<String>,
        resource_amount: f32,
    },
    ContainerTransfer {
        tx_id: String,
        src_container_id: u64,
        dst_container_id: u64,
        item_instance_id: String,
        success: bool,
        error_message: Option<String>,
    },
    EntitySpawned {
        guid: u64,
        position: (f32, f32, f32),
        rotation: f32,
    },
    EntityDespawned {
        guid: u64,
    },
    Custom {
        event_type: String,
        payload: String,
    },
}

/// Complete deterministic record of a single 20 Hz simulation tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickRecord {
    pub tick: u64,
    #[serde(default = "default_dt_sec")]
    pub dt_sec: f32,
    pub rng_seed: u64,
    pub client_inputs: Vec<RecordedClientInput>,
    pub boundary_events: Vec<BoundaryEvent>,
    pub state_hash: u64,
}

/// Sink interface invoked at the end of a `TickSimulation::step` when recording is enabled.
pub trait TickRecorder: Send + Sync {
    /// Persists or buffers a single completed tick record.
    fn record_tick(&mut self, record: TickRecord);
}

impl<T: TickRecorder> TickRecorder for Arc<Mutex<T>> {
    fn record_tick(&mut self, record: TickRecord) {
        if let Ok(mut guard) = self.lock() {
            guard.record_tick(record);
        }
    }
}

/// Bounded in-memory ring buffer retaining the most recent `capacity` [`TickRecord`] entries.
#[derive(Debug, Clone)]
pub struct RollingRingRecorder {
    capacity: usize,
    buffer: VecDeque<TickRecord>,
}

impl RollingRingRecorder {
    /// Creates a new ring recorder retaining up to `capacity` tick records.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            buffer: VecDeque::with_capacity(capacity),
        }
    }

    /// Appends a tick record, evicting the oldest record if the ring is at capacity.
    pub fn push(&mut self, record: TickRecord) {
        if self.capacity == 0 {
            return;
        }
        if self.buffer.len() >= self.capacity {
            self.buffer.pop_front();
        }
        self.buffer.push_back(record);
    }

    /// Returns the number of currently buffered tick records.
    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    /// Returns `true` if no tick records are currently buffered.
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Returns the maximum capacity of the ring buffer.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Iterates over buffered tick records from oldest to newest.
    pub fn iter(&self) -> impl Iterator<Item = &TickRecord> {
        self.buffer.iter()
    }

    /// Copies buffered tick records into a `Vec` ordered from oldest to newest.
    pub fn to_vec(&self) -> Vec<TickRecord> {
        self.buffer.iter().cloned().collect()
    }

    /// Clears all buffered tick records.
    pub fn clear(&mut self) {
        self.buffer.clear();
    }

    /// Serializes all buffered records as compact JSONL to the given writer.
    pub fn write_jsonl(&self, mut writer: impl Write) -> std::io::Result<()> {
        for record in &self.buffer {
            serde_json::to_writer(&mut writer, record).map_err(std::io::Error::other)?;
            writer.write_all(b"\n")?;
        }
        writer.flush()
    }
}

impl TickRecorder for RollingRingRecorder {
    fn record_tick(&mut self, record: TickRecord) {
        self.push(record);
    }
}

/// Append-friendly JSONL file sink for durable tick recording.
pub struct FileTickSink {
    path: PathBuf,
    writer: BufWriter<File>,
    flush_on_write: bool,
}

impl FileTickSink {
    /// Creates or truncates a JSONL tick log file at `path`.
    pub fn create(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        let file = File::create(&path_buf)?;
        Ok(Self {
            path: path_buf,
            writer: BufWriter::new(file),
            flush_on_write: true,
        })
    }

    /// Opens an existing JSONL tick log file for appending (creating it if missing).
    pub fn open_append(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path_buf)?;
        Ok(Self {
            path: path_buf,
            writer: BufWriter::new(file),
            flush_on_write: true,
        })
    }

    /// Controls whether the underlying `BufWriter` is flushed after each tick write.
    pub fn set_flush_on_write(&mut self, flush_on_write: bool) {
        self.flush_on_write = flush_on_write;
    }

    /// Returns the path of the underlying JSONL log file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes a single [`TickRecord`] as a compact JSON line.
    pub fn write_record(&mut self, record: &TickRecord) -> std::io::Result<()> {
        serde_json::to_writer(&mut self.writer, record).map_err(std::io::Error::other)?;
        self.writer.write_all(b"\n")?;
        if self.flush_on_write {
            self.writer.flush()?;
        }
        Ok(())
    }

    /// Flushes buffered bytes to disk.
    pub fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }

    /// Reads all [`TickRecord`] entries from a JSONL file at `path`.
    pub fn read_records(path: impl AsRef<Path>) -> Result<Vec<TickRecord>, ReplayError> {
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let mut records = Vec::new();
        for (idx, line_res) in reader.lines().enumerate() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let record: TickRecord =
                serde_json::from_str(trimmed).map_err(|source| ReplayError::JsonParse {
                    line: idx + 1,
                    source,
                })?;
            records.push(record);
        }
        Ok(records)
    }
}

impl TickRecorder for FileTickSink {
    fn record_tick(&mut self, record: TickRecord) {
        if let Err(err) = self.write_record(&record) {
            tracing::error!(path = %self.path.display(), error = %err, "failed to write TickRecord");
        }
    }
}

/// Normalizes `-0.0` to `+0.0` and canonicalizes `NaN` bit patterns for deterministic hashing.
#[inline]
fn canonical_f32_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0_f32.to_bits()
    } else if value.is_nan() {
        f32::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

#[inline]
fn fnv1a_mix_bytes(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(FNV1A_PRIME);
    }
}

#[inline]
fn fnv1a_mix_f32(hash: &mut u64, value: f32) {
    fnv1a_mix_bytes(hash, &canonical_f32_bits(value).to_le_bytes());
}

/// Computes a deterministic, SipHash-free 64-bit FNV-1a canonical hash of simulation state.
///
/// Covers the current tick counter and, in ascending `Guid` order, each entity's GUID,
/// position, velocity, rotation, state flags, and current `"health"` attribute (if present).
pub fn compute_simulation_state_hash(sim: &TickSimulation) -> u64 {
    let mut entities: Vec<&Entity> = sim.entity_store.iter().map(|(_, ent)| ent).collect();
    entities.sort_unstable_by_key(|ent| ent.guid.raw());

    let mut hash = FNV1A_OFFSET_BASIS;
    fnv1a_mix_bytes(&mut hash, &sim.tick_counter.to_le_bytes());
    fnv1a_mix_bytes(&mut hash, &(entities.len() as u64).to_le_bytes());

    for entity in entities {
        fnv1a_mix_bytes(&mut hash, &entity.guid.raw().to_le_bytes());
        fnv1a_mix_f32(&mut hash, entity.position.0);
        fnv1a_mix_f32(&mut hash, entity.position.1);
        fnv1a_mix_f32(&mut hash, entity.position.2);
        fnv1a_mix_f32(&mut hash, entity.velocity.0);
        fnv1a_mix_f32(&mut hash, entity.velocity.1);
        fnv1a_mix_f32(&mut hash, entity.velocity.2);
        fnv1a_mix_f32(&mut hash, entity.rotation);
        fnv1a_mix_bytes(&mut hash, &entity.state_flags.to_le_bytes());

        if let Some(health) = entity
            .get_component::<AttributeSet>()
            .and_then(|attrs| attrs.get_current("health"))
        {
            fnv1a_mix_bytes(&mut hash, &[1]);
            fnv1a_mix_f32(&mut hash, health);
        } else {
            fnv1a_mix_bytes(&mut hash, &[0]);
        }
    }

    hash
}

/// Result of replaying a single [`TickRecord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayTickResult {
    pub tick: u64,
    pub state_hash: u64,
}

/// Summary produced after replaying a contiguous window of [`TickRecord`] entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayReport {
    pub ticks_replayed: usize,
    pub first_tick: Option<u64>,
    pub last_tick: Option<u64>,
    pub final_state_hash: u64,
}

/// Headless deterministic replay driver for [`TickSimulation`].
pub struct ReplayEngine {
    sim: TickSimulation,
}

impl ReplayEngine {
    /// Wraps an initialized [`TickSimulation`] for deterministic tick-by-tick replay.
    ///
    /// Any attached `tick_recorder` on `sim` is cleared to avoid recursive recording during replay.
    pub fn new(mut sim: TickSimulation) -> Self {
        sim.tick_recorder = None;
        Self { sim }
    }

    /// Returns a shared reference to the underlying simulation.
    pub fn sim(&self) -> &TickSimulation {
        &self.sim
    }

    /// Returns a mutable reference to the underlying simulation.
    pub fn sim_mut(&mut self) -> &mut TickSimulation {
        &mut self.sim
    }

    /// Consumes the engine and returns the underlying [`TickSimulation`].
    pub fn into_sim(self) -> TickSimulation {
        self.sim
    }

    /// Replays a single [`TickRecord`] and asserts exact `state_hash` parity.
    pub fn replay_tick(&mut self, record: &TickRecord) -> Result<ReplayTickResult, ReplayError> {
        let expected_tick = self.sim.tick_counter + 1;
        if record.tick != expected_tick {
            return Err(ReplayError::TickSequenceMismatch {
                expected: expected_tick,
                actual: record.tick,
            });
        }

        self.sim.rng_seed = record.rng_seed;

        for encoded in &record.client_inputs {
            let queued = encoded
                .to_queued()
                .map_err(|source| ReplayError::PacketDecode {
                    tick: record.tick,
                    source,
                })?;
            self.sim
                .queue_client_input(queued)
                .map_err(|err| ReplayError::QueueFailure {
                    tick: record.tick,
                    reason: err.to_string(),
                })?;
        }

        for event in &record.boundary_events {
            self.apply_boundary_event(record.tick, event)?;
        }

        self.sim.step(record.dt_sec);

        let actual_hash = compute_simulation_state_hash(&self.sim);
        if actual_hash != record.state_hash {
            return Err(ReplayError::StateHashMismatch {
                tick: record.tick,
                expected: record.state_hash,
                actual: actual_hash,
            });
        }

        Ok(ReplayTickResult {
            tick: record.tick,
            state_hash: actual_hash,
        })
    }

    /// Replays a contiguous slice of [`TickRecord`] entries, aligning `tick_counter` if starting
    /// mid-stream from tick `> 1` on a fresh simulation.
    pub fn replay_window(&mut self, records: &[TickRecord]) -> Result<ReplayReport, ReplayError> {
        if let Some(first) = records.first() {
            if self.sim.tick_counter == 0 && first.tick > 1 {
                self.sim.tick_counter = first.tick - 1;
            }
        }

        let mut last_hash = compute_simulation_state_hash(&self.sim);
        for record in records {
            let res = self.replay_tick(record)?;
            last_hash = res.state_hash;
        }

        Ok(ReplayReport {
            ticks_replayed: records.len(),
            first_tick: records.first().map(|r| r.tick),
            last_tick: records.last().map(|r| r.tick),
            final_state_hash: last_hash,
        })
    }

    fn apply_boundary_event(
        &mut self,
        tick: u64,
        event: &BoundaryEvent,
    ) -> Result<(), ReplayError> {
        match event {
            BoundaryEvent::ClientAck {
                session_id,
                observed_tick,
                ack_mask,
            } => {
                let ack = shardspan_schema::client::ClientAckPacket {
                    session_id: *session_id,
                    observed_tick: *observed_tick,
                    ack_mask: *ack_mask,
                };
                self.sim
                    .ack_sender
                    .try_send(ack)
                    .map_err(|err| ReplayError::QueueFailure {
                        tick,
                        reason: err.to_string(),
                    })?;
            }
            BoundaryEvent::AbilityCompensation {
                caster_guid,
                ability_id,
                resource_name,
                resource_amount,
            } => {
                let comp = AbilityCompensation {
                    caster_guid: Guid::from_raw(*caster_guid),
                    ability_id: *ability_id,
                    resource_name: resource_name.clone(),
                    resource_amount: *resource_amount,
                };
                self.sim
                    .ability_compensation_sender
                    .try_send(comp)
                    .map_err(|err| ReplayError::QueueFailure {
                        tick,
                        reason: err.to_string(),
                    })?;
            }
            BoundaryEvent::ContainerTransfer {
                tx_id,
                src_container_id,
                dst_container_id,
                item_instance_id,
                success,
                error_message,
            } => {
                let notif = ContainerTransferNotification {
                    tx_id: tx_id.clone(),
                    src_container_id: *src_container_id,
                    dst_container_id: *dst_container_id,
                    item_instance_id: item_instance_id.clone(),
                    success: *success,
                    error_message: error_message.clone(),
                };
                self.sim
                    .container_transfer_sender
                    .try_send(notif)
                    .map_err(|err| ReplayError::QueueFailure {
                        tick,
                        reason: err.to_string(),
                    })?;
            }
            BoundaryEvent::EntitySpawned {
                guid,
                position,
                rotation,
            } => {
                let g = Guid::from_raw(*guid);
                self.sim.spawn_entity(g, *position);
                if let Some(entity) = self.sim.entity_store.get_mut_by_guid(g) {
                    entity.rotation = *rotation;
                }
            }
            BoundaryEvent::EntityDespawned { guid } => {
                self.sim.despawn_entity(Guid::from_raw(*guid));
            }
            BoundaryEvent::Custom { .. } => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::{BoundingBox3D, EntityType};
    use shardspan_schema::client::{ClientAckPacket, MovementPacket, Vec3};

    fn test_bounds() -> BoundingBox3D {
        BoundingBox3D::new((-1000.0, -1000.0, -1000.0), (1000.0, 1000.0, 1000.0))
    }

    fn make_move_input(guid: Guid, seq: u32, x: f32, y: f32, z: f32) -> QueuedClientInput {
        QueuedClientInput {
            session_id: 42,
            entity_guid: guid.raw(),
            session_epoch: 1,
            packet: ClientPacket::Movement(MovementPacket {
                entity_id: guid.raw(),
                position: Vec3 { x, y, z },
                velocity: Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                yaw: 0.5,
                pitch: 0.0,
                timestamp: u64::from(seq) * 50,
                sequence: seq,
            }),
        }
    }

    #[test]
    fn identical_inputs_produce_identical_state_hash_across_replays() {
        let player_guid = Guid::new(EntityType::Player, 1, 101);
        let ring = Arc::new(Mutex::new(RollingRingRecorder::new(16)));

        let mut sim_a = TickSimulation::new(1, test_bounds());
        sim_a.rng_seed = 0xDEAD_BEEF;
        sim_a.set_tick_recorder(Some(Box::new(ring.clone())));

        sim_a.spawn_entity(player_guid, (0.0, 0.0, 0.0));
        let mut attrs = AttributeSet::new();
        attrs.add_attribute("health", 100.0, 0.0, 100.0, 0.0);
        if let Some(player) = sim_a.entity_store.get_mut_by_guid(player_guid) {
            player.add_component(attrs);
        }

        for tick in 1..=5 {
            sim_a
                .queue_client_input(make_move_input(
                    player_guid,
                    tick,
                    tick as f32 * 0.25,
                    0.0,
                    0.0,
                ))
                .expect("enqueue move");
            sim_a.step(TickSimulation::TICK_DT_SEC);
        }

        let recorded = ring.lock().expect("ring lock").to_vec();
        assert_eq!(recorded.len(), 5);

        // Replay in a fresh simulation with the exact same initial entity.
        let mut sim_b = TickSimulation::new(1, test_bounds());
        sim_b.spawn_entity(player_guid, (0.0, 0.0, 0.0));
        let mut attrs_b = AttributeSet::new();
        attrs_b.add_attribute("health", 100.0, 0.0, 100.0, 0.0);
        if let Some(player_b) = sim_b.entity_store.get_mut_by_guid(player_guid) {
            player_b.add_component(attrs_b);
        }

        let mut engine = ReplayEngine::new(sim_b);
        let report = engine
            .replay_window(&recorded)
            .expect("replay should match state hashes");

        assert_eq!(report.ticks_replayed, 5);
        assert_eq!(report.first_tick, Some(1));
        assert_eq!(report.last_tick, Some(5));
        assert_eq!(
            report.final_state_hash,
            compute_simulation_state_hash(&sim_a)
        );
    }

    #[test]
    fn rolling_ring_recorder_evicts_oldest_when_at_capacity() {
        let mut ring = RollingRingRecorder::new(3);
        for tick in 1..=5 {
            ring.record_tick(TickRecord {
                tick,
                dt_sec: TickSimulation::TICK_DT_SEC,
                rng_seed: tick * 10,
                client_inputs: Vec::new(),
                boundary_events: Vec::new(),
                state_hash: tick * 100,
            });
        }

        assert_eq!(ring.len(), 3);
        let ticks: Vec<u64> = ring.iter().map(|r| r.tick).collect();
        assert_eq!(ticks, vec![3, 4, 5]);
    }

    #[test]
    fn file_tick_sink_jsonl_roundtrip_and_replay() {
        let temp_file = tempfile::NamedTempFile::new().expect("create temp file");
        let path = temp_file.path().to_path_buf();

        let player_guid = Guid::new(EntityType::Player, 1, 202);
        let mut sim = TickSimulation::new(1, test_bounds());
        sim.rng_seed = 777;
        sim.spawn_entity(player_guid, (1.0, 2.0, 3.0));

        let sink = FileTickSink::create(&path).expect("create file sink");
        sim.set_tick_recorder(Some(Box::new(sink)));

        for seq in 1..=3 {
            sim.queue_client_input(make_move_input(
                player_guid,
                seq,
                1.0 + seq as f32 * 0.2,
                2.0,
                3.0,
            ))
            .expect("enqueue move");
            sim.step(TickSimulation::TICK_DT_SEC);
        }
        // Drop simulation (and FileTickSink) to ensure all buffered data is flushed.
        let expected_hash = compute_simulation_state_hash(&sim);
        drop(sim);

        let loaded = FileTickSink::read_records(&path).expect("read JSONL records");
        assert_eq!(loaded.len(), 3);

        let mut replay_sim = TickSimulation::new(1, test_bounds());
        replay_sim.spawn_entity(player_guid, (1.0, 2.0, 3.0));
        let mut engine = ReplayEngine::new(replay_sim);
        let report = engine
            .replay_window(&loaded)
            .expect("JSONL replay should succeed");

        assert_eq!(report.ticks_replayed, 3);
        assert_eq!(report.final_state_hash, expected_hash);
    }

    #[test]
    fn tampered_tick_triggers_state_hash_mismatch() {
        let player_guid = Guid::new(EntityType::Player, 1, 303);
        let ring = Arc::new(Mutex::new(RollingRingRecorder::new(8)));

        let mut sim = TickSimulation::new(1, test_bounds());
        sim.set_tick_recorder(Some(Box::new(ring.clone())));
        sim.spawn_entity(player_guid, (0.0, 0.0, 0.0));
        sim.step(TickSimulation::TICK_DT_SEC);
        sim.step(TickSimulation::TICK_DT_SEC);

        let mut records = ring.lock().expect("ring lock").to_vec();
        records[1].state_hash ^= 0x1;

        let mut replay_sim = TickSimulation::new(1, test_bounds());
        replay_sim.spawn_entity(player_guid, (0.0, 0.0, 0.0));
        let mut engine = ReplayEngine::new(replay_sim);

        let err = engine
            .replay_window(&records)
            .expect_err("tampered hash must fail");
        assert!(matches!(
            err,
            ReplayError::StateHashMismatch { tick: 2, .. }
        ));
    }

    #[test]
    fn fnv1a_state_hash_is_order_independent_and_canonical() {
        let g1 = Guid::new(EntityType::Npc, 1, 10);
        let g2 = Guid::new(EntityType::Npc, 1, 20);

        let mut sim_a = TickSimulation::new(1, test_bounds());
        sim_a.spawn_entity(g1, (-0.0, 1.0, 2.0));
        sim_a.spawn_entity(g2, (3.0, 4.0, 5.0));

        let mut sim_b = TickSimulation::new(1, test_bounds());
        sim_b.spawn_entity(g2, (3.0, 4.0, 5.0));
        sim_b.spawn_entity(g1, (0.0, 1.0, 2.0));

        assert_eq!(
            compute_simulation_state_hash(&sim_a),
            compute_simulation_state_hash(&sim_b)
        );
    }

    #[test]
    fn boundary_events_roundtrip_and_replay() {
        let caster_guid = Guid::new(EntityType::Player, 1, 404);
        let ring = Arc::new(Mutex::new(RollingRingRecorder::new(8)));

        let mut sim_a = TickSimulation::new(1, test_bounds());
        sim_a.set_tick_recorder(Some(Box::new(ring.clone())));
        sim_a.spawn_entity(caster_guid, (0.0, 0.0, 0.0));
        let mut attrs = AttributeSet::new();
        attrs.add_attribute("health", 50.0, 0.0, 100.0, 0.0);
        if let Some(caster) = sim_a.entity_store.get_mut_by_guid(caster_guid) {
            caster.add_component(attrs);
        }

        sim_a
            .ack_sender
            .try_send(ClientAckPacket {
                session_id: 7,
                observed_tick: 0,
                ack_mask: 0b101,
            })
            .expect("send ack");
        sim_a
            .ability_compensation_sender
            .try_send(AbilityCompensation {
                caster_guid,
                ability_id: 9,
                resource_name: Some("health".to_string()),
                resource_amount: 15.0,
            })
            .expect("send compensation");
        sim_a
            .container_transfer_sender
            .try_send(ContainerTransferNotification {
                tx_id: "tx-1".to_string(),
                src_container_id: 1,
                dst_container_id: 2,
                item_instance_id: "item-99".to_string(),
                success: true,
                error_message: None,
            })
            .expect("send transfer");

        sim_a.step(TickSimulation::TICK_DT_SEC);

        let records = ring.lock().expect("ring lock").to_vec();
        assert_eq!(records[0].boundary_events.len(), 3);

        let mut sim_b = TickSimulation::new(1, test_bounds());
        sim_b.spawn_entity(caster_guid, (0.0, 0.0, 0.0));
        let mut attrs_b = AttributeSet::new();
        attrs_b.add_attribute("health", 50.0, 0.0, 100.0, 0.0);
        if let Some(caster_b) = sim_b.entity_store.get_mut_by_guid(caster_guid) {
            caster_b.add_component(attrs_b);
        }

        let mut engine = ReplayEngine::new(sim_b);
        let report = engine
            .replay_window(&records)
            .expect("boundary event replay should match");
        assert_eq!(
            report.final_state_hash,
            compute_simulation_state_hash(&sim_a)
        );
    }
}
