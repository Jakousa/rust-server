# Design: LiveOps Admin Control Plane & OTLP Distributed Tracing

## Architecture Overview
The LiveOps & OTLP observability architecture spans four layers while preserving `mmo-core`'s `#![forbid(unsafe_code)]` and genre-agnostic invariants:

1. **W3C Trace Context (`mmo-core::telemetry::TraceContext`)**:
   - Represents a W3C Trace Context (`version = 00`, 128-bit `trace_id`, 64-bit `span_id`, 8-bit `trace_flags`).
   - Serializes to and parses from the standard `traceparent` header format (`00-{32-hex}-{16-hex}-{2-hex}`), rejecting all-zero `trace_id`/`span_id`, uppercase hex, invalid lengths, and version `ff`.
   - Supports lock-free root creation (`new_root`) and child span derivation (`child_span`) without external RNG dependencies, enabling propagation across `tonic` gRPC metadata and `EntityMigration` payloads.

2. **Structured LiveOps Audit & Action Types (`mmo-core::telemetry`)**:
   - `AdminAction` enumerates the six genre-agnostic cluster operations: `InspectPartitions`, `LookupEntity`, `KickSession`, `BanAccount`, `ForcePartitionSplit`, and `DrainNode`.
   - `AdminAuditEvent` pairs each action with `timestamp_ms`, `actor_id`, `actor_role`, `TraceContext`, and `AdminAuditOutcome` (`Succeeded`, `Denied`, `Failed`) for immutable JSON/tracing audit logging.

3. **Downstream Service Integration (Subsequent Phases of #277)**:
   - **Gateway / Node / Director / Storage**: Extract/inject `TraceContext` on gRPC metadata (`traceparent`) and entity handoff messages, exporting spans via OTLP.
   - **RBAC Enforcement**: Validate operator JWT/mTLS claims before executing `AdminAction`s and emit `AdminAuditEvent` regardless of outcome.
   - **Operator Tooling**: `mmo-admin` CLI and web operator view query the Director/Node admin endpoints.
