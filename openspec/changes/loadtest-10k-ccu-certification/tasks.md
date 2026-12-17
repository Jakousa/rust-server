## 1. OpenSpec & Proposal Setup
- [x] 1.1 Scaffold `openspec/changes/loadtest-10k-ccu-certification` via `openspec new change`.
- [x] 1.2 Author `proposal.md` (`issue: "#278"`, noting CEO Escalation Gate 3), `design.md`, `specs/scale-certification/spec.md`, and `tasks.md`.

## 2. Transport Drivers & Certification SLO Models (`crates/loadtest`)
- [x] 2.1 Implement `TransportDriver` (`Tcp`, `Quic`, `WebTransport`, `WebSocket`) with `from_str_name` and `default_port` in `crates/loadtest/src/drivers.rs`.
- [x] 2.2 Implement `WorkloadProfile` (`Hotspot`, `CrossNodeMigration`, `CombatTrade`).
- [x] 2.3 Implement `ScaleCertificationConfig` (1,000–10,000 CCU range, 50 ms tick p99 budget, max drop rate, delta compression flag) with validation.
- [x] 2.4 Implement `ScaleCertificationMetrics`, `SloEvaluationResult`, and `evaluate_certification_slo` with comprehensive unit tests.
- [x] 2.5 Wire `pub mod drivers;` into `crates/loadtest/src/lib.rs`.

## 3. Verification
- [x] 3.1 Verify `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --package mmo-loadtest`, `python3 scripts/check-architecture-boundaries.py`, and `openspec validate --all`.
