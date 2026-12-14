set shell := ["bash", "-euo", "pipefail", "-c"]

# List available recipes
default:
    @just --list

# Run path-aware CI quality gates (pass extra flags like --all --strict)
check *args:
    ./.agents/skills/quality-gates/scripts/check.sh {{args}}

# Run all CI quality gates in strict mode (fails on any missing tool; skips E2E)
check-strict:
    ./.agents/skills/quality-gates/scripts/check.sh --all --strict --skip-e2e

# Run full workspace tests including Postgres integration tests
test-pg:
    REQUIRE_POSTGRES_TEST=1 TEST_POSTGRES_URL="${TEST_POSTGRES_URL:-postgres://mmo:mmo_test_password@localhost:5432/mmo_test}" cargo test --workspace

# Run nextest + llvm-cov with the CI 85% line coverage gate
cov:
    cargo llvm-cov nextest --workspace --all-targets --ignore-filename-regex 'main\.rs' --fail-under-lines 85 --lcov --output-path lcov.info

# Verify crate architectural boundary invariants
arch-check:
    python3 scripts/check-architecture-boundaries.py

# Start local dev stack for the village game mode
dev-village:
    ./scripts/dev-local.sh village

# Start local dev stack for the asteroid game mode
dev-asteroid:
    ./scripts/dev-local.sh asteroid

# Start local dev stack for both game modes
dev-both:
    ./scripts/dev-local.sh both
