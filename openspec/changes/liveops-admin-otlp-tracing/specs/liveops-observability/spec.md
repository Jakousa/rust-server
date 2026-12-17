## ADDED Requirements

### Requirement: W3C Trace Context Propagation
`mmo-core::telemetry::TraceContext` SHALL represent a W3C Trace Context (`trace_id: u128`, `span_id: u64`, `trace_flags: u8`) and SHALL support `new_root`, `child_span`, `to_traceparent`, and `parse_traceparent` for propagating distributed traces across gRPC metadata and entity migrations.

#### Scenario: Creating a root trace and deriving a child span
- **WHEN** `TraceContext::new_root()` is called
- **THEN** a `TraceContext` with non-zero `trace_id` and non-zero `span_id` is returned
- **AND** calling `child_span()` returns a `TraceContext` with the same `trace_id` and `trace_flags` and a new non-zero `span_id` distinct from the parent `span_id`

#### Scenario: Round-tripping W3C traceparent headers
- **WHEN** `to_traceparent()` is called on a valid `TraceContext` and passed to `TraceContext::parse_traceparent`
- **THEN** `parse_traceparent` returns an identical `TraceContext`
- **AND** invalid headers (wrong segment count, uppercase hex, version `ff`, all-zero `trace_id` or `span_id`) are rejected with `TelemetryError::InvalidTraceparent`

### Requirement: Structured LiveOps Admin Actions and Audit Events
`mmo-core::telemetry` SHALL define `AdminAction` (`InspectPartitions`, `LookupEntity`, `KickSession`, `BanAccount`, `ForcePartitionSplit`, `DrainNode`), `AdminAuditOutcome`, and `AdminAuditEvent` as genre-agnostic, serializable audit primitives.

#### Scenario: Recording a LiveOps admin audit event
- **WHEN** an `AdminAuditEvent` is constructed for an `AdminAction` with an `actor_id`, `actor_role`, `TraceContext`, and `AdminAuditOutcome`
- **THEN** it captures a non-zero `timestamp_ms`, classifies whether the action is mutating via `AdminAction::is_mutating()`, and serializes cleanly to JSON
