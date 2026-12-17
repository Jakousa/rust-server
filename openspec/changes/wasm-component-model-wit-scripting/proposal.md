---
issue: "#279"
---
# Proposal: WASM Component Model (WIT) Scripting & Hot-Reload Foundation (#279)

**Metadata:** `issue: #279`

## Context & Motivation
`crates/gameplay/src/scripting/` currently exposes a custom raw linear-memory host ABI (`host_api.rs`) for `wasmtime` core modules, and `mmo-node` does not yet dynamically load or hot-reload componentized gameplay scripts. Adopting the WebAssembly Component Model (`.wit`) enables studios to author server-side gameplay plugins in Rust, TypeScript, C#, or Lua with safe, typed bindings while preserving deterministic fuel metering and genre-agnostic core boundaries.

## Scope
1. **Versioned WIT World (`wit/world.wit`)**:
   - Define `package mmo:gameplay@0.1.0;` with typed, genre-agnostic interfaces: `ecs`, `spatial`, `events`, and `plugin`, composed into `world gameplay-plugin`.
2. **Versioned Hot-Reload Registry (`crates/gameplay/src/scripting/hot_reload.rs`)**:
   - Introduce `ScriptModuleVersion`, `HotReloadError`, and `HotReloadRegistry` supporting atomic version swaps, rollback to the previous active version, and fuel-budget validation alongside the existing `ScriptHotReloader`.
3. **Module Exports (`crates/gameplay/src/scripting/mod.rs` & `crates/gameplay/src/lib.rs`)**:
   - Export `pub mod hot_reload;` and re-export `HotReloadError`, `HotReloadRegistry`, and `ScriptModuleVersion`.

## Non-Goals
- Replacing the existing linear-memory `WasmRuntime` core-module execution path in this foundation change.
- Wiring filesystem watchers or Admin API hot-reload endpoints into `crates/node/src/runner.rs` (tracked as follow-on tasks under Epic #279).
- Introducing any game-specific mechanics into `mmo-core`, `mmo-node`, `mmo-schema`, `mmo-storage`, `mmo-gateway`, or `mmo-director`.
