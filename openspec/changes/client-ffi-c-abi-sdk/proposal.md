---
issue: "#274"
---
# Proposal: Client FFI C-ABI SDK Foundation (#274)

**Metadata:** `issue: #274`

## Context & Motivation
The engine already provides a genre-agnostic `0x4D4D` binary wire protocol in `mmo-schema` (`crates/schema`) and a browser-targeted WebAssembly adapter in `mmo-client-wasm` (`crates/client-wasm`). Native game engines (Godot 4, Unity, Unreal Engine) cannot consume `wasm-bindgen` directly and currently lack a stable, zero-duplication C-ABI shared/static library for decoding server packets and encoding client movement.

## Scope
1. **Leaf Crate `mmo-client-ffi` (`crates/client-ffi/`)**:
   - Build a `cdylib`, `staticlib`, and `rlib` leaf crate depending strictly on `mmo-schema` (`default-features = false`).
   - Export an opaque `MmoClient` handle and null-safe `extern "C"` C-ABI functions (`mmo_client_new`, `mmo_client_free`, `mmo_client_process_packet`, `mmo_client_encode_movement`, `mmo_client_entity_count`, `mmo_client_get_entity_position`) with `#[repr(C)]` types (`MmoVec3`, `MmoClientStatus`).
   - Ship `crates/client-ffi/include/mmo_client.h` and a C header smoke test (`crates/client-ffi/tests/c_header_smoke.c`).
2. **Architecture Boundary Enforcement (`scripts/check-architecture-boundaries.py`)**:
   - Register `mmo-client-ffi` in the forbidden leaf crates set so core server crates, `mmo-gameplay`, and `mmo-plugin-*` can never depend on it.
3. **Engine SDK Starter Guides (`sdks/`)**:
   - Add `sdks/godot/README.md`, `sdks/unity/README.md`, and `sdks/unreal/README.md` documenting how to bind `mmo_client_ffi` and noting **CEO Escalation Gate 2** for prioritizing full engine-native SDK investment.

## Non-Goals
- Transport/socket I/O inside `mmo-client-ffi` (host engines own TCP/WebSocket/QUIC sockets).
- Genre-specific gameplay logic in `mmo-client-ffi` or `mmo-schema`.
- Full Godot GDExtension, Unity C# package, or Unreal Engine plugin implementations (deferred to CEO Escalation Gate 2).
