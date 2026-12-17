//! Unified HTTP Telemetry Server providing Prometheus metrics scraping
//! and Kubernetes liveness (/healthz) and readiness (/ready) probing.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use serde::{Deserialize, Serialize};
use thiserror::Error;

static RECORDER_HANDLE: OnceLock<Result<PrometheusHandle, String>> = OnceLock::new();
static TRACE_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Telemetry initialization or runtime errors.
#[derive(Error, Debug)]
pub enum TelemetryError {
    #[error("Failed to initialize Prometheus recorder: {0}")]
    RecorderInit(String),
    #[error("Failed to bind telemetry HTTP server: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid W3C traceparent header: {0}")]
    InvalidTraceparent(String),
}

#[derive(Clone)]
struct AppState {
    handle: PrometheusHandle,
    ready: Arc<AtomicBool>,
    cert_hash: Arc<RwLock<Option<String>>>,
}

/// Unified administrative HTTP server hosting `/metrics`, `/healthz`, `/ready`, and `/cert-hash`.
#[derive(Clone)]
pub struct TelemetryServer {
    handle: PrometheusHandle,
    ready: Arc<AtomicBool>,
    cert_hash: Arc<RwLock<Option<String>>>,
}

impl TelemetryServer {
    /// Initializes or retrieves the singleton `TelemetryServer` with a global Prometheus recorder.
    ///
    /// Thread-safe and re-entrant: caches the `PrometheusHandle` across parallel unit tests
    /// to avoid `SetRecorderError` collisions.
    pub fn init() -> Result<Self, TelemetryError> {
        let handle_res = RECORDER_HANDLE.get_or_init(|| {
            PrometheusBuilder::new()
                .install_recorder()
                .map_err(|e| e.to_string())
        });

        let handle = handle_res
            .as_ref()
            .map_err(|e| TelemetryError::RecorderInit(e.clone()))?
            .clone();

        Ok(Self {
            handle,
            ready: Arc::new(AtomicBool::new(false)),
            cert_hash: Arc::new(RwLock::new(None)),
        })
    }

    /// Sets the active SHA-256 certificate fingerprint exposed via `GET /cert-hash`.
    pub fn set_cert_hash(&self, hash: impl Into<String>) {
        if let Ok(mut lock) = self.cert_hash.write() {
            *lock = Some(hash.into());
        }
    }

    /// Returns the currently configured certificate hash, if set.
    pub fn cert_hash(&self) -> Option<String> {
        self.cert_hash.read().ok().and_then(|lock| lock.clone())
    }

    /// Marks the service as ready to serve traffic (`/ready` returns 200).
    pub fn mark_ready(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }

    /// Marks the service as unready (`/ready` returns 503).
    pub fn mark_unready(&self) {
        self.ready.store(false, Ordering::SeqCst);
    }

    /// Returns `true` if the service is currently marked ready.
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    /// Renders current Prometheus metrics as text exposition.
    pub fn render_metrics(&self) -> String {
        self.handle.render()
    }

    /// Builds the `axum::Router` hosting `/metrics`, `/healthz`, `/ready`, and `/cert-hash`.
    pub fn router(&self) -> Router {
        let state = AppState {
            handle: self.handle.clone(),
            ready: Arc::clone(&self.ready),
            cert_hash: Arc::clone(&self.cert_hash),
        };

        Router::new()
            .route("/metrics", get(metrics_handler))
            .route("/healthz", get(healthz_handler))
            .route("/ready", get(ready_handler))
            .route("/cert-hash", get(cert_hash_handler))
            .with_state(state)
    }

    /// Spawns the background HTTP admin server listening on `addr`.
    pub fn spawn(&self, addr: SocketAddr) -> tokio::task::JoinHandle<()> {
        let router = self.router();
        tokio::spawn(async move {
            let listener = match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!(
                        "[Telemetry] Failed to bind admin HTTP listener on {}: {}",
                        addr, e
                    );
                    return;
                }
            };
            if let Err(e) = axum::serve(listener, router).await {
                eprintln!("[Telemetry] Admin HTTP server error: {}", e);
            }
        })
    }
}

