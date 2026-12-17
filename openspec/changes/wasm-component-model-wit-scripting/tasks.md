# Tasks: WASM Component Model (WIT) Scripting & Hot-Reload (#279)

## Phase 1: Foundation (Current PR)
- [x] Scaffold OpenSpec change `wasm-component-model-wit-scripting` linked to `#279`
- [x] Define versioned `wit/world.wit` (`package mmo:gameplay@0.1.0;` with `ecs`, `spatial`, `events`, and `plugin` interfaces)
- [x] Implement `ScriptModuleVersion`, `HotReloadError`, and `HotReloadRegistry` in `crates/gameplay/src/scripting/hot_reload.rs` with atomic swap, rollback, fuel-budget validation, and unit tests
- [x] Export `pub mod hot_reload;` and new types in `crates/gameplay/src/scripting/mod.rs`
- [x] Verify `cargo fmt`, `cargo clippy`, `cargo test --package mmo-gameplay`, `scripts/check-architecture-boundaries.py`, and `openspec validate --all`

## Phase 2: Component Model Runtime & Node Integration (Follow-On)
- [ ] Enable `wasmtime` `component-model` feature and `wasmtime::component::bindgen!` against `wit/world.wit`
- [ ] Implement host trait implementations (`ecs`, `spatial`, `events`) backed by `HostContext` and fuel metering
- [ ] Wire dynamic component loading and zero-downtime hot-reload (filesystem watcher / Admin API) into `crates/node/src/runner.rs`
