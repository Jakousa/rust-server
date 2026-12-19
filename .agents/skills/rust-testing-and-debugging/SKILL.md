---
name: rust-testing-and-debugging
description: >-
  Run targeted Rust unit, integration, property, PostgreSQL storage, coverage,
  and mutation tests, or debug test failures. Use when testing or debugging
  Rust crates in the workspace.
---

# Rust Testing & Debugging

## 1. Targeted Tests

```bash
cargo test -p <crate-name>
cargo test -p <crate-name> --test <integration_test>
cargo test -p <crate-name> <filter> -- --nocapture
```

## 2. PostgreSQL Integration Tests (`shardspan-storage`)

Start local PostgreSQL via Docker Compose and run with `REQUIRE_POSTGRES_TEST=1`:

```bash
docker compose --profile storage up -d
TEST_POSTGRES_URL=postgres://mmo:mmo_test_password@localhost:5432/mmo_test \
  REQUIRE_POSTGRES_TEST=1 \
  cargo test -p shardspan-storage
```

## 3. Code Coverage Gate (CI Threshold: 85% Lines)

```bash
cargo llvm-cov nextest --workspace --all-targets --ignore-filename-regex 'main\.rs' --fail-under-lines 85
```

## 4. Mutation Testing

Used in CI for `crates/schema` codecs and quantizers:

```bash
cargo mutants --package <pkg> --file <path> --jobs 2
```

## 5. Debugging Notes

- Enable stack traces and verbose logging: `RUST_BACKTRACE=1 RUST_LOG=debug cargo test ...`
- Workspace lints in `Cargo.toml` set `dbg_macro = "deny"` and warn on `todo!`/`unimplemented!`; remove temporary debug macros before committing.
