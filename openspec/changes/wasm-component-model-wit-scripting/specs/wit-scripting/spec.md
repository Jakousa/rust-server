## ADDED Requirements

### Requirement: Versioned WIT Gameplay World
The repository SHALL define `wit/world.wit` under `package mmo:gameplay@0.1.0;` with `ecs`, `spatial`, `events`, and `plugin` interfaces and a `gameplay-plugin` world that imports `ecs`, `spatial`, and `events` and exports `plugin`.

#### Scenario: Genre-agnostic WIT contract structure
- **WHEN** `wit/world.wit` is inspected
- **THEN** it declares `package mmo:gameplay@0.1.0;`
- **AND** it defines `interface ecs`, `interface spatial`, `interface events`, `interface plugin`, and `world gameplay-plugin` using generic entity IDs, 3D vectors, attributes, and opaque event payloads

### Requirement: Versioned Hot-Reload Registry and Atomic Swap
`crates/gameplay/src/scripting/hot_reload.rs` SHALL provide `ScriptModuleVersion` and `HotReloadRegistry` supporting atomic version swaps that increment the monotonic module version and retain the prior active version for rollback.

#### Scenario: Atomic swap from version 1 to version 2
- **WHEN** `HotReloadRegistry::swap` is called for `"combat"` with valid bytes and fuel budget twice
- **THEN** the first swap returns `ScriptModuleVersion` with `version == 1` and `previous_version("combat")` is `None`
- **AND** the second swap returns `ScriptModuleVersion` with `version == 2` and `previous_version("combat")` holds `version == 1`

### Requirement: Rollback to Previous Script Version
`HotReloadRegistry::rollback` SHALL atomically restore the previous `ScriptModuleVersion` as active when one exists, and SHALL return `HotReloadError::NoPreviousVersion` or `HotReloadError::ModuleNotFound` otherwise.

#### Scenario: Rolling back an updated module
- **WHEN** `"combat"` has active version `2` and previous version `1`, and `rollback("combat")` is called
- **THEN** `rollback("combat")` returns `Ok(v1)` and `active_version("combat")` becomes `v1`
- **AND** a subsequent `rollback("combat")` without another swap returns `Err(HotReloadError::NoPreviousVersion("combat"))`

### Requirement: Fuel-Budget Validation on Hot-Reload
`HotReloadRegistry` SHALL validate `fuel_budget` against configured `[min_fuel, max_fuel]` bounds on every swap and SHALL reject invalid budgets with `HotReloadError::InvalidFuelBudget` without modifying the active module version.

#### Scenario: Rejecting zero or out-of-range fuel budget
- **WHEN** `HotReloadRegistry::swap` is called with `fuel_budget == 0` or `fuel_budget > max_fuel`
- **THEN** it returns `Err(HotReloadError::InvalidFuelBudget { .. })`
- **AND** any previously active `ScriptModuleVersion` for that module remains unchanged
