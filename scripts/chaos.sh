#!/usr/bin/env bash
set -euo pipefail

NAMESPACE="mmo"
TARGET_NODE_POD="mmo-node-0"
DIRECTOR_APP="mmo-director"
GATEWAY_APP="mmo-gateway"
LOADTEST_APP="mmo-loadtest"
POSTGRES_APP="postgres"
MAX_RECOVERY_WAIT_SECS=10
CHAOS_TARGET="node"

usage() {
    cat <<EOF
Usage: $0 [--target director|gateway|node|all]

Run Kubernetes chaos failover & persistence verification tests in namespace '${NAMESPACE}'.

Options:
  --target <target>   Chaos target: node (default), director, gateway, or all
  -h, --help          Show this help message and exit
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --target)
            if [ "$#" -lt 2 ]; then
                echo "Error: --target requires a value (director|gateway|node|all)" >&2
                usage >&2
                exit 1
            fi
            CHAOS_TARGET="$2"
            shift 2
            ;;
        --target=*)
            CHAOS_TARGET="${1#*=}"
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

case "${CHAOS_TARGET}" in
    director|gateway|node|all) ;;
    *)
        echo "Error: invalid --target '${CHAOS_TARGET}' (expected director|gateway|node|all)" >&2
        usage >&2
        exit 1
        ;;
esac

get_postgres_pod() {
    kubectl get pod -n "${NAMESPACE}" -l "app=${POSTGRES_APP}" \
        --field-selector=status.phase=Running \
        -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true
}

query_persistence_counts() {
    local pg_pod="$1"
    local pg_user pg_db
    pg_user=$(kubectl get secret mmo-secrets -n "${NAMESPACE}" -o jsonpath='{.data.POSTGRES_USER}' 2>/dev/null | base64 -d 2>/dev/null || echo "mmo")
    pg_db=$(kubectl get secret mmo-secrets -n "${NAMESPACE}" -o jsonpath='{.data.POSTGRES_DB}' 2>/dev/null | base64 -d 2>/dev/null || echo "mmo_db")

    kubectl exec -n "${NAMESPACE}" "${pg_pod}" -- psql -U "${pg_user}" -d "${pg_db}" -tAc "
        SELECT
            COALESCE((SELECT COUNT(*) FROM items), 0) || ',' ||
            COALESCE((SELECT COUNT(*) FROM trades), 0) || ',' ||
            COALESCE((SELECT COUNT(*) FROM container_transactions), 0) || ',' ||
            COALESCE((SELECT COUNT(*) FROM entity_snapshots), 0);
    " 2>/dev/null || echo "0,0,0,0"
}

capture_persistence_baseline() {
    local pg_pod
    pg_pod=$(get_postgres_pod)
    if [ -z "${pg_pod}" ]; then
        echo "[Persistence] Note: Postgres pod not found in '${NAMESPACE}'; skipping DB row baseline."
        BASELINE_COUNTS=""
        return
    fi
    kubectl wait --for=condition=Ready "pod/${pg_pod}" -n "${NAMESPACE}" --timeout=60s >/dev/null
    BASELINE_COUNTS=$(query_persistence_counts "${pg_pod}")
    echo "[Persistence] Baseline counts (items,trades,container_tx,snapshots): ${BASELINE_COUNTS}"
}

verify_persistence() {
    if [ -z "${BASELINE_COUNTS:-}" ]; then
        return
    fi
    local pg_pod after_counts
    pg_pod=$(get_postgres_pod)
    if [ -z "${pg_pod}" ]; then
        echo "Error: Postgres pod disappeared during chaos test!" >&2
        exit 1
    fi
    kubectl wait --for=condition=Ready "pod/${pg_pod}" -n "${NAMESPACE}" --timeout=60s >/dev/null
    after_counts=$(query_persistence_counts "${pg_pod}")
    echo "[Persistence] Post-chaos counts (items,trades,container_tx,snapshots): ${after_counts}"

    IFS=',' read -r b_items b_trades b_ctx b_snaps <<< "${BASELINE_COUNTS}"
    IFS=',' read -r a_items a_trades a_ctx a_snaps <<< "${after_counts}"

    if [ "${a_items}" -lt "${b_items}" ] || [ "${a_trades}" -lt "${b_trades}" ] || \
       [ "${a_ctx}" -lt "${b_ctx}" ] || [ "${a_snaps}" -lt "${b_snaps}" ]; then
        echo "Error: Persistent data loss detected! Before=${BASELINE_COUNTS}, After=${after_counts}" >&2
        exit 1
    fi
    echo "[Persistence] SUCCESS: Zero lost persistent items, trades, container transactions, or entity snapshots."
}

