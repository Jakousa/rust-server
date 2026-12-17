---
issue: "#277"
---
# Proposal: LiveOps Admin Control Plane & OpenTelemetry (OTLP) Distributed Tracing (#277)

**Metadata:** `issue: #277`

## Context & Motivation
Operating a live distributed MMO cluster requires end-to-end distributed trace visibility across `Gateway -> Node -> Director -> Storage` and an authenticated, auditable GM/LiveOps control plane to inspect spatial octree partitions, look up entities, manage player sessions, and safely intervene (split partitions, drain nodes) during incidents.

Currently, `mmo-core` exposes a Prometheus/health HTTP server (`TelemetryServer`) without distributed trace-context propagation primitives or structured LiveOps audit/action types.

## Scope
1. **Foundation Primitives (`crates/core/src/telemetry.rs`)**:
   - Add W3C `TraceContext` (`trace_id: u128`, `span_id: u64`, `trace_flags: u8`, `parse_traceparent`, `to_traceparent`, `new_root`, `child_span`) for propagating distributed trace context across gRPC metadata and entity migrations.
   - Add `AdminAction` (`InspectPartitions`, `LookupEntity`, `KickSession`, `BanAccount`, `ForcePartitionSplit`, `DrainNode`), `AdminAuditOutcome`, and `AdminAuditEvent` structured LiveOps audit types.
2. **Follow-on Implementation Phases (Tracked in #277)**:
   - Wire OpenTelemetry OTLP exporter and `TraceContext` gRPC/migration propagation across `crates/gateway`, `crates/node`, `crates/director`, and `crates/storage`.
   - Expose an RBAC-protected LiveOps Admin gRPC/HTTP API on `crates/director` and `crates/node`.
   - Provide an operator CLI (`mmo-admin`) / dashboard view consuming the LiveOps Admin API.

## Non-Goals
- Genre-specific GM commands (e.g., item spawning, quest state mutation) inside core crates; game-specific admin extensions belong in `crates/gameplay` or `crates/plugins/*`.
- Coupling `mmo-core` to heavyweight OTLP gRPC exporter SDKs; `mmo-core` provides zero-bloat W3C trace-context and audit primitives.
