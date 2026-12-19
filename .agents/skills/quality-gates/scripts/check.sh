#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../../../.." && pwd)"
cd "${REPO_ROOT}"

RUN_ALL=0
SKIP_E2E=0
STRICT=0
POSTGRES=0
COVERAGE=0
BASE_REF="origin/main"

usage() {
    cat <<EOF
Usage: $0 [--all] [--base <ref>] [--skip-e2e] [--strict] [--postgres] [--coverage]

Run path-aware CI quality gates matching .github/workflows/rust.yml.

Options:
  --all          Run all gates regardless of git diff
  --base <ref>   Base git ref for diff detection (default: origin/main)
  --skip-e2e     Skip Playwright E2E tests when web gates run
  --strict       Fail immediately if any required tool is missing
  --postgres     Enable Postgres integration tests (REQUIRE_POSTGRES_TEST=1)
  --coverage     Run tests with cargo-llvm-cov nextest (85% line coverage gate)
  -h, --help     Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --all)
            RUN_ALL=1
            shift
            ;;
        --base)
            BASE_REF="${2:?--base requires a git ref}"
            shift 2
            ;;
        --skip-e2e)
            SKIP_E2E=1
            shift
            ;;
        --strict)
            STRICT=1
            shift
            ;;
        --postgres)
            POSTGRES=1
            shift
            ;;
        --coverage)
            COVERAGE=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown argument '$1'" >&2
            usage >&2
            exit 1
            ;;
    esac
done

if [[ "${POSTGRES}" -eq 1 ]]; then
    export REQUIRE_POSTGRES_TEST=1
    export TEST_POSTGRES_URL="${TEST_POSTGRES_URL:-postgres://mmo:mmo_test_password@localhost:5432/mmo_test}"
fi

fail_missing_tool() {
    local tool="$1"
    local hint="$2"
    echo "Error: required tool '${tool}' is not installed." >&2
    echo "Install hint: ${hint}" >&2
    exit 1
}

check_tool() {
    local tool="$1"
    local hint="$2"
    local skip_msg="$3"
    if command -v "${tool}" >/dev/null 2>&1; then
        return 0
    fi
    if [[ "${STRICT}" -eq 1 ]]; then
        fail_missing_tool "${tool}" "${hint}"
    fi
    echo "[note] ${tool} not installed; skipping ${skip_msg}"
    return 1
}

check_wasm_target() {
    if rustup target list --installed 2>/dev/null | grep -qx 'wasm32-unknown-unknown'; then
        return 0
    fi
    if [[ "${STRICT}" -eq 1 ]]; then
        fail_missing_tool "wasm32-unknown-unknown target" "rustup target add wasm32-unknown-unknown"
    fi
    echo "[note] wasm32-unknown-unknown target not installed; skipping WASM clippy"
    return 1
}

if [[ "${STRICT}" -eq 1 ]]; then
    check_tool "python3" "apt-get install python3 (or install Python 3)" "architecture boundary check"
    check_tool "cargo-deny" "cargo install --locked cargo-deny" "'cargo deny check'"
    check_tool "cargo-machete" "cargo install --locked cargo-machete" "'cargo machete'"
    check_tool "cargo-nextest" "cargo install --locked cargo-nextest" "nextest coverage"
    check_tool "cargo-llvm-cov" "cargo install --locked cargo-llvm-cov && rustup component add llvm-tools-preview" "coverage gate"
    check_wasm_target
    check_tool "kubectl" "install kubectl (https://kubernetes.io/docs/tasks/tools/)" "Kustomize validation"
    check_tool "openspec" "npm install -g @fission-ai/openspec@2.0.0" "OpenSpec validation"
fi

CHANGED_FILES=""
if [[ "${RUN_ALL}" -eq 0 ]]; then
    if git rev-parse --verify "${BASE_REF}" >/dev/null 2>&1; then
        CHANGED_FILES+="$(git diff --name-only "${BASE_REF}...HEAD" || true)"$'\n'
    fi
    CHANGED_FILES+="$(git diff --name-only || true)"$'\n'
    CHANGED_FILES+="$(git diff --cached --name-only || true)"$'\n'
    CHANGED_FILES+="$(git ls-files --others --exclude-standard || true)"$'\n'
