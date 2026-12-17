# Unreal Engine SDK Starter Guide (`mmo-client-ffi`)

> **Status:** Starter C-ABI binding guide (Epic #274 Foundation).
> **CEO Escalation Gate 2:** Full first-priority Unreal Engine Plugin (`UCLASS` / `USubsystem` / `FSocket` integration) investment is gated on **CEO Escalation Gate 2** (engine SDK prioritization after C-ABI foundation validation).

## Overview
Unreal Engine 5 C++ modules can link `mmo-client-ffi` (`crates/client-ffi/`) as a ThirdParty static or dynamic library to decode `0x4D4D` server packets and encode `ClientPacket::Movement` frames.

## Build the Native Library
```bash
cargo build --release --package mmo-client-ffi
```
Outputs in `target/release/`:
- Static library: `libmmo_client_ffi.a` (Linux/macOS) or `mmo_client_ffi.lib` (Windows)
- Dynamic library: `libmmo_client_ffi.so` / `libmmo_client_ffi.dylib` / `mmo_client_ffi.dll`

## Unreal `Build.cs` Integration
1. Copy [`crates/client-ffi/include/mmo_client.h`](../../crates/client-ffi/include/mmo_client.h) and the compiled library into `Source/ThirdParty/MmoClientFfi/`.
2. Register `PublicIncludePaths` and `PublicAdditionalLibraries` (plus `RuntimeDependencies` if using the shared library) in your `.Build.cs`.
3. Include `"mmo_client.h"` in a `UGameInstanceSubsystem` or `AActor` component:
   - Initialize with `mmo_client_new()` and release in `Deinitialize()` with `mmo_client_free()`.
   - Feed received socket bytes into `mmo_client_process_packet()`.
   - Query replicated positions with `mmo_client_get_entity_position()` and encode movement via `mmo_client_encode_movement()`.