async fn metrics_handler(State(state): State<AppState>) -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        state.handle.render(),
    )
}

async fn healthz_handler() -> impl IntoResponse {
    (StatusCode::OK, "OK")
}

async fn ready_handler(State(state): State<AppState>) -> impl IntoResponse {
    if state.ready.load(Ordering::SeqCst) {
        (StatusCode::OK, "READY")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "NOT_READY")
    }
}

async fn cert_hash_handler(State(state): State<AppState>) -> impl IntoResponse {
    let hash_opt = state.cert_hash.read().ok().and_then(|lock| lock.clone());
    match hash_opt {
        Some(hash) => (
            StatusCode::OK,
            [
                (axum::http::header::CONTENT_TYPE, "application/json"),
                (axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            serde_json::to_string(&serde_json::json!({ "cert_hash": hash })).unwrap_or_default(),
        )
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            [
                (axum::http::header::CONTENT_TYPE, "application/json"),
                (axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            serde_json::to_string(
                &serde_json::json!({ "error": "Certificate hash not configured" }),
            )
            .unwrap_or_default(),
        )
            .into_response(),
    }
}

/// W3C Trace Context (`traceparent`) for propagating distributed traces across
/// gRPC metadata and cross-node entity migrations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TraceContext {
    /// 128-bit globally unique trace identifier (must be non-zero).
    pub trace_id: u128,
    /// 64-bit span identifier within the trace (must be non-zero).
    pub span_id: u64,
    /// 8-bit W3C trace flags (`0x01` indicates sampled).
    pub trace_flags: u8,
}

impl TraceContext {
    /// Standard W3C HTTP/gRPC metadata header name for trace context propagation.
    pub const TRACEPARENT_HEADER: &'static str = "traceparent";

    /// Generates a new root `TraceContext` with sampled (`0x01`) trace flags.
    pub fn new_root() -> Self {
        let hi = next_nonzero_u64() as u128;
        let lo = next_nonzero_u64() as u128;
        let trace_id = (hi << 64) | lo;
        let span_id = next_nonzero_u64();
        Self {
            trace_id,
            span_id,
            trace_flags: 0x01,
        }
    }

    /// Derives a child span preserving `trace_id` and `trace_flags` with a fresh `span_id`.
    pub fn child_span(&self) -> Self {
        let mut span_id = next_nonzero_u64();
        if span_id == self.span_id {
            span_id = next_nonzero_u64();
        }
        Self {
            trace_id: self.trace_id,
            span_id,
            trace_flags: self.trace_flags,
        }
    }

    /// Returns `true` if the W3C sampled flag (`0x01`) is set.
    pub fn is_sampled(&self) -> bool {
        (self.trace_flags & 0x01) != 0
    }

    /// Returns a copy of this `TraceContext` with the sampled flag updated.
    pub fn with_sampled(mut self, sampled: bool) -> Self {
        if sampled {
            self.trace_flags |= 0x01;
        } else {
            self.trace_flags &= !0x01;
        }
        self
    }

    /// Formats this context as a W3C `traceparent` header (`00-<trace_id>-<span_id>-<flags>`).
    pub fn to_traceparent(&self) -> String {
        format!(
            "00-{:032x}-{:016x}-{:02x}",
            self.trace_id, self.span_id, self.trace_flags
        )
    }

    /// Parses a W3C `traceparent` header (`<version>-<trace_id>-<span_id>-<flags>`).
    pub fn parse_traceparent(header: &str) -> Result<Self, TelemetryError> {
        let trimmed = header.trim();
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() < 4 {
            return Err(TelemetryError::InvalidTraceparent(
                "expected at least 4 '-' separated fields".to_string(),
            ));
        }

        let version = parts[0];
        if version.len() != 2 || !is_lower_hex(version) {
            return Err(TelemetryError::InvalidTraceparent(
                "version must be 2 lowercase hex characters".to_string(),
            ));
        }
        if version == "ff" {
            return Err(TelemetryError::InvalidTraceparent(
                "version 'ff' is reserved and invalid".to_string(),
            ));
        }
        if version == "00" && parts.len() != 4 {
            return Err(TelemetryError::InvalidTraceparent(
                "version '00' must have exactly 4 fields".to_string(),
            ));
        }

        let trace_id_hex = parts[1];
        if trace_id_hex.len() != 32 || !is_lower_hex(trace_id_hex) {
            return Err(TelemetryError::InvalidTraceparent(
                "trace-id must be 32 lowercase hex characters".to_string(),
            ));
        }
        let trace_id = u128::from_str_radix(trace_id_hex, 16)
            .map_err(|e| TelemetryError::InvalidTraceparent(e.to_string()))?;
        if trace_id == 0 {
            return Err(TelemetryError::InvalidTraceparent(
                "trace-id must not be all zeros".to_string(),
            ));
        }

        let span_id_hex = parts[2];
        if span_id_hex.len() != 16 || !is_lower_hex(span_id_hex) {
            return Err(TelemetryError::InvalidTraceparent(
                "parent-id must be 16 lowercase hex characters".to_string(),
            ));
        }
        let span_id = u64::from_str_radix(span_id_hex, 16)
            .map_err(|e| TelemetryError::InvalidTraceparent(e.to_string()))?;
        if span_id == 0 {
            return Err(TelemetryError::InvalidTraceparent(
                "parent-id must not be all zeros".to_string(),
            ));
        }

        let flags_hex = parts[3];
        if flags_hex.len() != 2 || !is_lower_hex(flags_hex) {
            return Err(TelemetryError::InvalidTraceparent(
                "trace-flags must be 2 lowercase hex characters".to_string(),
            ));
        }
        let trace_flags = u8::from_str_radix(flags_hex, 16)
            .map_err(|e| TelemetryError::InvalidTraceparent(e.to_string()))?;

        Ok(Self {
            trace_id,
            span_id,
            trace_flags,
        })
    }
}

fn is_lower_hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn next_nonzero_u64() -> u64 {
    let seq = TRACE_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(seq);
    hasher.write_u64(nanos);
    let val = hasher.finish() ^ seq.rotate_left(17);
    if val == 0 {
        1
    } else {
        val
    }
}

/// Genre-agnostic LiveOps administrative actions exposed by the control plane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdminAction {
    /// Inspect active octree partitions and spatial load distribution.
    InspectPartitions,
    /// Look up an entity's authoritative node, partition, and metadata by GUID.
    LookupEntity { entity_guid: u64 },
    /// Forcibly disconnect an active client session.
    KickSession { session_id: u64, reason: String },
    /// Ban an account from authenticating into the cluster.
    BanAccount {
        account_id: String,
        reason: String,
        duration_secs: Option<u64>,
    },
    /// Force an octree partition split on a target node.
    ForcePartitionSplit { node_id: String, partition_id: u64 },
    /// Gracefully drain entities and sessions from a target node.
    DrainNode { node_id: String },
}

impl AdminAction {
    /// Returns a canonical snake_case identifier for metrics and audit logs.
    pub fn action_name(&self) -> &'static str {
        match self {
            Self::InspectPartitions => "inspect_partitions",
            Self::LookupEntity { .. } => "lookup_entity",
            Self::KickSession { .. } => "kick_session",
            Self::BanAccount { .. } => "ban_account",
            Self::ForcePartitionSplit { .. } => "force_partition_split",
            Self::DrainNode { .. } => "drain_node",
        }
    }

    /// Returns `true` if the action mutates cluster, session, or account state.
    pub fn is_mutating(&self) -> bool {
        !matches!(self, Self::InspectPartitions | Self::LookupEntity { .. })
    }
}