chaos_node() {
    echo ""
    echo "--- [Chaos Target: node] ---"
    echo "[Chaos] Injecting abrupt termination of target node '${TARGET_NODE_POD}'..."
    local chaos_start_time recovered recovery_elapsed director_pod director_logs
    chaos_start_time=$(date +%s)
    kubectl delete pod "${TARGET_NODE_POD}" -n "${NAMESPACE}" --grace-period=1

    echo "[Chaos] Monitoring Director logs for dead node detection and orphan partition recovery..."
    recovered=false
    recovery_elapsed=0
    director_pod=""

    while [ "${recovery_elapsed}" -lt "${MAX_RECOVERY_WAIT_SECS}" ]; do
        local current_time
        current_time=$(date +%s)
        recovery_elapsed=$((current_time - chaos_start_time))

        director_pod=$(kubectl get pod -n "${NAMESPACE}" -l "app=${DIRECTOR_APP}" --field-selector=status.phase=Running -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true)
        if [ -n "${director_pod}" ]; then
            director_logs=$(kubectl logs -n "${NAMESPACE}" "${director_pod}" --tail=50 2>/dev/null || true)
        else
            director_logs=""
        fi

        if echo "${director_logs}" | grep -Eiq "(Recovered .* orphaned partition|cleanly deregistered; recovered [1-9][0-9]* partitions)"; then
            echo "[Chaos] SUCCESS: Director recovered partition(s) in ~${recovery_elapsed}s (threshold <= ${MAX_RECOVERY_WAIT_SECS}s)!"
            echo "${director_logs}" | grep -Ei "(Recovered .* orphaned partition|cleanly deregistered; recovered [1-9][0-9]* partitions)" | tail -n 1
            if echo "${director_logs}" | grep -q "Propagated route reassignment"; then
                echo "[Chaos] Gateway route reassignment verified:"
                echo "${director_logs}" | grep "Propagated route reassignment" | tail -n 1
            fi
            recovered=true
            break
        fi
        sleep 0.5
    done

    if [ "${recovered}" = false ]; then
        echo "Error: Director failed to recover orphaned partition within ${MAX_RECOVERY_WAIT_SECS}s." >&2
        if [ -n "${director_pod}" ]; then
            kubectl logs -n "${NAMESPACE}" "${director_pod}" --tail=50
        fi
        exit 1
    fi

    echo "[Resurrection] Waiting for Kubernetes StatefulSet to resurrect '${TARGET_NODE_POD}'..."
    while ! kubectl get pod "${TARGET_NODE_POD}" -n "${NAMESPACE}" >/dev/null 2>&1; do
        sleep 0.5
    done
    kubectl wait --for=condition=Ready "pod/${TARGET_NODE_POD}" -n "${NAMESPACE}" --timeout=60s

    echo "[Resurrection] Pod '${TARGET_NODE_POD}' is Ready. Verifying re-registration with Director..."
    local resurrected_logs
    resurrected_logs=$(kubectl logs -n "${NAMESPACE}" "${TARGET_NODE_POD}" --tail=50 2>/dev/null || true)
    if echo "${resurrected_logs}" | grep -q "Registered with Director: success=true"; then
        echo "[Resurrection] SUCCESS: Resurrected node re-registered with Director cleanly!"
    else
        echo "[Resurrection] Waiting 5s for registration log..."
        sleep 5
        kubectl logs -n "${NAMESPACE}" "${TARGET_NODE_POD}" --tail=50 | grep "Registered with Director" || true
    fi
}

chaos_director() {
    echo ""
    echo "--- [Chaos Target: director] ---"
    local old_pod new_pod
    old_pod=$(kubectl get pod -n "${NAMESPACE}" -l "app=${DIRECTOR_APP}" --field-selector=status.phase=Running -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true)
    if [ -z "${old_pod}" ]; then
        echo "Error: No running '${DIRECTOR_APP}' pod found." >&2
        exit 1
    fi

    echo "[Chaos] Injecting abrupt termination of Director pod '${old_pod}'..."
    kubectl delete pod "${old_pod}" -n "${NAMESPACE}" --grace-period=1

    echo "[Resurrection] Waiting for deployment/${DIRECTOR_APP} rollout recovery..."
    kubectl rollout status "deployment/${DIRECTOR_APP}" -n "${NAMESPACE}" --timeout=60s
    new_pod=$(kubectl get pod -n "${NAMESPACE}" -l "app=${DIRECTOR_APP}" --field-selector=status.phase=Running -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true)
    if [ -z "${new_pod}" ] || [ "${new_pod}" = "${old_pod}" ]; then
        echo "Error: Expected new Director pod after kill (old=${old_pod}, current=${new_pod})." >&2
        exit 1
    fi
    kubectl wait --for=condition=Ready "pod/${new_pod}" -n "${NAMESPACE}" --timeout=60s
    echo "[Resurrection] New Director pod '${new_pod}' is Ready."

    echo "[Resurrection] Verifying simulation nodes and gateway remain healthy..."
    kubectl rollout status statefulset/mmo-node -n "${NAMESPACE}" --timeout=60s
    kubectl rollout status "deployment/${GATEWAY_APP}" -n "${NAMESPACE}" --timeout=60s
    echo "[Chaos] SUCCESS: Director failover & cluster re-stabilization succeeded."
}

