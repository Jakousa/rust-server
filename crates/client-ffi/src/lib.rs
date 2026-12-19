//! C-ABI FFI client SDK for Shardspan.
//!
//! Exposes a minimal, null-safe `extern "C"` interface backed by `shardspan-schema`
//! so native game engines (Godot, Unity, Unreal, C/C++) can decode `0x4D4D`
//! server packets and encode movement frames without duplicating wire codecs.

use std::collections::HashMap;
use std::slice;

use shardspan_schema::client::{delta_flags, ClientPacket, MovementPacket, Vec3};

/// 3D position vector with C-compatible layout.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct ShardspanVec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Status codes returned by `shardspan-client-ffi` C-ABI functions.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ShardspanClientStatus {
    /// Operation completed successfully.
    Ok = 0,
    /// A required pointer argument was `NULL`.
    ErrNullPointer = 1,
    /// The input packet bytes failed `0x4D4D` framing or codec validation.
    ErrInvalidPacket = 2,
    /// The caller-provided output buffer was smaller than `*out_len`.
    ErrBufferTooSmall = 3,
    /// The requested entity ID is not currently tracked by this client.
    ErrEntityNotFound = 4,
}

/// Opaque client state handle tracking replicated entity positions.
#[derive(Debug, Default)]
pub struct ShardspanClient {
    entities: HashMap<u64, ShardspanVec3>,
    latest_server_tick: u64,
    received_packets: u64,
}

impl ShardspanClient {
    fn apply_packet(&mut self, packet: ClientPacket) {
        self.received_packets += 1;
        match packet {
            ClientPacket::EntityState(pkt) => {
                self.entities.insert(
                    pkt.entity_id,
                    ShardspanVec3 {
                        x: pkt.position.x,
                        y: pkt.position.y,
                        z: pkt.position.z,
                    },
                );
            }
            ClientPacket::EntityDespawn(pkt) => {
                self.entities.remove(&pkt.entity_id);
            }
            ClientPacket::EntityDeltaBatch(batch) => {
                self.latest_server_tick = batch.server_tick;
                for despawn_id in batch.despawns {
                    self.entities.remove(&despawn_id);
                }
                for delta in batch.deltas {
                    let pos = self
                        .entities
                        .entry(delta.entity_id)
                        .or_insert(ShardspanVec3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        });
                    if delta.field_mask & delta_flags::MASK_KEYFRAME != 0 {
                        pos.x = delta.position.0;
                        pos.y = delta.position.1;
                        pos.z = delta.position.2;
                    } else {
                        if delta.field_mask & delta_flags::MASK_DELTA_POS_X != 0 {
                            pos.x += delta.position.0;
                        }
                        if delta.field_mask & delta_flags::MASK_DELTA_POS_Y != 0 {
                            pos.y += delta.position.1;
                        }
                        if delta.field_mask & delta_flags::MASK_DELTA_POS_Z != 0 {
                            pos.z += delta.position.2;
                        }
                    }
                }
            }
            ClientPacket::MovementCorrection(corr) => {
                self.entities.insert(
                    corr.entity_id,
                    ShardspanVec3 {
                        x: corr.corrected_position.x,
                        y: corr.corrected_position.y,
                        z: corr.corrected_position.z,
                    },
                );
            }
            _ => {}
        }
    }
}

/// Allocates and returns a new opaque `ShardspanClient` handle.
///
/// The caller owns the returned pointer and must release it with [`shardspan_client_free`].
#[no_mangle]
pub extern "C" fn shardspan_client_new() -> *mut ShardspanClient {
    Box::into_raw(Box::new(ShardspanClient::default()))
}

/// Frees a `ShardspanClient` handle previously returned by [`shardspan_client_new`].
///
/// Passing `NULL` is a safe no-op.
///
/// # Safety
/// `client` must be either `NULL` or a valid pointer returned by [`shardspan_client_new`]
/// that has not already been freed.
#[no_mangle]
pub unsafe extern "C" fn shardspan_client_free(client: *mut ShardspanClient) {
    if !client.is_null() {
        drop(unsafe { Box::from_raw(client) });
    }
}