/// Outcome of an audited LiveOps administrative action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdminAuditOutcome {
    /// Action was authorized and completed successfully.
    Succeeded,
    /// Action was rejected due to insufficient RBAC permissions.
    Denied { reason: String },
    /// Action was authorized but failed during execution.
    Failed { error: String },
}

/// Structured audit event emitted for every LiveOps control plane request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminAuditEvent {
    /// Unix epoch timestamp in milliseconds when the event was recorded.
    pub timestamp_ms: u64,
    /// Authenticated operator identity (e.g., JWT `sub` or mTLS SPIFFE ID).
    pub actor_id: String,
    /// RBAC role authorizing the operator.
    pub actor_role: String,
    /// The administrative action requested.
    pub action: AdminAction,
    /// Distributed W3C trace context associated with the request.
    pub trace_context: TraceContext,
    /// Execution or authorization outcome.
    pub outcome: AdminAuditOutcome,
}

impl AdminAuditEvent {
    /// Constructs a new `AdminAuditEvent` stamped with the current Unix epoch milliseconds.
    pub fn new(
        actor_id: impl Into<String>,
        actor_role: impl Into<String>,
        action: AdminAction,
        trace_context: TraceContext,
        outcome: AdminAuditOutcome,
    ) -> Self {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            timestamp_ms,
            actor_id: actor_id.into(),
            actor_role: actor_role.into(),
            action,
            trace_context,
            outcome,
        }
    }

    /// Serializes the audit event as a single-line JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn test_telemetry_cert_hash_endpoint() {
        let server = TelemetryServer::init().unwrap();
        let router = server.router();

        // 1. Initial GET /cert-hash without set_cert_hash should return 404 NOT_FOUND
        let req = Request::builder()
            .uri("/cert-hash")
            .body(Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            resp.headers()
                .get(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "*"
        );

        // 2. Set certificate hash and verify 200 OK + JSON body + CORS
        let expected_hash = "12:34:56:78:90:ab:cd:ef";
        server.set_cert_hash(expected_hash);
        assert_eq!(server.cert_hash(), Some(expected_hash.to_string()));

        let req = Request::builder()
            .uri("/cert-hash")
            .body(Body::empty())
            .unwrap();
        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "*"
        );

        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["cert_hash"], expected_hash);
    }

    #[tokio::test]
    async fn test_telemetry_healthz_and_ready_transitions() {
        let server = TelemetryServer::init().unwrap();
        assert!(!server.is_ready());

        let router = server.router();

        // 1. Healthz should return 200 OK
        let req = Request::builder()
            .uri("/healthz")
            .body(Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 2. Ready should initially return 503 Service Unavailable
        let req = Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        // 3. Mark ready -> Ready should return 200 OK
        server.mark_ready();
        assert!(server.is_ready());
        let req = Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 4. Mark unready -> Ready should return 503 again
        server.mark_unready();
        assert!(!server.is_ready());
        let req = Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn test_telemetry_metrics_render() {
        let server = TelemetryServer::init().unwrap();

        // Increment a test counter
        metrics::counter!("mmo_test_sample_counter_total").increment(42);

        let router = server.router();
        let req = Request::builder()
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("mmo_test_sample_counter_total"));
        assert!(body.contains("42"));
    }

    #[test]
    fn test_trace_context_root_child_and_roundtrip() {
        let root = TraceContext::new_root();
        assert_ne!(root.trace_id, 0);
        assert_ne!(root.span_id, 0);
        assert!(root.is_sampled());

        let child = root.child_span();
        assert_eq!(child.trace_id, root.trace_id);
        assert_eq!(child.trace_flags, root.trace_flags);
        assert_ne!(child.span_id, 0);
        assert_ne!(child.span_id, root.span_id);

        let header = child.to_traceparent();
        assert_eq!(header.len(), 55);
        assert!(header.starts_with("00-"));

        let parsed = TraceContext::parse_traceparent(&header).expect("valid traceparent");
        assert_eq!(parsed, child);
    }

    #[test]
    fn test_trace_context_sampling_flag_toggle() {
        let unsampled = TraceContext::new_root().with_sampled(false);
        assert!(!unsampled.is_sampled());
        assert!(unsampled.to_traceparent().ends_with("-00"));

        let sampled = unsampled.with_sampled(true);
        assert!(sampled.is_sampled());
        assert!(sampled.to_traceparent().ends_with("-01"));
    }

    #[test]
    fn test_trace_context_parse_rejects_invalid_headers() {
        let valid_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
        let valid_span = "00f067aa0ba902b7";

        // Known valid vector
        let parsed = TraceContext::parse_traceparent(&format!("00-{valid_trace}-{valid_span}-01"))
            .expect("valid W3C vector");
        assert_eq!(parsed.trace_id, 0x4bf9_2f35_77b3_4da6_a3ce_929d_0e0e_4736);
        assert_eq!(parsed.span_id, 0x00f0_67aa_0ba9_02b7);
        assert_eq!(parsed.trace_flags, 1);

        // Wrong segment count
        assert!(TraceContext::parse_traceparent("00-abc-def").is_err());
        assert!(TraceContext::parse_traceparent(&format!(
            "00-{valid_trace}-{valid_span}-01-extra"
        ))
        .is_err());

        // Reserved version ff
        assert!(
            TraceContext::parse_traceparent(&format!("ff-{valid_trace}-{valid_span}-01")).is_err()
        );

        // Uppercase hex rejected per W3C spec
        assert!(TraceContext::parse_traceparent(&format!(
            "00-{}-{valid_span}-01",
            valid_trace.to_uppercase()
        ))
        .is_err());

        // All-zero trace_id or span_id rejected
        assert!(TraceContext::parse_traceparent(&format!(
            "00-00000000000000000000000000000000-{valid_span}-01"
        ))
        .is_err());
        assert!(
            TraceContext::parse_traceparent(&format!("00-{valid_trace}-0000000000000000-01"))
                .is_err()
        );
    }

    #[test]
    fn test_admin_action_classification_and_audit_event() {
        let read_actions = [
            AdminAction::InspectPartitions,
            AdminAction::LookupEntity { entity_guid: 99 },
        ];
        for action in &read_actions {
            assert!(!action.is_mutating());
        }

        let mutating_actions = [
            AdminAction::KickSession {
                session_id: 7,
                reason: "AFK".to_string(),
            },
            AdminAction::BanAccount {
                account_id: "acct-42".to_string(),
                reason: "exploit".to_string(),
                duration_secs: Some(86_400),
            },
            AdminAction::ForcePartitionSplit {
                node_id: "node-1".to_string(),
                partition_id: 3,
            },
            AdminAction::DrainNode {
                node_id: "node-2".to_string(),
            },
        ];
        for action in &mutating_actions {
            assert!(action.is_mutating());
        }

        assert_eq!(
            AdminAction::InspectPartitions.action_name(),
            "inspect_partitions"
        );
        assert_eq!(
            AdminAction::DrainNode {
                node_id: "n1".to_string()
            }
            .action_name(),
            "drain_node"
        );

        let trace = TraceContext::new_root();
        let event = AdminAuditEvent::new(
            "spiffe://mmo.local/ops/alice",
            "liveops-admin",
            AdminAction::ForcePartitionSplit {
                node_id: "node-1".to_string(),
                partition_id: 12,
            },
            trace,
            AdminAuditOutcome::Succeeded,
        );
        assert!(event.timestamp_ms > 0);
        let json = event.to_json().expect("serialize audit event");
        let roundtrip: AdminAuditEvent =
            serde_json::from_str(&json).expect("deserialize audit event");
        assert_eq!(roundtrip, event);
    }
}
