# Gameplay Plugin Authoring

All game-specific, genre-specific, and design-specific mechanics **must** live in [`crates/gameplay`](https://github.com/Jakousa/shardspan/tree/main/crates/gameplay) (`shardspan-gameplay`) or modular extension crates under `crates/plugins/*` (such as [`crates/plugins/voxel`](https://github.com/Jakousa/shardspan/tree/main/crates/plugins/voxel)) — never in `shardspan-core`, `shardspan-node`, `shardspan-schema`, `shardspan-storage`, `shardspan-gateway`, or `shardspan-director`.

---

## 1. Core Extension Points (`crates/core/src/plugin.rs`)

Implement [`GameplayPlugin`](https://github.com/Jakousa/shardspan/blob/main/crates/core/src/plugin.rs) and register capabilities through `PluginContext`:

- **`ComponentCodecRegistry`**: Dynamic JSON & binary MessagePack serialization for attached ECS components.
- **`EventQueue`**: Deferred type-erased events drained at tick boundaries (prevents borrow conflicts and re-entrancy).
- **`TickSystem`**: Batch per-tick update systems on the 20 Hz authoritative loop.
- **`ModularPacketRouter`**: Opcode-based network packet routing keyed by `module_id: u16`.

> [!IMPORTANT]
> Cross-plugin communication should always use `EventQueue` (`TickContext::events`) or shared generic ECS components rather than direct crate coupling. For example, `VoxelTerrainPlugin` emits `VoxelChangeEvent` without depending on `InventoryPlugin`, and `AsteroidMiningTickSystem` consumes it on the same 20 Hz tick.

---

## 2. `module_id` Allocation

Check existing `module_id` assignments before claiming a new one to avoid collisions:

| `module_id` | Plugin | Location |
| :--- | :--- | :--- |
| `0x02` | `VillagePlugin` | `crates/gameplay` |
| `0x03` | `AsteroidMiningPlugin` | `crates/gameplay` |
| `0x00A0` | `VoxelTerrainPlugin` | `crates/plugins/voxel` |

---

## 3. Packaging & Binary Wiring

1. Place shared or game-mode plugins in `crates/gameplay` (or a dedicated crate under `crates/plugins/<name>` for heavy/optional subsystems).
2. Wire the plugin into the target game node binary (e.g., `shardspan-village-node`, `shardspan-asteroid-node` in `crates/gameplay/src/bin/`).
3. If client visuals or HUD interactions are required, add a matching cartridge in `web/` without adding any server-side dependency on `shardspan-client-wasm`.

---

## 4. Verification & Quality Gates

Before opening a PR, run the workspace quality gates and verify zero genre-specific symbols leaked into core crates:

```bash
./.agents/skills/quality-gates/scripts/check.sh
```

See also the [Cluster Architecture](/docs/architecture) dual-game plugin composition matrix and the <a href="/api/index.html">Rustdoc API Reference</a> for `shardspan_core` and `shardspan_gameplay`.