/// Decodes a single `0x4D4D` framed `ClientPacket` and updates client state.
///
/// # Safety
/// - `client` must be a valid non-null pointer to an `ShardspanClient`.
/// - `data` must point to at least `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn shardspan_client_process_packet(
    client: *mut ShardspanClient,
    data: *const u8,
    len: usize,
) -> ShardspanClientStatus {
    if client.is_null() || data.is_null() {
        return ShardspanClientStatus::ErrNullPointer;
    }

    let bytes = unsafe { slice::from_raw_parts(data, len) };
    let Ok(packet) = ClientPacket::decode(bytes) else {
        return ShardspanClientStatus::ErrInvalidPacket;
    };

    let client_ref = unsafe { &mut *client };
    client_ref.apply_packet(packet);
    ShardspanClientStatus::Ok
}

/// Encodes a `ClientPacket::Movement` frame into `out_buf`.
///
/// Always writes the required byte count into `*out_len` when `out_len` is non-null.
/// Returns [`ShardspanClientStatus::ErrBufferTooSmall`] if `out_cap < *out_len`.
///
/// # Safety
/// - `out_buf` must be writable for `out_cap` bytes (or non-null when querying).
/// - `out_len` must be a valid non-null pointer to a `usize`.
#[no_mangle]
pub unsafe extern "C" fn shardspan_client_encode_movement(
    entity_id: u64,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    sequence: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> ShardspanClientStatus {
    if out_buf.is_null() || out_len.is_null() {
        return ShardspanClientStatus::ErrNullPointer;
    }

    let pkt = ClientPacket::Movement(MovementPacket {
        entity_id,
        position: Vec3 { x, y, z },
        velocity: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        yaw,
        pitch: 0.0,
        timestamp: 0,
        sequence,
    });
    let encoded = pkt.encode();

    unsafe {
        *out_len = encoded.len();
    }

    if out_cap < encoded.len() {
        return ShardspanClientStatus::ErrBufferTooSmall;
    }

    let dst = unsafe { slice::from_raw_parts_mut(out_buf, out_cap) };
    dst[..encoded.len()].copy_from_slice(&encoded);
    ShardspanClientStatus::Ok
}

/// Returns the number of tracked entities, or `0` if `client` is `NULL`.
///
/// # Safety
/// `client` must be either `NULL` or a valid pointer to an `ShardspanClient`.
#[no_mangle]
pub unsafe extern "C" fn shardspan_client_entity_count(client: *const ShardspanClient) -> usize {
    if client.is_null() {
        return 0;
    }
    unsafe { &*client }.entities.len()
}

/// Copies the tracked position for `entity_id` into `*out_pos`.
///
/// # Safety
/// - `client` must be a valid non-null pointer to an `ShardspanClient`.
/// - `out_pos` must be a valid non-null pointer to an `ShardspanVec3`.
#[no_mangle]
pub unsafe extern "C" fn shardspan_client_get_entity_position(
    client: *const ShardspanClient,
    entity_id: u64,
    out_pos: *mut ShardspanVec3,
) -> ShardspanClientStatus {
    if client.is_null() || out_pos.is_null() {
        return ShardspanClientStatus::ErrNullPointer;
    }

    let client_ref = unsafe { &*client };
    match client_ref.entities.get(&entity_id) {
        Some(&pos) => {
            unsafe {
                *out_pos = pos;
            }
            ShardspanClientStatus::Ok
        }
        None => ShardspanClientStatus::ErrEntityNotFound,
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use shardspan_schema::client::{
        EntityDeltaBatchPacket, EntityDeltaState, EntityDespawnPacket, EntityStatePacket,
        MovementCorrectionPacket, PingPacket,
    };

    use super::*;

    #[test]
    fn lifecycle_and_null_safety() {
        unsafe {
            shardspan_client_free(ptr::null_mut());
            assert_eq!(shardspan_client_entity_count(ptr::null()), 0);
            assert_eq!(
                shardspan_client_process_packet(ptr::null_mut(), [0u8; 4].as_ptr(), 4),
                ShardspanClientStatus::ErrNullPointer
            );

            let client = shardspan_client_new();
            assert!(!client.is_null());
            assert_eq!(shardspan_client_entity_count(client), 0);

            assert_eq!(
                shardspan_client_process_packet(client, ptr::null(), 0),
                ShardspanClientStatus::ErrNullPointer
            );

            let mut pos = ShardspanVec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            };
            assert_eq!(
                shardspan_client_get_entity_position(ptr::null(), 1, &mut pos),
                ShardspanClientStatus::ErrNullPointer
            );
            assert_eq!(
                shardspan_client_get_entity_position(client, 1, ptr::null_mut()),
                ShardspanClientStatus::ErrNullPointer
            );
            assert_eq!(
                shardspan_client_get_entity_position(client, 1, &mut pos),
                ShardspanClientStatus::ErrEntityNotFound
            );

            shardspan_client_free(client);
        }
    }

    #[test]
    fn process_entity_state_correction_and_despawn() {
        let client = shardspan_client_new();
        let state_pkt = ClientPacket::EntityState(EntityStatePacket {
            entity_id: 42,
            position: Vec3 {
                x: 1.5,
                y: 2.5,
                z: -3.5,
            },
            velocity: Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            yaw: 1.0,
            pitch: 0.0,
            health: 100,
            max_health: 100,
            state_flags: 0,
            timestamp: 10,
        })
        .encode();

        unsafe {
            assert_eq!(
                shardspan_client_process_packet(client, state_pkt.as_ptr(), state_pkt.len()),
                ShardspanClientStatus::Ok
            );
            assert_eq!(shardspan_client_entity_count(client), 1);

            let mut pos = ShardspanVec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            };
            assert_eq!(
                shardspan_client_get_entity_position(client, 42, &mut pos),
                ShardspanClientStatus::Ok
            );
            assert_eq!(
                pos,
                ShardspanVec3 {
                    x: 1.5,
                    y: 2.5,
                    z: -3.5
                }
            );

            let corr_pkt = ClientPacket::MovementCorrection(MovementCorrectionPacket {
                entity_id: 42,
                corrected_position: Vec3 {
                    x: 9.0,
                    y: 8.0,
                    z: 7.0,
                },
                corrected_velocity: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                sequence: 5,
                reason: 0,
            })
            .encode();
            assert_eq!(
                shardspan_client_process_packet(client, corr_pkt.as_ptr(), corr_pkt.len()),
                ShardspanClientStatus::Ok
            );
            assert_eq!(
                shardspan_client_get_entity_position(client, 42, &mut pos),
                ShardspanClientStatus::Ok
            );
            assert_eq!(
                pos,
                ShardspanVec3 {
                    x: 9.0,
                    y: 8.0,
                    z: 7.0
                }
            );

            let despawn_pkt =
                ClientPacket::EntityDespawn(EntityDespawnPacket { entity_id: 42 }).encode();
            assert_eq!(
                shardspan_client_process_packet(client, despawn_pkt.as_ptr(), despawn_pkt.len()),
                ShardspanClientStatus::Ok
            );
            assert_eq!(shardspan_client_entity_count(client), 0);
            assert_eq!(
                shardspan_client_get_entity_position(client, 42, &mut pos),
                ShardspanClientStatus::ErrEntityNotFound
            );

            shardspan_client_free(client);
        }
    }

    #[test]
    fn process_delta_batch_keyframe_partial_and_invalid() {
        let client = shardspan_client_new();

        let keyframe_batch = ClientPacket::EntityDeltaBatch(EntityDeltaBatchPacket {
            server_tick: 100,
            baseline_tick: 0,
            despawns: vec![],
            deltas: vec![EntityDeltaState {
                entity_id: 7,
                field_mask: delta_flags::MASK_KEYFRAME,
                position: (10.0, 20.0, 30.0),
                ..Default::default()
            }],
        })
        .encode();

        let partial_batch = ClientPacket::EntityDeltaBatch(EntityDeltaBatchPacket {
            server_tick: 101,
            baseline_tick: 100,
            despawns: vec![999],
            deltas: vec![EntityDeltaState {
                entity_id: 7,
                field_mask: delta_flags::MASK_DELTA_POS_X
                    | delta_flags::MASK_DELTA_POS_Y
                    | delta_flags::MASK_DELTA_POS_Z,
                position: (1.0, -2.0, 0.5),
                ..Default::default()
            }],
        })
        .encode();

        let ping_pkt = ClientPacket::Ping(PingPacket { timestamp: 1234 }).encode();
        let bad_bytes = [0xDEu8, 0xAD, 0xBE, 0xEF];

        unsafe {
            assert_eq!(
                shardspan_client_process_packet(client, bad_bytes.as_ptr(), bad_bytes.len()),
                ShardspanClientStatus::ErrInvalidPacket
            );
            assert_eq!(
                shardspan_client_process_packet(client, ping_pkt.as_ptr(), ping_pkt.len()),
                ShardspanClientStatus::Ok
            );
            assert_eq!(
                shardspan_client_process_packet(
                    client,
                    keyframe_batch.as_ptr(),
                    keyframe_batch.len()
                ),
                ShardspanClientStatus::Ok
            );
            assert_eq!(
                shardspan_client_process_packet(
                    client,
                    partial_batch.as_ptr(),
                    partial_batch.len()
                ),
                ShardspanClientStatus::Ok
            );

            let mut pos = ShardspanVec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            };
            assert_eq!(
                shardspan_client_get_entity_position(client, 7, &mut pos),
                ShardspanClientStatus::Ok
            );
            assert!((pos.x - 11.0).abs() < 0.05);
            assert!((pos.y - 18.0).abs() < 0.05);
            assert!((pos.z - 30.5).abs() < 0.05);

            shardspan_client_free(client);
        }
    }

    #[test]
    fn encode_movement_roundtrip_and_buffer_checks() {
        let mut buf = [0u8; 128];
        let mut out_len: usize = 0;

        unsafe {
            assert_eq!(
                shardspan_client_encode_movement(
                    1,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    1,
                    ptr::null_mut(),
                    128,
                    &mut out_len
                ),
                ShardspanClientStatus::ErrNullPointer
            );
            assert_eq!(
                shardspan_client_encode_movement(
                    1,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    1,
                    buf.as_mut_ptr(),
                    128,
                    ptr::null_mut()
                ),
                ShardspanClientStatus::ErrNullPointer
            );

            assert_eq!(
                shardspan_client_encode_movement(
                    77,
                    1.0,
                    2.0,
                    3.0,
                    0.5,
                    12,
                    buf.as_mut_ptr(),
                    4,
                    &mut out_len
                ),
                ShardspanClientStatus::ErrBufferTooSmall
            );
            assert!(out_len > 4);

            assert_eq!(
                shardspan_client_encode_movement(
                    77,
                    1.0,
                    2.0,
                    3.0,
                    0.5,
                    12,
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut out_len
                ),
                ShardspanClientStatus::Ok
            );
        }

        let decoded = ClientPacket::decode(&buf[..out_len]).expect("valid movement frame");
        match decoded {
            ClientPacket::Movement(m) => {
                assert_eq!(m.entity_id, 77);
                assert_eq!(m.sequence, 12);
                assert_eq!(m.position.x, 1.0);
                assert_eq!(m.position.y, 2.0);
                assert_eq!(m.position.z, 3.0);
                assert_eq!(m.yaw, 0.5);
            }
            other => panic!("expected Movement packet, got {other:?}"),
        }
    }
}
