//! Atomic script hot-reload coordinator supporting live module replacement.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use shardspan_core::script::ScriptReloadable;
use shardspan_core::ScriptError;

use super::engine::WasmScriptEngine;
use super::runtime::WasmRuntime;

/// Default minimum fuel budget allowed for a hot-reloaded script module.
pub const DEFAULT_MIN_FUEL_BUDGET: u64 = 1;

/// Default maximum fuel budget allowed for a hot-reloaded script module.
pub const DEFAULT_MAX_FUEL_BUDGET: u64 = 10_000_000;

/// Immutable metadata and bytecode snapshot for a registered script module version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptModuleVersion {
    /// Logical identifier of the script module.
    pub module_id: String,
    /// Monotonic per-module version number (1-indexed).
    pub version: u64,
    /// Validated WebAssembly module or component bytes.
    pub wasm_bytes: Arc<[u8]>,
    /// Validated fuel budget allocated per invocation of this module version.
    pub fuel_budget: u64,
}

impl ScriptModuleVersion {
    /// Creates a new `ScriptModuleVersion` snapshot.
    pub fn new(
        module_id: impl Into<String>,
        version: u64,
        wasm_bytes: impl Into<Arc<[u8]>>,
        fuel_budget: u64,
    ) -> Self {
        Self {
            module_id: module_id.into(),
            version,
            wasm_bytes: wasm_bytes.into(),
            fuel_budget,
        }
    }
}

/// Errors produced by [`HotReloadRegistry`] during validation, swapping, or rollback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotReloadError {
    /// The provided module identifier was empty.
    EmptyModuleId,
    /// The provided WASM/WAT payload was empty.
    EmptyModuleBytes,
    /// The requested fuel budget fell outside the registry's allowed `[min_fuel, max_fuel]` bounds.
    InvalidFuelBudget {
        /// Requested fuel budget.
        fuel_budget: u64,
        /// Minimum allowed fuel budget (inclusive).
        min_fuel: u64,
        /// Maximum allowed fuel budget (inclusive).
        max_fuel: u64,
    },
    /// No module is registered under the specified identifier.
    ModuleNotFound(String),
    /// The module has no previous version available for rollback.
    NoPreviousVersion(String),
    /// Compiling or validating the module bytes against the WASM engine failed.
    CompilationFailed(String),
    /// The internal registry lock was poisoned.
    LockPoisoned,
}

impl fmt::Display for HotReloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyModuleId => write!(f, "script module id must not be empty"),
            Self::EmptyModuleBytes => write!(f, "script module bytes must not be empty"),
            Self::InvalidFuelBudget {
                fuel_budget,
                min_fuel,
                max_fuel,
            } => write!(
                f,
                "invalid fuel budget {fuel_budget}: expected value in [{min_fuel}, {max_fuel}]"
            ),
            Self::ModuleNotFound(id) => write!(f, "script module '{id}' is not registered"),
            Self::NoPreviousVersion(id) => {
                write!(
                    f,
                    "script module '{id}' has no previous version for rollback"
                )
            }
            Self::CompilationFailed(msg) => write!(f, "script compilation failed: {msg}"),
            Self::LockPoisoned => write!(f, "hot-reload registry lock poisoned"),
        }
    }
}

impl std::error::Error for HotReloadError {}

#[derive(Debug, Clone)]
struct ModuleVersionSlot {
    active: ScriptModuleVersion,
    previous: Option<ScriptModuleVersion>,
    next_version: u64,
}

/// Thread-safe registry tracking active and previous [`ScriptModuleVersion`]s with fuel validation.
#[derive(Debug)]
pub struct HotReloadRegistry {
    slots: RwLock<HashMap<String, ModuleVersionSlot>>,
    min_fuel: u64,
    max_fuel: u64,
}

impl Default for HotReloadRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl HotReloadRegistry {
    /// Creates a new `HotReloadRegistry` with default fuel budget bounds.
    pub fn new() -> Self {
        Self::with_fuel_bounds(DEFAULT_MIN_FUEL_BUDGET, DEFAULT_MAX_FUEL_BUDGET)
    }

    /// Creates a new `HotReloadRegistry` with custom inclusive `[min_fuel, max_fuel]` bounds.
    ///
    /// If `min_fuel > max_fuel`, `max_fuel` is clamped up to `min_fuel`.
    pub fn with_fuel_bounds(min_fuel: u64, max_fuel: u64) -> Self {
        let clamped_max = max_fuel.max(min_fuel);
        Self {
            slots: RwLock::new(HashMap::new()),
            min_fuel,
            max_fuel: clamped_max,
        }
    }

