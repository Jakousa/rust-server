# Multi-Region Simulation Scaling Specification

## ADDED Requirements

### Requirement: Region-Tagged Simulation Node Registration
The Director's `NodeRegistry` SHALL associate each registered simulation node with a canonical `region` identifier and preserve backward compatibility when legacy nodes omit region metadata.

#### Scenario: Simulation node registers with explicit region
- **GIVEN** a running `mmo-director` instance
- **WHEN** a simulation node registers with `region = "eu-central"` and its initial spatial bounds
- **THEN** the Director SHALL store `region = "eu-central"` on the `RegisteredNode` entry
- **AND** region-scoped queries (`nodes_in_region("eu-central")`) SHALL include that node

#### Scenario: Simulation node registers without region metadata
- **GIVEN** a running `mmo-director` instance
- **WHEN** a simulation node registers without an explicit `region` field
- **THEN** the Director SHALL assign the configured default region identifier without rejecting the registration

---

### Requirement: Locality-First Gateway-to-Node Routing
The Edge Gateway SHALL prefer simulation nodes in its own local region when routing new or migrating sessions, falling back to healthy peer regions only when local-region capacity is unavailable.

#### Scenario: Local-region simulation node is healthy and available
- **GIVEN** an Edge Gateway running in `REGION = "us-east"`
- **AND** healthy simulation nodes exist in both `"us-east"` and `"eu-central"`
- **WHEN** the gateway resolves a target simulation node for an incoming client session
- **THEN** the gateway SHALL select a healthy node in `"us-east"`

#### Scenario: Local region has no healthy simulation capacity
- **GIVEN** an Edge Gateway running in `REGION = "us-east"`
- **AND** all simulation nodes in `"us-east"` are unreachable or above capacity threshold
- **WHEN** healthy simulation nodes exist in peer region `"eu-central"`
- **THEN** the gateway SHALL route the session to the lowest-load healthy peer-region node

---

### Requirement: Cross-Region Director Federation Sync
Directors deployed in distinct regions SHALL exchange periodic regional capacity and topology summaries asynchronously so each region maintains an up-to-date view of peer region availability without blocking simulation tick loops.

#### Scenario: Peer region summary updated asynchronously
- **GIVEN** a Director in `"us-east"` configured with peer Director `"eu-central"`
- **WHEN** `"eu-central"` publishes a regional capacity summary
- **THEN** `"us-east"` SHALL update its peer region routing table without acquiring blocking locks on active tick-loop hot paths

---

### Requirement: Declarative Multi-Region Kustomize Template
The repository SHALL provide a reusable Kustomize overlay template under `k8s/overlays/multi-region-template/` referencing `../../base` with a regional topology `ConfigMap` and namespace/label transformers.

#### Scenario: Multi-region template renders valid Kubernetes manifests
- **GIVEN** `k8s/overlays/multi-region-template/kustomization.yaml` and `region-config.yaml`
- **WHEN** an operator runs `kubectl kustomize k8s/overlays/multi-region-template`
- **THEN** Kustomize SHALL exit with status `0` and emit manifests with the regional namespace, `topology.mmo.io/region` labels, and `mmo-region-topology` `ConfigMap` attached