fi

matches_any() {
    local pattern="$1"
    if [[ "${RUN_ALL}" -eq 1 ]]; then
        return 0
    fi
    printf '%s\n' "${CHANGED_FILES}" | grep -Eq "${pattern}"
}

RAN_GATES=()

if matches_any '^(crates/|Cargo\.toml$|Cargo\.lock$|deny\.toml$|scripts/check-architecture-boundaries\.py$)'; then
    echo "=== Gate: Rust Workspace ==="
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    if check_tool "python3" "apt-get install python3 (or install Python 3)" "architecture boundary check"; then
        python3 scripts/check-architecture-boundaries.py
    fi
    if [[ "${COVERAGE}" -eq 1 ]]; then
        command -v cargo-nextest >/dev/null 2>&1 || fail_missing_tool "cargo-nextest" "cargo install --locked cargo-nextest"
        command -v cargo-llvm-cov >/dev/null 2>&1 || fail_missing_tool "cargo-llvm-cov" "cargo install --locked cargo-llvm-cov && rustup component add llvm-tools-preview"
        cargo llvm-cov nextest --workspace --all-targets --ignore-filename-regex 'main\.rs' --fail-under-lines 85 --lcov --output-path lcov.info
    else
        cargo test --workspace
    fi
    if check_tool "cargo-deny" "cargo install --locked cargo-deny" "'cargo deny check'"; then
        cargo deny check
    fi
    if check_tool "cargo-machete" "cargo install --locked cargo-machete" "'cargo machete'"; then
        cargo machete
    fi
    RAN_GATES+=("rust-workspace")
fi

if matches_any '^crates/(client-wasm|schema)/'; then
    echo "=== Gate: WASM Clippy (shardspan-client-wasm) ==="
    if check_wasm_target; then
        cargo clippy --package shardspan-client-wasm --target wasm32-unknown-unknown -- -D warnings
        RAN_GATES+=("wasm-clippy")
    fi
fi

if matches_any '^crates/schema/'; then
    echo "=== Gate: Schema Mutation Testing ==="
    if command -v cargo-mutants >/dev/null 2>&1; then
        cargo mutants --package shardspan-schema --file crates/schema/src/quantize.rs --jobs 2 -- --lib quantize
        RAN_GATES+=("schema-mutants")
    else
        echo "[note] cargo-mutants not installed; skipping schema mutation test"
    fi
fi

if matches_any '^(web/|crates/client-wasm/)'; then
    echo "=== Gate: Web Frontend ==="
    npm --prefix web test
    npm --prefix web run build
    if [[ "${SKIP_E2E}" -eq 0 ]]; then
        npm --prefix web run test:e2e
        RAN_GATES+=("web-e2e")
    fi
    RAN_GATES+=("web-unit-build")
fi

if matches_any '^k8s/'; then
    echo "=== Gate: Kubernetes Kustomize ==="
    if check_tool "kubectl" "install kubectl (https://kubernetes.io/docs/tasks/tools/)" "Kustomize validation"; then
        for overlay in k8s/base k8s/overlays/local k8s/overlays/cloud k8s/overlays/game-village k8s/overlays/game-asteroid k8s/flux-system; do
            if [[ -d "${overlay}" ]]; then
                echo "Validating ${overlay}..."
                kubectl kustomize "${overlay}" > /dev/null
            fi
        done
        RAN_GATES+=("k8s-kustomize")
    fi
fi

if matches_any '^openspec/'; then
    echo "=== Gate: OpenSpec ==="
    if check_tool "openspec" "npm install -g @fission-ai/openspec@2.0.0" "OpenSpec validation"; then
        openspec validate --all
        RAN_GATES+=("openspec")
    fi
fi

echo ""
if [[ ${#RAN_GATES[@]} -eq 0 ]]; then
    echo "Quality gates complete: no code/k8s/web/openspec paths changed (nothing to run)."
else
    echo "Quality gates passed (${#RAN_GATES[@]}): ${RAN_GATES[*]}"
fi
