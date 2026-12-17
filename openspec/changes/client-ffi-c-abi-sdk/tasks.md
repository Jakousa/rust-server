## 1. OpenSpec & Workspace Setup
- [x] 1.1 Scaffold `openspec/changes/client-ffi-c-abi-sdk` and author `proposal.md` (`issue: #274`), `design.md`, `specs/client-ffi/spec.md`, and `tasks.md`.
- [x] 1.2 Add `"crates/client-ffi"` to root `Cargo.toml` `[workspace] members`.

## 2. `mmo-client-ffi` Crate & C Header
- [x] 2.1 Create `crates/client-ffi/Cargo.toml` with `crate-type = ["cdylib", "staticlib", "rlib"]`, `mmo-schema` (`default-features = false`), and workspace lints/edition/rust-version.
- [x] 2.2 Implement `crates/client-ffi/src/lib.rs` with `MmoVec3`, `MmoClientStatus`, `mmo_client_new`, `mmo_client_free`, `mmo_client_process_packet`, `mmo_client_encode_movement`, `mmo_client_entity_count`, `mmo_client_get_entity_position`, and comprehensive unit tests (>= 85% coverage).
- [x] 2.3 Add `crates/client-ffi/include/mmo_client.h` and `crates/client-ffi/tests/c_header_smoke.c`.

## 3. Architecture Boundaries & Engine Starter Guides
- [x] 3.1 Add `mmo-client-ffi` to forbidden leaf crates in `scripts/check-architecture-boundaries.py`.
- [x] 3.2 Create `sdks/godot/README.md`, `sdks/unity/README.md`, and `sdks/unreal/README.md` noting CEO Escalation Gate 2.

## 4. Verification
- [x] 4.1 Verify `cargo fmt`, `cargo clippy`, `cargo test --package mmo-client-ffi`, C header syntax check, `check-architecture-boundaries.py`, and `openspec validate --all`.
