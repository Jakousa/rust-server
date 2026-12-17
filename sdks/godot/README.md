# Godot 4 SDK Starter Guide (`mmo-client-ffi`)

> **Status:** Starter C-ABI binding guide (Epic #274 Foundation).
> **CEO Escalation Gate 2:** Full first-priority GDExtension plugin development is gated on **CEO Escalation Gate 2** (engine SDK prioritization after C-ABI foundation validation).

## Overview
Godot 4 native extensions (GDExtension C/C++) can link directly against `mmo-client-ffi` (`crates/client-ffi/`) to decode `0x4D4D` server packets and encode `ClientPacket::Movement` frames without duplicating wire codecs in GDScript.

## Build the Native Library
```bash
cargo build --release --package mmo-client-ffi
```
Outputs in `target/release/`:
- Linux: `libmmo_client_ffi.so` / `libmmo_client_ffi.a`
- macOS: `libmmo_client_ffi.dylib` / `libmmo_client_ffi.a`
- Windows: `mmo_client_ffi.dll` / `mmo_client_ffi.lib`

## C/C++ GDExtension Integration
1. Include [`crates/client-ffi/include/mmo_client.h`](../../crates/client-ffi/include/mmo_client.h).
2. Link `mmo_client_ffi` in your `SConstruct` / CMake GDExtension build.
3. Manage the client handle lifecycle in your Godot node:
   - `_ready()`: `MmoClient *client = mmo_client_new();`
   - `_process(delta)`: feed incoming `StreamPeerTCP` / `WebSocketPeer` packets to `mmo_client_process_packet(client, ptr, len)` and query `mmo_client_get_entity_position(client, id, &pos)`.
   - `_physics_process(delta)`: serialize player movement via `mmo_client_encode_movement(...)` and send over the socket.
   - `_exit_tree()`: `mmo_client_free(client);`

## Related Docs
- Wire protocol reference: [`docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md`](../../docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md)
- Godot GDScript transport guide: [`docs/GODOT_CLIENT_INTEGRATION.md`](../../docs/GODOT_CLIENT_INTEGRATION.md)