    /// Validates `fuel_budget` against the registry's configured `[min_fuel, max_fuel]` bounds.
    pub fn validate_fuel_budget(&self, fuel_budget: u64) -> Result<(), HotReloadError> {
        if fuel_budget == 0 || fuel_budget < self.min_fuel || fuel_budget > self.max_fuel {
            return Err(HotReloadError::InvalidFuelBudget {
                fuel_budget,
                min_fuel: self.min_fuel,
                max_fuel: self.max_fuel,
            });
        }
        Ok(())
    }

    /// Atomically registers or swaps a script module version after validating ID, bytes, and fuel budget.
    ///
    /// On success, the prior active version (if any) is retained as `previous` for rollback.
    pub fn swap(
        &self,
        module_id: impl Into<String>,
        wasm_bytes: impl Into<Arc<[u8]>>,
        fuel_budget: u64,
    ) -> Result<ScriptModuleVersion, HotReloadError> {
        let module_id = module_id.into();
        let wasm_bytes = wasm_bytes.into();

        if module_id.trim().is_empty() {
            return Err(HotReloadError::EmptyModuleId);
        }
        if wasm_bytes.is_empty() {
            return Err(HotReloadError::EmptyModuleBytes);
        }
        self.validate_fuel_budget(fuel_budget)?;

        let mut slots = self
            .slots
            .write()
            .map_err(|_| HotReloadError::LockPoisoned)?;
        let next = match slots.get_mut(&module_id) {
            Some(slot) => {
                let version = slot.next_version;
                slot.next_version = slot.next_version.saturating_add(1);
                let new_ver = ScriptModuleVersion::new(
                    module_id.clone(),
                    version,
                    Arc::clone(&wasm_bytes),
                    fuel_budget,
                );
                let old_active = std::mem::replace(&mut slot.active, new_ver.clone());
                slot.previous = Some(old_active);
                new_ver
            }
            None => {
                let new_ver =
                    ScriptModuleVersion::new(module_id.clone(), 1, wasm_bytes, fuel_budget);
                slots.insert(
                    module_id,
                    ModuleVersionSlot {
                        active: new_ver.clone(),
                        previous: None,
                        next_version: 2,
                    },
                );
                new_ver
            }
        };

        Ok(next)
    }

    /// Compiles `wasm_bytes` with `engine` before atomically swapping the module version.
    ///
    /// If validation or compilation fails, the existing active version remains unmodified.
    pub fn swap_with_engine(
        &self,
        engine: &WasmScriptEngine,
        module_id: impl Into<String>,
        wasm_bytes: impl Into<Arc<[u8]>>,
        fuel_budget: u64,
    ) -> Result<ScriptModuleVersion, HotReloadError> {
        let module_id = module_id.into();
        let wasm_bytes = wasm_bytes.into();

        if module_id.trim().is_empty() {
            return Err(HotReloadError::EmptyModuleId);
        }
        if wasm_bytes.is_empty() {
            return Err(HotReloadError::EmptyModuleBytes);
        }
        self.validate_fuel_budget(fuel_budget)?;

        engine
            .load_module(&module_id, &wasm_bytes)
            .map_err(|e| HotReloadError::CompilationFailed(e.to_string()))?;

        self.swap(module_id, wasm_bytes, fuel_budget)
    }

    /// Atomically rolls back `module_id` to its previous version, returning the restored snapshot.
    pub fn rollback(&self, module_id: &str) -> Result<ScriptModuleVersion, HotReloadError> {
        let mut slots = self
            .slots
            .write()
            .map_err(|_| HotReloadError::LockPoisoned)?;
        let slot = slots
            .get_mut(module_id)
            .ok_or_else(|| HotReloadError::ModuleNotFound(module_id.to_string()))?;

        let prev = slot
            .previous
            .take()
            .ok_or_else(|| HotReloadError::NoPreviousVersion(module_id.to_string()))?;
        slot.active = prev.clone();
        Ok(prev)
    }

    /// Returns the currently active version for `module_id`, if registered.
    pub fn active_version(&self, module_id: &str) -> Option<ScriptModuleVersion> {
        let slots = self.slots.read().ok()?;
        slots.get(module_id).map(|slot| slot.active.clone())
    }

    /// Returns the previous version available for rollback for `module_id`, if any.
    pub fn previous_version(&self, module_id: &str) -> Option<ScriptModuleVersion> {
        let slots = self.slots.read().ok()?;
        slots.get(module_id).and_then(|slot| slot.previous.clone())
    }

    /// Returns all currently registered module identifiers.
    pub fn module_ids(&self) -> Vec<String> {
        let Ok(slots) = self.slots.read() else {
            return Vec::new();
        };
        slots.keys().cloned().collect()
    }

