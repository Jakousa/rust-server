#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../../../.." && pwd)"
cd "${REPO_ROOT}"

RUN_ALL=0
SKIP_E2E=0
BASE_REF="origin/main"

usage() {
    cat <<EOF
Usage: $0 [--all] [--base <ref>] [--skip-e2e]

Run path-aware CI quality gates matching .github/workflows/rust.yml.

Options:
  --all          Run all gates regardless of git diff
  --base <ref>   Base git ref for diff detection (default: origin/main)
  --skip-e2e     Skip Playwright E2E tests when web gates run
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
    python3 scripts/check-architecture-boundaries.py
    cargo test --workspace
    if command -v cargo-deny >/dev/null 2>&1; then
        cargo deny check
    else
        echo "[note] cargo-deny not installed; skipping 'cargo deny check'"
    fi
    if command -v cargo-machete >/dev/null 2>&1; then
        cargo machete
    else
        echo "[note] cargo-machete not installed; skipping 'cargo machete'"
    fi
    RAN_GATES+=("rust-workspace")
fi

if matches_any '^crates/(client-wasm|schema)/'; then
    echo "=== Gate: WASM Clippy (mmo-client-wasm) ==="
    if rustup target list --installed 2>/dev/null | grep -qx 'wasm32-unknown-unknown'; then
        cargo clippy --package mmo-client-wasm --target wasm32-unknown-unknown -- -D warnings
        RAN_GATES+=("wasm-clippy")
    else
        echo "[note] wasm32-unknown-unknown target not installed; skipping WASM clippy"
    fi
fi

if matches_any '^crates/schema/'; then
    echo "=== Gate: Schema Mutation Testing ==="
    if command -v cargo-mutants >/dev/null 2>&1; then
        cargo mutants --package mmo-schema --file crates/schema/src/quantize.rs --jobs 2 -- --lib quantize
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
    if command -v kubectl >/dev/null 2>&1; then
        for overlay in k8s/base k8s/overlays/local k8s/overlays/cloud k8s/overlays/game-village k8s/overlays/game-asteroid k8s/flux-system; do
            if [[ -d "${overlay}" ]]; then
                echo "Validating ${overlay}..."
                kubectl kustomize "${overlay}" > /dev/null
            fi
        done
        RAN_GATES+=("k8s-kustomize")
    else
        echo "[note] kubectl not installed; skipping Kustomize validation"
    fi
fi

if matches_any '^openspec/'; then
    echo "=== Gate: OpenSpec ==="
    openspec validate --all
    RAN_GATES+=("openspec")
fi

echo ""
if [[ ${#RAN_GATES[@]} -eq 0 ]]; then
    echo "Quality gates complete: no code/k8s/web/openspec paths changed (nothing to run)."
else
    echo "Quality gates passed (${#RAN_GATES[@]}): ${RAN_GATES[*]}"
fi