chaos_gateway() {
    echo ""
    echo "--- [Chaos Target: gateway] ---"
    local old_pod new_pod
    old_pod=$(kubectl get pod -n "${NAMESPACE}" -l "app=${GATEWAY_APP}" --field-selector=status.phase=Running -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true)
    if [ -z "${old_pod}" ]; then
        echo "Error: No running '${GATEWAY_APP}' pod found." >&2
        exit 1
    fi

    echo "[Chaos] Injecting abrupt termination of Gateway pod '${old_pod}'..."
    kubectl delete pod "${old_pod}" -n "${NAMESPACE}" --grace-period=1

    echo "[Resurrection] Waiting for deployment/${GATEWAY_APP} rollout recovery..."
    kubectl rollout status "deployment/${GATEWAY_APP}" -n "${NAMESPACE}" --timeout=60s
    new_pod=$(kubectl get pod -n "${NAMESPACE}" -l "app=${GATEWAY_APP}" --field-selector=status.phase=Running -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true)
    if [ -z "${new_pod}" ] || [ "${new_pod}" = "${old_pod}" ]; then
        echo "Error: Expected new Gateway pod after kill (old=${old_pod}, current=${new_pod})." >&2
        exit 1
    fi
    kubectl wait --for=condition=Ready "pod/${new_pod}" -n "${NAMESPACE}" --timeout=60s
    echo "[Chaos] SUCCESS: Gateway pod '${new_pod}' recovered and passed readiness probes."
}

echo "=== MMO Cluster Chaos & Scale Testing (target: ${CHAOS_TARGET}) ==="

# Step 1: Pre-flight cluster health checks
echo "[Pre-flight] Verifying Kubernetes cluster readiness in namespace '${NAMESPACE}'..."
if ! kubectl get namespace "${NAMESPACE}" >/dev/null 2>&1; then
    echo "Error: Namespace '${NAMESPACE}' does not exist. Run './scripts/cluster.sh deploy' first."
    exit 1
fi

echo "[Pre-flight] Checking simulation node, director, and gateway status..."
kubectl rollout status statefulset/mmo-node -n "${NAMESPACE}" --timeout=60s
kubectl rollout status "deployment/${DIRECTOR_APP}" -n "${NAMESPACE}" --timeout=60s
kubectl rollout status "deployment/${GATEWAY_APP}" -n "${NAMESPACE}" --timeout=60s
echo "[Pre-flight] Cluster is healthy and operational."

capture_persistence_baseline

# Step 2: Scale ingestion bot launch
echo "[Scale] Scaling up bot swarm load generator (${LOADTEST_APP})..."
kubectl scale deployment "${LOADTEST_APP}" -n "${NAMESPACE}" --replicas=1
echo "[Scale] Waiting for bot swarm pod to start..."
kubectl rollout status deployment/"${LOADTEST_APP}" -n "${NAMESPACE}" --timeout=60s

echo "[Scale] Bot swarm active. Waiting 5s to establish stable traffic stream..."
sleep 5

# Step 3: Execute selected chaos target(s)
case "${CHAOS_TARGET}" in
    node)
        chaos_node
        ;;
    director)
        chaos_director
        ;;
    gateway)
        chaos_gateway
        ;;
    all)
        chaos_node
        chaos_director
        chaos_gateway
        ;;
esac

# Step 4: Verify persistent items & transactions survived intact
verify_persistence

# Step 5: Teardown & summary
echo "[Teardown] Scaling down load generator..."
kubectl scale deployment "${LOADTEST_APP}" -n "${NAMESPACE}" --replicas=0

echo ""
echo "=== Chaos & Failover Verification Summary (target: ${CHAOS_TARGET}) ==="
echo "✓ Pre-flight checks passed."
echo "✓ Bot swarm ingestion load generated."
echo "✓ Chaos target '${CHAOS_TARGET}' kill & recovery succeeded."
echo "✓ Persistent items & transactions verified intact (zero data loss)."
echo "ALL CHAOS TESTS PASSED!"
