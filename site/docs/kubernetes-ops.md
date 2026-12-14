# Kubernetes Cluster Operations

Operational runbook for managing local `k3d` Kubernetes clusters, validating Kustomize overlays, deploying dual-game stacks, and running bot swarm load or chaos failover tests.

---

## 1. Local `k3d` Lifecycle (`scripts/cluster.sh`)

```bash
./scripts/cluster.sh all      # Provision k3d, build image, import, and deploy local overlay
./scripts/cluster.sh reload   # Fast iteration: build -> import -> deploy -> rolling restart
./scripts/cluster.sh status   # Inspect pods, services, and statefulsets in mmo namespace
./scripts/cluster.sh logs <app>
./scripts/cluster.sh down     # Tear down local k3d cluster
```

Individual lifecycle steps are also supported: `up`, `build`, `import`, `deploy`.

---

## 2. Load & Chaos Failover Testing

```bash
# Bot swarm load test (defaults: 1000 bots, 10s duration, hotspot behavior)
./scripts/cluster.sh loadtest [bots] [duration] [behavior]

# End-to-end chaos failover & orphan partition recovery test (runs scripts/chaos.sh)
./scripts/cluster.sh chaos
```

---

## 3. Validate All Kustomize Overlays

Run before committing any `k8s/` change:

```bash
kubectl kustomize k8s/base > /dev/null
kubectl kustomize k8s/overlays/local > /dev/null
kubectl kustomize k8s/overlays/cloud > /dev/null
kubectl kustomize k8s/overlays/game-village > /dev/null
kubectl kustomize k8s/overlays/game-asteroid > /dev/null
kubectl kustomize k8s/flux-system > /dev/null
```

---

## 4. Dual-Game Namespace Deployment

Deploy both games side-by-side in isolated namespaces:

```bash
kubectl apply -k k8s/overlays/game-village   # mmo-village namespace
kubectl apply -k k8s/overlays/game-asteroid  # mmo-asteroid namespace
```

For cloud VM sizing, firewall ports, and Flux v2 GitOps (`k8s/flux-system/`), refer to [Cloud PoC Deployment](/docs/cloud-deployment).
