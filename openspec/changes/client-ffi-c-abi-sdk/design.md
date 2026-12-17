# Design: Client FFI C-ABI SDK Foundation

## Architecture
`mmo-client-ffi` is a strict leaf crate in the Cargo workspace (`crates/client-ffi/`), parallel to `crates/client-wasm/`:

```
  [ Godot / Unity / Unreal / C Host ]
                  │  C-ABI (mmo_client.h)
                  ▼
        [ mmo-client-ffi ]  (cdylib, staticlib, rlib)
                  │  normal dependency (default-features = false)
                  ▼
           [ mmo-schema ]   (0x4D4D wire codecs & delta_flags)
```

- **Zero Codec Duplication**: All packet framing, decoding, and movement serialization delegate directly to `mmo_schema::client::ClientPacket`.
- **Zero Server Pollution**: `scripts/check-architecture-boundaries.py` forbids any core, gameplay, or plugin crate from depending on `mmo-client-ffi`.
- **Memory & Pointer Safety**:
  - `mmo_client_new` allocates `Box<MmoClient>` via `Box::into_raw`.
  - `mmo_client_free` reclaims `Box::from_raw` and is a no-op on `NULL`.
  - All `extern "C"` functions validate pointer arguments (`client`, `data`, `out_buf`, `out_len`, `out_pos`) before dereferencing, returning `MmoClientStatus::ErrNullPointer` on invalid pointers.
  - `mmo_client_encode_movement` writes the required byte length to `*out_len` even when `out_cap` is too small (`MmoClientStatus::ErrBufferTooSmall`), enabling standard two-call or pre-allocated buffer patterns in C/C#/C++.

## C-ABI Surface
- Types:
  - `MmoClient` (opaque struct)
  - `MmoVec3 { float x; float y; float z; }` (`#[repr(C)]`)
  - `MmoClientStatus` (`#[repr(C)]` enum: `Ok = 0`, `ErrNullPointer = 1`, `ErrInvalidPacket = 2`, `ErrBufferTooSmall = 3`, `ErrEntityNotFound = 4`)
- Functions:
  - `mmo_client_new() -> *mut MmoClient`
  - `mmo_client_free(client: *mut MmoClient)`
  - `mmo_client_process_packet(client: *mut MmoClient, data: *const u8, len: usize) -> MmoClientStatus`
  - `mmo_client_encode_movement(entity_id: u64, x: f32, y: f32, z: f32, yaw: f32, sequence: u32, out_buf: *mut u8, out_cap: usize, out_len: *mut usize) -> MmoClientStatus`
  - `mmo_client_entity_count(client: *const MmoClient) -> usize`
  - `mmo_client_get_entity_position(client: *const MmoClient, entity_id: u64, out_pos: *mut MmoVec3) -> MmoClientStatus`
