---
name: gameplay-plugin-authoring
description: >-
  Author decoupled gameplay plugins, ECS components, typed events, and packet
  handlers without polluting core server crates. Use when adding game mechanics,
  new GameplayPlugin modules, or crates under crates/gameplay or crates/plugins/.
---

# Gameplay Plugin Authoring

All game-specific, genre-specific, and design-specific mechanics MUST live in `crates/gameplay` (`shardspan-gameplay`) or modular extension crates under `crates/plugins/*` — never in `shardspan-core`, `shardspan-node`, `shardspan-schema`, `shardspan-storage`, `shardspan-gateway`, or `shardspan-director`.

## 1. Core Extension Points (`crates/core/src/plugin.rs`)

Implement [`GameplayPlugin`](../../../crates/core/src/plugin.rs) and register capabilities through `PluginContext`:

- **`ComponentCodecRegistry`**: Dynamic JSON & binary MessagePack serialization for attached ECS components.
- **`EventQueue`**: Deferred type-erased events drained at tick boundaries (prevents borrow conflicts and re-entrancy).
- **`TickSystem`**: Batch per-tick update systems on the 20 Hz authoritative loop.
- **`ModularPacketRouter`**: Opcode-based network packet routing keyed by `module_id: u16`.

## 2. `module_id` Allocation

Check existing `module_id` assignments before claiming a new one to avoid collisions:
- `0x02`: `VillagePlugin`
- `0x03`: `AsteroidMiningPlugin`
- `0x00A0`: `VoxelTerrainPlugin` (`crates/plugins/voxel`)

## 3. Packaging & Binary Wiring

1. Place shared or game-mode plugins in `crates/gameplay` (or a dedicated crate under `crates/plugins/<name>` for heavy/optional subsystems).
2. Wire the plugin into the target game node binary (e.g., `shardspan-village-node`, `shardspan-asteroid-node` in `crates/gameplay/src/bin/`).
3. If client visuals or HUD interactions are required, add a matching cartridge in `web/` (`web-and-wasm-dev`) without adding any server-side dependency on `shardspan-client-wasm`.

## 4. Verification

Run [`quality-gates`](../quality-gates/SKILL.md) (`./.agents/skills/quality-gates/scripts/check.sh`) and verify zero genre-specific symbols leaked into core crates.
