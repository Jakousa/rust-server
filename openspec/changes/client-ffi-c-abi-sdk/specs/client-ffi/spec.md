## ADDED Requirements

### Requirement: C-ABI Lifecycle and Null-Pointer Safety
`mmo-client-ffi` SHALL expose `mmo_client_new`, `mmo_client_free`, `mmo_client_process_packet`, `mmo_client_encode_movement`, `mmo_client_entity_count`, and `mmo_client_get_entity_position` with `extern "C"` linkage and `#[repr(C)]` types (`MmoVec3`, `MmoClientStatus`), and SHALL handle null pointers without undefined behavior.

#### Scenario: Creating and freeing a client handle
- **WHEN** a host calls `mmo_client_new()`
- **THEN** a non-null `*mut MmoClient` handle is returned with `mmo_client_entity_count` equal to `0`
- **AND** calling `mmo_client_free(NULL)` is a safe no-op

#### Scenario: Null pointer passed to FFI functions
- **WHEN** a host passes `NULL` for `client`, `data`, `out_buf`, `out_len`, or `out_pos`
- **THEN** the function returns `MmoClientStatus::ErrNullPointer` (or `0` for `mmo_client_entity_count`) without dereferencing the null pointer

### Requirement: Wire Packet Decoding and Entity State Tracking
`mmo_client_process_packet` SHALL decode `0x4D4D` framed `ClientPacket` payloads via `mmo-schema` and update tracked entity positions for `EntityState`, `EntityDeltaBatch`, `EntityDespawn`, and `MovementCorrection` packets.

#### Scenario: Processing EntityState and EntityDespawn packets
- **WHEN** `mmo_client_process_packet` receives an encoded `EntityStatePacket` for entity `42` at `(1.0, 2.0, 3.0)`
- **THEN** it returns `MmoClientStatus::Ok`, `mmo_client_entity_count` is `1`, and `mmo_client_get_entity_position` returns `(1.0, 2.0, 3.0)`
- **AND** when an `EntityDespawnPacket` for entity `42` is processed, `mmo_client_entity_count` returns to `0`

#### Scenario: Processing malformed packet bytes
- **WHEN** `mmo_client_process_packet` receives invalid or truncated `0x4D4D` bytes
- **THEN** it returns `MmoClientStatus::ErrInvalidPacket`

### Requirement: Movement Packet Encoding
`mmo_client_encode_movement` SHALL serialize a `ClientPacket::Movement` frame into a caller-provided buffer and report the encoded byte length.

#### Scenario: Encoding movement into sufficient and insufficient buffers
- **WHEN** `mmo_client_encode_movement` is called with `out_cap` smaller than the encoded frame
- **THEN** it writes the required byte length to `*out_len` and returns `MmoClientStatus::ErrBufferTooSmall`
- **AND** when called with sufficient `out_cap`, it writes the valid `0x4D4D` frame and returns `MmoClientStatus::Ok`

### Requirement: Leaf Crate Isolation
`mmo-client-ffi` SHALL remain a strict leaf crate depending only on `mmo-schema` (`default-features = false`), and `scripts/check-architecture-boundaries.py` SHALL forbid core, gameplay, and plugin crates from depending on `mmo-client-ffi`.

#### Scenario: Architecture boundary check passes
- **WHEN** `python3 scripts/check-architecture-boundaries.py` runs
- **THEN** no core, gameplay, or plugin crate depends on `mmo-client-ffi`
