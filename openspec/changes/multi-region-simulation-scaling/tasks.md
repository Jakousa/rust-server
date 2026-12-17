## 1. OpenSpec & Kustomize Template Foundation (#255)
- [x] 1.1 Scaffold `openspec/changes/multi-region-simulation-scaling` and author `proposal.md` (`issue: "#255"`), `design.md`, `specs/multi-region/spec.md`, and `tasks.md`.
- [x] 1.2 Create `k8s/overlays/multi-region-template/kustomization.yaml` (referencing `../../base` with namespace/label transformers and `REGION` env injection) and `k8s/overlays/multi-region-template/region-config.yaml` (`mmo-region-topology` ConfigMap).
- [x] 1.3 Verify `kubectl kustomize k8s/overlays/multi-region-template > /dev/null` and `openspec validate --all`.

## 2. Region-Aware Director Topology (`crates/director`)
- [ ] 2.1 Add `region: String` to `RegisteredNode` and node registration/heartbeat handling in `crates/director/src/registry.rs`.
- [ ] 2.2 Implement region-filtered node selection and cross-region Director federation summary sync with unit tests.

## 3. Locality-First Gateway Routing (`crates/gateway`)
- [ ] 3.1 Update `crates/gateway` node routing to prefer local-region simulation nodes with deterministic peer-region fallback.
- [ ] 3.2 Add unit and integration tests covering local-region preference and peer-region failover.
