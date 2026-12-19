---
name: quality-gates
description: >-
  Run path-aware CI quality gates before opening a PR or after completing an
  implementation task. Use when verifying formatting, clippy, workspace tests,
  WASM builds, web tests, Kubernetes manifests, or OpenSpec specs.
---

# Quality Gates

Run all gates that apply to the modified paths before pushing or opening a PR. Every gate must pass with zero warnings or errors (matching `.github/workflows/rust.yml`).

## Quick Start (Path-Aware Script)

Run the path-aware check script from the repository root:

```bash
./.agents/skills/quality-gates/scripts/check.sh
```

Useful flags:
- `--all` — run every gate regardless of changed files
- `--base <ref>` — compare against a custom git ref (default: `origin/main`)
- `--skip-e2e` — skip Playwright E2E tests when running locally without browser deps

## Manual Gate Reference

### 1. Rust Workspace Gates (Always when modifying `crates/`, `Cargo.toml`, `Cargo.lock`, or `deny.toml`)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

If `cargo-deny` and `cargo-machete` are installed:

```bash
cargo deny check
cargo machete
```

### 2. WASM & Wire Schema Gates

When modifying `crates/client-wasm` or `crates/schema`:

```bash
cargo clippy --package shardspan-client-wasm --target wasm32-unknown-unknown -- -D warnings
```

When modifying `crates/schema` (if `cargo-mutants` is installed):

```bash
cargo mutants --package shardspan-schema --file crates/schema/src/quantize.rs --jobs 2 -- --lib quantize
```

### 3. Web Frontend Gates

When modifying `web/` or `crates/client-wasm`:

```bash
npm --prefix web test
npm --prefix web run build
npm --prefix web run test:e2e
```

### 4. Kubernetes Manifest Gates

When modifying `k8s/`:

```bash
kubectl kustomize k8s/base > /dev/null
kubectl kustomize k8s/overlays/local > /dev/null
kubectl kustomize k8s/overlays/cloud > /dev/null
kubectl kustomize k8s/overlays/game-village > /dev/null
kubectl kustomize k8s/overlays/game-asteroid > /dev/null
kubectl kustomize k8s/flux-system > /dev/null
```

### 5. OpenSpec Validation

When modifying `openspec/`:

```bash
openspec validate --all
```

## Verification

Confirm every applicable command exited with status `0` and zero warnings before proceeding to `git-pr-workflow`.
