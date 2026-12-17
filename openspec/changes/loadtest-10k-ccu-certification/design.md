# Design: 10k CCU Scale Certification & Transport Drivers Foundation

## Architecture
`mmo-loadtest` (`crates/loadtest`) is a leaf benchmarking and certification crate. Adding `crates/loadtest/src/drivers.rs` introduces pure, genre-agnostic configuration, transport selection, workload classification, and SLO evaluation primitives:

```
  [ ScaleCertificationConfig ]
     ├── target_ccu: u32 (1_000..=10_000)
     ├── transport: TransportDriver (Tcp | Quic | WebTransport | WebSocket)
     ├── workload: WorkloadProfile (Hotspot | CrossNodeMigration | CombatTrade)
     ├── tick_p99_budget_ms: f64 (default 50.0)
     ├── max_drop_rate: f64 (default 0.005 = 0.5%)
     └── require_delta_compression: bool (default true)
                  │
                  ▼
  [ evaluate_certification_slo(&config, &metrics) ]
                  │
                  ▼
  [ SloEvaluationResult { passed: bool, violations: Vec<String> } ]
```

## Design Decisions
1. **Transport Driver Normalization (`TransportDriver`)**:
   - Supports `Tcp` (`8080`), `Quic` (`8443`), `WebTransport` (`8443`), and `WebSocket` (`8081`) with case-insensitive `from_str_name` (accepting aliases like `"ws"`, `"wt"`, `"web_transport"`, `"web-transport"`).
   - Keeps transport selection decoupled from `mmo-schema` and core server crates.
2. **Workload Profiles (`WorkloadProfile`)**:
   - `Hotspot`: High-density AoI contention around a shared spatial epicenter.
   - `CrossNodeMigration`: Continuous octree boundary traversal stressing 2PC entity handovers and gateway route reassignments.
   - `CombatTrade`: Mixed action/ability cadence and inventory/trade pressure.
3. **Deterministic SLO Evaluation (`evaluate_certification_slo`)**:
   - Validates configuration bounds (`target_ccu` in `1_000..=10_000`, finite non-negative budgets, `max_drop_rate` in `0.0..=1.0`).
   - Checks achieved CCU against `config.target_ccu`.
   - Checks observed tick p99 latency against `config.tick_p99_budget_ms` (default `50.0` ms, matching the 20 Hz simulation tick budget).
   - Computes packet drop rate from `packets_sent` and `packets_dropped` (guarding against `packets_sent == 0`) and compares against `config.max_drop_rate`.
   - Verifies `metrics.delta_compression_active` when `config.require_delta_compression` is enabled.
   - Returns all violations rather than failing fast on the first breach, giving operators complete diagnostic visibility.
4. **CEO Escalation Gate 3**:
   - Cloud cluster sizing and final launch CCU certification thresholds are explicitly marked for CEO Escalation Gate 3 review before running production-scale 10k CCU benchmarks.