    /// Removes a module and its rollback history from the registry.
    pub fn unload(&self, module_id: &str) -> bool {
        let Ok(mut slots) = self.slots.write() else {
            return false;
        };
        slots.remove(module_id).is_some()
    }
}

/// Coordinator managing atomic hot-reloading of WebAssembly modules at runtime.
pub struct ScriptHotReloader {
    runtime: Arc<WasmRuntime>,
    version: AtomicU64,
}

impl ScriptHotReloader {
    /// Creates a new `ScriptHotReloader` wrapping the specified WASM runtime.
    pub fn new(runtime: Arc<WasmRuntime>) -> Self {
        ScriptHotReloader {
            runtime,
            version: AtomicU64::new(1),
        }
    }

    /// Returns a reference to the active `WasmRuntime`.
    pub fn runtime(&self) -> &Arc<WasmRuntime> {
        &self.runtime
    }

    /// Returns a reference to the underlying `WasmScriptEngine`.
    pub fn engine(&self) -> &Arc<WasmScriptEngine> {
        self.runtime.engine()
    }

    /// Atomically compiles and reloads a WASM module by ID.
    ///
    /// If compilation of `wasm_bytes` fails, the existing module in the registry
    /// remains active and unmodified.
    pub fn reload_module(&self, module_id: &str, wasm_bytes: &[u8]) -> Result<(), ScriptError> {
        self.engine().load_module(module_id, wasm_bytes)
    }

    /// Reads a WASM binary or WAT file from disk and reloads it into the registry.
    pub fn reload_from_file<P: AsRef<Path>>(
        &self,
        module_id: &str,
        path: P,
    ) -> Result<(), ScriptError> {
        let bytes = fs::read(path).map_err(|e| ScriptError::Io(e.to_string()))?;
        self.reload_module(module_id, &bytes)
    }

    /// Unloads a module from the registry.
    pub fn unload_module(&self, module_id: &str) -> bool {
        self.engine().remove_module(module_id)
    }

    /// Returns a list of all currently loaded module IDs.
    pub fn loaded_modules(&self) -> Vec<String> {
        self.engine().module_ids()
    }
}

