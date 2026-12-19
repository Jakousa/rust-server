# Genre Blueprints: Mapping Four MMO Archetypes to Core Primitives

The **Distributed Rust MMO Server Platform** separates distributed systems infrastructure from game design. Core crates (`shardspan-core`, `shardspan-node`, `shardspan-gateway`, `shardspan-storage`, `shardspan-director`, `shardspan-schema`) provide unopinionated mathematical, spatial, and transactional substrates, while [`GameplayPlugin`](../../crates/core/src/plugin.rs) modules and extension crates under `crates/plugins/*` define the game.

This guide maps **four distinct MMO genres**—two already shipping as playable reference binaries in this repository, and two ready-to-build blueprints—directly onto the engine's primitives.

---

## Architectural Mapping Overview

| Engine Layer | Responsibility | Key Primitives |
| :--- | :--- | :--- |
| **`shardspan-core`** | Genre-agnostic world & ECS substrate | 64-bit generational `GUID`, dynamic `ComponentStore`, Sparse 3D `Octree`, `CollisionWorld`, `TimedAction`, `AttributeRegistry` / `AttributeSet`, `GameplayPlugin` |
| **`shardspan-node`** | Authoritative 20 Hz simulation | `TickSimulation`, `MotionMode` (`DiscreteGround` / `Newtonian6DoF`), AoI & `ObserverConfig` delta compression, `execute_batch_entity_migration`, `ability_dispatcher`, `WriteBehindSnapshotter` |
| **`shardspan-gateway`** | Multi-transport edge ingress | HTTP/3 WebTransport (`:4433/udp`), `/cert-hash`, `:8443/tcp` WSS fallback, QUIC UDP, `:8080/tcp` framed TCP, lock-free `DashMap` session router, `social.rs` |
| **`shardspan-storage`** | ACID & write-behind persistence | PostgreSQL & SQLite dual-engine repositories, `EscrowCoordinator`, `transaction_coord`, `container_repo`, `world_repo`, `marketplace` |
| **`GameplayPlugin` & `crates/plugins/*`** | Genre-specific mechanics & binaries | `module_id` packet routing, typed ECS events, `InventoryPlugin` (`0x01`), `VillagePlugin` (`0x02`), `AsteroidMiningPlugin` (`0x03`), `VoxelTerrainPlugin` (`0x00A0`), `CombatPlugin`, `TradePlugin`, Wasmtime scripting |

---

## Blueprint 1: Fantasy / Medieval MMORPG (Reference: `shardspan-village-node`)

**Shipped Reference**: [`crates/gameplay/src/bin/mmo_village_node.rs`](../../crates/gameplay/src/bin/mmo_village_node.rs) (`?game=village` in `web/`, `k8s/overlays/game-village/`)

A grounded 2D/3D persistent RPG with patrolling NPCs, artisan barter, quests, guilds, parties, and atomic player-to-player trading.

### Primitive Mapping

- **`shardspan-core`**:
  - `Entity` & `ComponentStore` hold character stats (`AttributeSet` for health, stamina, gold) and `TimedAction` state machines for cast bars, crafting, or gathering with movement/damage interruption triggers.
  - `CollisionWorld` enforces static village geometry (e.g., plaza colliders) and Line-of-Sight checks.
  - `Octree` partitions open-world zones and town hubs.
- **`shardspan-node`**:
  - `MotionMode::DiscreteGround` validates 2D XZ ground movement and yaw at 20 Hz (`crates/node/src/kinematics.rs`).
  - `ability_dispatcher.rs` handles cross-partition spell/ability targeting against boundary ghosts with $1.2\times$ kinematic range re-validation.
- **`shardspan-gateway`**:
  - Routes `0x4D4D` frames over WebTransport (`:4433/udp`) or WSS fallback (`:8443/tcp`) to the browser Three.js client (`web/`), while `crates/gateway/src/social.rs` fans out whispers, party sync, and local/global chat.
- **`shardspan-storage`**:
  - `WriteBehindSnapshotter` persists player positions, attributes, and inventories asynchronously.
  - `transaction_coord.rs` and `escrow_coord.rs` guarantee deadlock-free atomic item/gold swaps.
- **`GameplayPlugin` Composition**:
  - `VillagePlugin` (`module_id = 0x02`, [`crates/gameplay/src/village.rs`](../../crates/gameplay/src/village.rs)) for NPC barter (*Blacksmith Ilmari*, *Herbalist Aino*, *Elder Väinö*).
  - Shared `InventoryPlugin` (`0x01`) & `TradePlugin` ([`crates/gameplay/src/trade.rs`](../../crates/gameplay/src/trade.rs)).
  - `NpcMovementPlugin`, `ai_brain.rs`, `quest.rs`, `party.rs`, `guild.rs`, `combat.rs`, `loot.rs`, and `navmesh.rs` / `navigation.rs` for autonomous NPCs and dungeon encounters.

---

## Blueprint 2: 6DoF Space Sim (Reference: `shardspan-asteroid-node`)

**Shipped Reference**: [`crates/gameplay/src/bin/mmo_asteroid_node.rs`](../../crates/gameplay/src/bin/mmo_asteroid_node.rs) (`?game=asteroid` in `web/`, `k8s/overlays/game-asteroid/`)

A zero-G 3D space mining and PvP dogfight MMO featuring destructible volumetric asteroids, cargo-loot ship visuals, orbital safe zones, and station vault banking.

### Primitive Mapping

