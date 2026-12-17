## 1. OpenSpec & Foundation Primitives (#277)
- [x] 1.1 Scaffold `openspec/changes/liveops-admin-otlp-tracing` and author `proposal.md` (`issue: "#277"`), `design.md`, `specs/liveops-observability/spec.md`, and `tasks.md`.
- [x] 1.2 Implement W3C `TraceContext` (`trace_id`, `span_id`, `trace_flags`, `parse_traceparent`, `to_traceparent`, `new_root`, `child_span`) in `crates/core/src/telemetry.rs` and re-export from `crates/core/src/lib.rs`.
- [x] 1.3 Implement `AdminAction`, `AdminAuditOutcome`, and `AdminAuditEvent` structured LiveOps audit types in `crates/core/src/telemetry.rs` with comprehensive unit tests.

## 2. Distributed OTLP Tracing & Admin API Integration (Follow-on)
- [ ] 2.1 Integrate OTLP trace exporter and `TraceContext` propagation across `crates/gateway`, `crates/node`, `crates/director`, and `crates/storage`.
- [ ] 2.2 Expose RBAC-protected LiveOps Admin gRPC/HTTP endpoints on `crates/director` and `crates/node`.
- [ ] 2.3 Add `mmo-admin` CLI / operator dashboard view consuming the LiveOps Admin API.
