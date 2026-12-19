# Unreal Engine SDK Starter Guide (`shardspan-client-ffi`)

> **Status:** Starter C-ABI binding guide (Epic #274 Foundation).
> **CEO Escalation Gate 2:** Full first-priority Unreal Engine Plugin (`UCLASS` / `USubsystem` / `FSocket` integration) investment is gated on **CEO Escalation Gate 2** (engine SDK prioritization after C-ABI foundation validation).

## Overview
Unreal Engine 5 C++ modules can link `shardspan-client-ffi` (`crates/client-ffi/`) as a ThirdParty static or dynamic library to decode `0x4D4D` server packets and encode `ClientPacket::Movement` frames.

## Build the Native Library
```bash
cargo build --release --package shardspan-client-ffi
```
Outputs in `target/release/`:
- Static library: `libshardspan_client_ffi.a` (Linux/macOS) or `shardspan_client_ffi.lib` (Windows)
- Dynamic library: `libshardspan_client_ffi.so` / `libshardspan_client_ffi.dylib` / `shardspan_client_ffi.dll`

## Unreal `Build.cs` Integration
1. Copy [`crates/client-ffi/include/shardspan_client.h`](../../crates/client-ffi/include/shardspan_client.h) and the compiled library into `Source/ThirdParty/ShardspanClientFfi/`.
2. Register `PublicIncludePaths` and `PublicAdditionalLibraries` (plus `RuntimeDependencies` if using the shared library) in your `.Build.cs`.
3. Include `"shardspan_client.h"` in a `UGameInstanceSubsystem` or `AActor` component:
   - Initialize with `shardspan_client_new()` and release in `Deinitialize()` with `shardspan_client_free()`.
   - Feed received socket bytes into `shardspan_client_process_packet()`.
   - Query replicated positions with `shardspan_client_get_entity_position()` and encode movement via `shardspan_client_encode_movement()`.