impl ScriptReloadable for ScriptHotReloader {
    fn reload_script_bytes(&self, wasm_bytes: &[u8]) -> Result<u64, String> {
        self.reload_module("main", wasm_bytes)
            .map_err(|e| e.to_string())?;
        Ok(self.version.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn reload_module(&self, module_id: &str, wasm_bytes: &[u8]) -> Result<u64, String> {
        self.reload_module(module_id, wasm_bytes)
            .map_err(|e| e.to_string())?;
        Ok(self.version.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn active_version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::ScriptValue;

    #[test]
    fn test_hot_swap_module() {
        let engine = Arc::new(WasmScriptEngine::new().unwrap());
        let runtime = Arc::new(WasmRuntime::new(engine).unwrap());
        let hot_reloader = ScriptHotReloader::new(runtime.clone());

        // Version 1 of calculator: calc() -> 10
        let wat_v1 = r#"(module (func (export "calc") (result i32) i32.const 10))"#;
        let bytes_v1 = wat::parse_str(wat_v1).unwrap();
        hot_reloader.reload_module("calc", &bytes_v1).unwrap();

        let (res_v1, _) = runtime
            .execute_function("calc", "calc", &[], None, 10_000)
            .unwrap();
        assert_eq!(res_v1, vec![ScriptValue::I32(10)]);

        // Version 2 of calculator: calc() -> 42
        let wat_v2 = r#"(module (func (export "calc") (result i32) i32.const 42))"#;
        let bytes_v2 = wat::parse_str(wat_v2).unwrap();
        hot_reloader.reload_module("calc", &bytes_v2).unwrap();

        let (res_v2, _) = runtime
            .execute_function("calc", "calc", &[], None, 10_000)
            .unwrap();
        assert_eq!(res_v2, vec![ScriptValue::I32(42)]);
    }

    #[test]
    fn test_staged_compilation_rejects_broken_without_unloading() {
        let engine = Arc::new(WasmScriptEngine::new().unwrap());
        let runtime = Arc::new(WasmRuntime::new(engine).unwrap());
        let hot_reloader = ScriptHotReloader::new(runtime.clone());

        // Load valid version
        let wat_v1 = r#"(module (func (export "calc") (result i32) i32.const 10))"#;
        let bytes_v1 = wat::parse_str(wat_v1).unwrap();
        hot_reloader.reload_module("calc", &bytes_v1).unwrap();

        // Attempt to hot reload broken bytes
        let broken_bytes = b"not valid wasm bytecode";
        let res = hot_reloader.reload_module("calc", broken_bytes);
        assert!(res.is_err());

        // Verify active module is still V1 (returning 10)
        let (still_v1, _) = runtime
            .execute_function("calc", "calc", &[], None, 10_000)
            .unwrap();
        assert_eq!(still_v1, vec![ScriptValue::I32(10)]);
    }

    #[test]
    fn test_registry_atomic_version_swap() {
        let registry = HotReloadRegistry::new();

        let v1 = registry
            .swap("combat", vec![0x00, 0x61, 0x73, 0x6d], 5_000)
            .unwrap();
        assert_eq!(v1.module_id, "combat");
        assert_eq!(v1.version, 1);
        assert_eq!(v1.fuel_budget, 5_000);
        assert!(registry.previous_version("combat").is_none());

        let v2 = registry
            .swap("combat", vec![0x00, 0x61, 0x73, 0x6d, 0x01], 8_000)
            .unwrap();
        assert_eq!(v2.version, 2);
        assert_eq!(v2.fuel_budget, 8_000);
        assert_eq!(registry.active_version("combat"), Some(v2));
        assert_eq!(registry.previous_version("combat"), Some(v1));
    }

    #[test]
    fn test_registry_rollback_to_previous_version() {
        let registry = HotReloadRegistry::new();

        assert_eq!(
            registry.rollback("missing"),
            Err(HotReloadError::ModuleNotFound("missing".to_string()))
        );

        let v1 = registry.swap("loot", vec![1, 2, 3], 1_000).unwrap();
        assert_eq!(
            registry.rollback("loot"),
            Err(HotReloadError::NoPreviousVersion("loot".to_string()))
        );

        let _v2 = registry.swap("loot", vec![4, 5, 6], 2_000).unwrap();
        let restored = registry.rollback("loot").unwrap();
        assert_eq!(restored, v1);
        assert_eq!(registry.active_version("loot"), Some(v1));
        assert!(registry.previous_version("loot").is_none());

        // Subsequent rollback without another swap fails cleanly
        assert_eq!(
            registry.rollback("loot"),
            Err(HotReloadError::NoPreviousVersion("loot".to_string()))
        );
    }

    #[test]
    fn test_registry_fuel_budget_validation() {
        let registry = HotReloadRegistry::with_fuel_bounds(100, 5_000);
        let v1 = registry.swap("ai", vec![1, 2, 3], 1_000).unwrap();

        assert_eq!(
            registry.swap("ai", vec![4, 5, 6], 0),
            Err(HotReloadError::InvalidFuelBudget {
                fuel_budget: 0,
                min_fuel: 100,
                max_fuel: 5_000,
            })
        );
        assert_eq!(
            registry.swap("ai", vec![4, 5, 6], 99),
            Err(HotReloadError::InvalidFuelBudget {
                fuel_budget: 99,
                min_fuel: 100,
                max_fuel: 5_000,
            })
        );
        assert_eq!(
            registry.swap("ai", vec![4, 5, 6], 5_001),
            Err(HotReloadError::InvalidFuelBudget {
                fuel_budget: 5_001,
                min_fuel: 100,
                max_fuel: 5_000,
            })
        );

        // Active version remains untouched after failed swaps
        assert_eq!(registry.active_version("ai"), Some(v1));
        assert!(registry.previous_version("ai").is_none());
    }

    #[test]
    fn test_registry_rejects_empty_id_or_bytes() {
        let registry = HotReloadRegistry::new();
        assert_eq!(
            registry.swap("   ", vec![1], 100),
            Err(HotReloadError::EmptyModuleId)
        );
        assert_eq!(
            registry.swap("valid", Vec::<u8>::new(), 100),
            Err(HotReloadError::EmptyModuleBytes)
        );
    }

    #[test]
    fn test_registry_swap_with_engine_rejects_invalid_wasm() {
        let engine = WasmScriptEngine::new().unwrap();
        let registry = HotReloadRegistry::new();

        let wat_v1 = r#"(module (func (export "calc") (result i32) i32.const 10))"#;
        let bytes_v1 = wat::parse_str(wat_v1).unwrap();
        let v1 = registry
            .swap_with_engine(&engine, "calc", bytes_v1, 10_000)
            .unwrap();

        let err = registry
            .swap_with_engine(&engine, "calc", b"invalid wasm".to_vec(), 10_000)
            .unwrap_err();
        assert!(matches!(err, HotReloadError::CompilationFailed(_)));
        assert_eq!(registry.active_version("calc"), Some(v1));
    }
}
