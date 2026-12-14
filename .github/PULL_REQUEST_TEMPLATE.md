## Linked Issue / OpenSpec

<!-- Reference the issue or OpenSpec change (e.g., Closes #123 or openspec/changes/<name>). -->
Closes #

## Summary

<!-- Briefly explain the purpose and context of this pull request. -->

## Changes

<!-- List key changes introduced by this PR. -->
- 

## Architectural Alignment & Invariants

<!-- Verify that these core invariants are preserved. -->
- [ ] **Genre-Agnostic Core**: Core crates (`mmo-core`, `mmo-node`, `mmo-schema`, `mmo-storage`, `mmo-gateway`, `mmo-director`) remain genre-agnostic; game mechanics live in `crates/gameplay` or `crates/plugins/*`.
- [ ] **Server Authority**: Kinematics and action timings are authoritative and calculated on the server.
- [ ] **Zero Server Pollution**: WebAssembly and browser dependencies remain isolated in leaf crates (`mmo-client-wasm`, `web/`).
- [ ] **Zero Codec Duplication**: Wire protocols and packet codecs live exclusively in `mmo-schema`.
- [ ] **Non-Blocking Hot Paths**: Simulation tick loops and gateway routing perform no blocking I/O or mutex locks across `.await`.

## Quality Gates Verified Locally

- [ ] `./.agents/skills/quality-gates/scripts/check.sh` passes cleanly
- [ ] `cargo fmt --all -- --check` passes cleanly
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` has 0 warnings
- [ ] `cargo test --workspace` passes all tests
- [ ] Web inspector checks (`npm --prefix web test`, `build`, `test:e2e`) succeed (if `web/` or `crates/client-wasm` changed)
- [ ] `openspec validate --all` passes (if `openspec/` changed)
