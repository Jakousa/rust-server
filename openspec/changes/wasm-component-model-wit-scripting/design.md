# Design: WASM Component Model (WIT) Scripting & Hot-Reload Foundation

## Architecture Overview

### 1. Versioned WIT World (`wit/world.wit`)
The WIT contract is versioned under `package mmo:gameplay@0.1.0;` and strictly adheres to the genre-agnostic engine invariant:

- **`ecs` interface**: Defines `entity-id` (`u64`), `vec3`, `script-error`, and `attribute-value` (`s64 | f64 | bool | string | vec3`) plus entity existence, transform (`get-position` / `set-position`), and generic attribute (`get-attribute` / `set-attribute`) operations.
- **`spatial` interface**: Exposes generalized 3D spatial queries (`query-sphere`, `query-aabb`, `raycast`, `nearest-entity`) backed by `mmo-core::Octree` / `CollisionWorld` without hardcoding game-specific collision rules.
- **`events` interface**: Provides bounded event emission (`dispatch-event`) and structured host logging (`log`) using generic `u32` topic IDs and byte payloads.
- **`plugin` interface**: Defines guest-exported lifecycle hooks (`on-init`, `on-tick`, `on-event`, `on-shutdown`).
- **`gameplay-plugin` world**: Imports `ecs`, `spatial`, and `events`, and exports `plugin`.

### 2. Versioned Hot-Reload Registry (`crates/gameplay/src/scripting/hot_reload.rs`)
To support safe, zero-downtime script updates with instant rollback and bounded execution:

- **`ScriptModuleVersion`**: Immutable snapshot containing `module_id: String`, monotonic `version: u64`, `wasm_bytes: Arc<[u8]>`, and `fuel_budget: u64`.
- **`HotReloadError`**: Typed error enum covering `EmptyModuleId`, `EmptyModuleBytes`, `InvalidFuelBudget`, `ModuleNotFound`, `NoPreviousVersion`, `CompilationFailed`, and `LockPoisoned`.
- **`HotReloadRegistry`**: Thread-safe (`RwLock<HashMap<String, ModuleVersionSlot>>`) registry with configurable `[min_fuel, max_fuel]` bounds:
  - **Fuel-Budget Validation**: Rejects `fuel_budget == 0` or budgets outside `[min_fuel, max_fuel]` before mutating any slot state.
  - **Atomic Version Swap**: `swap` (and `swap_with_engine` for staged `WasmScriptEngine` compilation) validates inputs, increments the per-module monotonic version, moves the current `active` version into `previous`, and promotes the new version to `active`.
  - **Rollback**: `rollback(module_id)` atomically restores `previous` as `active` and clears `previous` (returning `HotReloadError::NoPreviousVersion` if no prior version is available).

## Architectural Invariants
- **Genre-Agnostic Core**: `wit/world.wit` and `HotReloadRegistry` use only generalized entity IDs, 3D math types, generic attributes, and opaque event payloads.
- **Leaf Crate Isolation**: All WASM host/component runtime logic remains in `crates/gameplay/src/scripting/` and never leaks into `mmo-client-wasm` or `web/`.
- **Fuel Metering**: Every registered `ScriptModuleVersion` carries a validated `fuel_budget` to prevent unbounded guest execution.
