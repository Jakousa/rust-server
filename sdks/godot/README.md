# Godot 4 SDK Starter Guide (`shardspan-client-ffi`)

> **Status:** Starter C-ABI binding guide (Epic #274 Foundation).
> **CEO Escalation Gate 2:** Full first-priority GDExtension plugin development is gated on **CEO Escalation Gate 2** (engine SDK prioritization after C-ABI foundation validation).

## Overview
Godot 4 native extensions (GDExtension C/C++) can link directly against `shardspan-client-ffi` (`crates/client-ffi/`) to decode `0x4D4D` server packets and encode `ClientPacket::Movement` frames without duplicating wire codecs in GDScript.

## Build the Native Library
```bash
cargo build --release --package shardspan-client-ffi
```
Outputs in `target/release/`:
- Linux: `libshardspan_client_ffi.so` / `libshardspan_client_ffi.a`
- macOS: `libshardspan_client_ffi.dylib` / `libshardspan_client_ffi.a`
- Windows: `shardspan_client_ffi.dll` / `shardspan_client_ffi.lib`

## C/C++ GDExtension Integration
1. Include [`crates/client-ffi/include/shardspan_client.h`](../../crates/client-ffi/include/shardspan_client.h).
2. Link `shardspan_client_ffi` in your `SConstruct` / CMake GDExtension build.
3. Manage the client handle lifecycle in your Godot node:
   - `_ready()`: `ShardspanClient *client = shardspan_client_new();`
   - `_process(delta)`: feed incoming `StreamPeerTCP` / `WebSocketPeer` packets to `shardspan_client_process_packet(client, ptr, len)` and query `shardspan_client_get_entity_position(client, id, &pos)`.
   - `_physics_process(delta)`: serialize player movement via `shardspan_client_encode_movement(...)` and send over the socket.
   - `_exit_tree()`: `shardspan_client_free(client);`

## Related Docs
- Wire protocol reference: [`docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md`](../../docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md)
- Godot GDScript transport guide: [`docs/GODOT_CLIENT_INTEGRATION.md`](../../docs/GODOT_CLIENT_INTEGRATION.md)