- **`shardspan-core`**:
  - `Octree` natively partitions 3D XYZ space (not just 2D XZ planes), allowing vertical stacking of asteroid belts, orbital stations, and deep-space sectors.
  - `Entity::state_flags` (`bits 16..23`) encodes real-time ship cargo/loot-shininess state for zero-overhead visual replication.
- **`shardspan-node`**:
  - `MotionMode::Newtonian6DoF` enforces zero-G 3D thruster kinematics, pitch/yaw/roll, and velocity caps at 20 Hz (`crates/node/src/kinematics.rs`).
  - `execute_batch_entity_migration` transfers ships seamlessly across 3D sector boundaries without dropping WebTransport or WSS sessions.
- **`shardspan-gateway`**:
  - Streams both high-frequency ship kinematics and `0x00A0` voxel chunk deltas through decoupled datagram and stream egress sinks.
- **`shardspan-storage`**:
  - Persists permanent `StationVaultComponent` cargo banks alongside player ship state and cross-pilot `TradePlugin` exchanges.
- **`GameplayPlugin` Composition**:
  - `AsteroidMiningPlugin` (`module_id = 0x03`, [`crates/gameplay/src/asteroid.rs`](../../crates/gameplay/src/asteroid.rs)) for Home Orbital Station safe-ring (`15m` radius), mining beams, and PvP laser combat with full-loot cargo drops.
  - `VoxelTerrainPlugin` (`VOXEL_MODULE_ID = 0x00A0`, [`crates/plugins/voxel/`](../../crates/plugins/voxel/)) for destructible `16×16×16` palette-compressed voxel asteroids (Titanium, Solar Gold, Void Crystal veins).
  - Shared `InventoryPlugin` (`0x01`), `TradePlugin`, and `CombatPlugin`.

---

## Blueprint 3: Voxel Survival Sandbox

A persistent, player-modifiable open world with base building, resource harvesting, territorial storage chests, and custom server mods.

### Primitive Mapping

- **`shardspan-core`**:
  - Generalized 3D AABB `CollisionWorld` (`crates/core/src/collision.rs`) integrates voxel chunk colliders with entity capsules.
  - `TimedAction` (`crates/core/src/action.rs`) models harvesting, smelting, and blueprint construction with interrupt-on-damage/move.
  - `AttributeRegistry` (`crates/core/src/attribute.rs`) defines survival vitals (hunger, hydration, temperature, radiation) with passive decay/regen curves.
- **`shardspan-node`**:
  - `MotionMode::DiscreteGround` (with climbing/swimming `TimedAction` states) + AoI chunk interest management in `crates/node/src/aoi.rs` so clients only receive nearby `16³` voxel chunks.
- **`shardspan-gateway`**:
  - Uses stream sinks for reliable RLE-compressed voxel chunk transfers (`crates/plugins/voxel/src/codec.rs`) and datagrams for player movement.
- **`shardspan-storage`**:
  - `world_repo.rs` (`crates/storage/src/world_repo.rs`) persists modified terrain chunks.
  - `container_repo.rs` + `transaction_coord.rs` handle 2PC chest/workbench transfers so concurrent players looting the same container cannot duplicate items.
- **`GameplayPlugin` Composition**:
  - `VoxelTerrainPlugin` (`0x00A0`, `crates/plugins/voxel/`) for CSG terrain carving/building (`modify.rs`, `mesh.rs`, `persistence.rs`).
  - `InventoryPlugin` (`0x01`), `CombatPlugin`, `loot.rs`, `spawner.rs` for wildlife/resource nodes.
  - Fuel-metered Wasmtime scripting (`crates/gameplay/src/scripting/`) for hot-reloadable community server mods and custom crafting recipes.

---

## Blueprint 4: High-Density Social Metaverse

A browser-first virtual world for concerts, conferences, persistent plazas, and creator-owned storefronts with high-density crowd scaling.

### Primitive Mapping

- **`shardspan-core`**:
  - `Octree` dynamically splits hot-spot plazas when crowd density spikes, isolating simulation load across `shardspan-node` replicas.
  - `PropertyMap` (`crates/core/src/property.rs`) carries arbitrary avatar cosmetics, room metadata, and interactive prop states without core schema changes.
- **`shardspan-node`**:
  - `ObserverConfig` delta compression (`enable_delta_compression = true`, `crates/node/src/aoi.rs`) reduces bandwidth egress by **88.05%** in 1,000-entity clusters, keeping 20 Hz ticks within the `50 ms` frame budget.
  - `crates/director/src/instance.rs` and `crates/node/src/instance.rs` support instanced private rooms alongside seamless open-world districts.
- **`shardspan-gateway`**:
  - Zero-install browser onboarding: `crates/client-wasm` + `web/` connects immediately over HTTP/3 WebTransport (`:4433/udp`) or automatic `:8443/tcp` WSS fallback behind corporate proxies.
  - `crates/gateway/src/social.rs` powers spatial/global chat, whispers, and party/group synchronization.
- **`shardspan-storage`**:
  - `crates/storage/src/social.rs` persists friend graphs and social state; `crates/storage/src/marketplace.rs` and `escrow_coord.rs` power creator-economy storefronts and virtual goods auctions.
- **`GameplayPlugin` Composition**:
  - Minimal `GameplayPlugin` implementing a custom `module_id` for emotes, stage broadcasts, and room permissions, paired with shared `InventoryPlugin` (`0x01`), `TradePlugin`, and sandboxed Wasmtime UGC scripts for interactive mini-games.
