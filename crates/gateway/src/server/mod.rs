//! Edge Gateway Server and Packet Dispatcher.
//!
//! Handles client connection listening, binary packet framing via FlatBuffers /
//! `shardspan_schema::client::ClientPacket::decode_frame`, extracting acting GUIDs / session IDs,
//! and dynamically dispatching packets to authoritative simulation nodes via `SessionRouter`.

pub mod auth_handshake;
pub mod dispatcher;
pub mod grpc;
pub mod intercept;
pub mod sink;

pub use auth_handshake::*;
pub use dispatcher::*;
pub use grpc::*;
pub use intercept::*;
pub use sink::*;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use dashmap::DashMap;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use shardspan_core::guid::Guid;
use shardspan_schema::client::{ClientCodecError, ClientPacket};
use shardspan_schema::cluster::director_service_client::DirectorServiceClient;
use shardspan_schema::cluster::{GatewayHeartbeatRequest, RegisterGatewayRequest};
use shardspan_storage::cache::{SessionCacheBackend, SessionData};
use shardspan_storage::db::StorageError;

use crate::backhaul::BackhaulPool;
use crate::interceptor::EdgePacketInterceptor;
use crate::marketplace::GatewayMarketplaceService;
use crate::quic::{create_quic_server, generate_self_signed_cert, QuicTransportError};
use crate::router::{PartitionRoute, SessionRouter};
use crate::social::GatewaySubscriptionManager;

/// Converts protobuf partition assignments from Director into validated `PartitionRoute` entries,
/// skipping assignments with missing/non-finite/inverted bounds or empty node addresses.
fn parse_proto_partitions(
    proto_partitions: &[shardspan_schema::cluster::PartitionAssignment],
) -> Vec<PartitionRoute> {
    proto_partitions
        .iter()
        .filter_map(|p| {
            let bbox = p.bounds.as_ref()?;
            let min = bbox.min.as_ref()?;
            let max = bbox.max.as_ref()?;
            if !min.x.is_finite()
                || !min.y.is_finite()
                || !min.z.is_finite()
                || !max.x.is_finite()
                || !max.y.is_finite()
                || !max.z.is_finite()
                || min.x > max.x
                || min.y > max.y
                || min.z > max.z
            {
                return None;
            }
            let trimmed = p.node_address.trim();
            if trimmed.is_empty() {
                return None;
            }
            Some(PartitionRoute {
                bounds: shardspan_core::BoundingBox3D::new(
                    (min.x, min.y, min.z),
                    (max.x, max.y, max.z),
                ),
                node_id: p.node_id,
                node_address: trimmed.to_string(),
            })
        })
        .collect()
}

#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("Packet codec error: {0}")]
    Codec(#[from] ClientCodecError),

    #[error("No authoritative route found for session {session_id}, guid: {guid:?}")]
    NoRouteFound { session_id: u64, guid: Option<Guid> },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Storage error: {0}")]
    Storage(#[from] StorageError),

    #[error("QUIC transport error: {0}")]
    Quic(#[from] QuicTransportError),

    #[error("Certificate error: {0}")]
    Certificate(#[from] rcgen::Error),

    #[error("Session {0} not found")]
    SessionNotFound(u64),

    #[error("Router lock poisoned")]
    LockPoisoned,

    #[error("Identity mismatch: packet acting GUID {actual:?} does not match session {session_id} authenticated GUID {expected:?}")]
    IdentityMismatch {
        session_id: u64,
        expected: Guid,
        actual: Guid,
    },

    #[error("Authentication error: {0}")]
    Auth(#[from] crate::auth::AuthError),
}

/// Represents a client packet that has been resolved and routed to an authoritative simulation node.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutedPacket {
    /// Client transport session ID.
    pub session_id: u64,
    /// Acting player/entity GUID extracted from packet, if present.
    pub guid: Option<Guid>,
    /// Destination authoritative simulation node network address (e.g. "127.0.0.1:50051").
    pub node_address: String,
    /// Authoritative gateway session epoch.
    pub session_epoch: u64,
    /// The decoded client packet.
    pub packet: ClientPacket,
}

impl RoutedPacket {
    pub fn is_movement(&self) -> bool {
        matches!(self.packet, ClientPacket::Movement(_))
    }

    pub fn is_interaction(&self) -> bool {
        matches!(self.packet, ClientPacket::Interaction(_))
    }
}

/// Gateway server managing connection lifecycles, streaming packet framing,
/// dynamic routing to authoritative simulation nodes, and optional distributed session caching.
pub struct GatewayServer {
    router: Arc<SessionRouter>,
    dispatcher: PacketDispatcher,
    session_counter: Arc<AtomicU64>,
    packet_tx: Option<mpsc::Sender<RoutedPacket>>,
    cache: Option<Arc<dyn SessionCacheBackend>>,
    social_bus: Option<Arc<dyn shardspan_storage::SocialBus>>,
    session_sinks: Arc<DashMap<u64, SessionSink>>,
    backhaul_pool: Arc<BackhaulPool>,
    authenticator: Option<Arc<crate::auth::EdgeAuthenticator>>,
    default_node_address: Option<String>,
    subscription_manager: Arc<GatewaySubscriptionManager>,
    interceptors: Vec<Arc<dyn EdgePacketInterceptor>>,
    active_bus_subscriptions: Arc<DashMap<String, tokio::task::JoinHandle<()>>>,
    handshake_timeout: Option<Duration>,
    connection_semaphore: Option<Arc<tokio::sync::Semaphore>>,
}

impl GatewayServer {
    /// Creates a new `GatewayServer` with the given routing table.
    pub fn new(router: Arc<SessionRouter>) -> Self {
        metrics::gauge!("mmo_gateway_active_sessions").set(0.0);
        let dispatcher = PacketDispatcher::new(router.clone());
        Self {
            router,
            dispatcher,
            session_counter: Arc::new(AtomicU64::new(1)),
            packet_tx: None,
            cache: None,
            social_bus: None,
            session_sinks: Arc::new(DashMap::new()),
            backhaul_pool: Arc::new(BackhaulPool::new(10000)),
            authenticator: None,
            default_node_address: None,
            subscription_manager: Arc::new(GatewaySubscriptionManager::new()),
            interceptors: Vec::new(),
            active_bus_subscriptions: Arc::new(DashMap::new()),
            handshake_timeout: None,
            connection_semaphore: None,
        }
    }

    /// Creates a new `GatewayServer` that emits all routed packets into an `mpsc::Sender`.
    pub fn with_packet_channel(
        router: Arc<SessionRouter>,
        packet_tx: mpsc::Sender<RoutedPacket>,
    ) -> Self {
        metrics::gauge!("mmo_gateway_active_sessions").set(0.0);
        let dispatcher = PacketDispatcher::new(router.clone());
        Self {
            router,
            dispatcher,
            session_counter: Arc::new(AtomicU64::new(1)),
            packet_tx: Some(packet_tx),
            cache: None,
            social_bus: None,
            session_sinks: Arc::new(DashMap::new()),
            backhaul_pool: Arc::new(BackhaulPool::new(10000)),
            authenticator: None,
            default_node_address: None,
            subscription_manager: Arc::new(GatewaySubscriptionManager::new()),
            interceptors: Vec::new(),
            active_bus_subscriptions: Arc::new(DashMap::new()),
            handshake_timeout: None,
            connection_semaphore: None,
        }
    }

    /// Configures an edge authenticator for admission control and identity verification.
    pub fn with_authenticator(
        mut self,
        authenticator: Arc<crate::auth::EdgeAuthenticator>,
    ) -> Self {
        self.authenticator = Some(authenticator);
        self
    }

    /// Sets a default simulation node address for initial session assignment when no director is available.
    pub fn with_default_node_address(mut self, node_address: impl Into<String>) -> Self {
        self.default_node_address = Some(node_address.into());
        self
    }

    /// Accesses the edge authenticator, if configured.
    pub fn authenticator(&self) -> Option<&Arc<crate::auth::EdgeAuthenticator>> {
        self.authenticator.as_ref()
    }

    /// Accesses the default simulation node address, if configured.
    pub fn default_node_address(&self) -> Option<&str> {
        self.default_node_address.as_deref()
    }

    /// Sets an unauthenticated handshake timeout (default: 10 seconds) for Slowloris mitigation.
    pub fn with_handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = Some(timeout);
        self
    }

    /// Returns the configured unauthenticated handshake timeout (defaults to 10 seconds).
    pub fn handshake_timeout(&self) -> Duration {
        self.handshake_timeout.unwrap_or(Duration::from_secs(10))
    }

    /// Resolves the destination simulation node address for a player during initial authentication or handover.
    pub async fn resolve_initial_node(&self, guid: Guid) -> Result<String, GatewayError> {
        auth_handshake::resolve_initial_node(
            &self.router,
            self.cache.as_ref(),
            self.default_node_address.as_deref(),
            guid,
        )
        .await
    }

    /// Accesses the persistent backhaul connection pool.
    pub fn backhaul_pool(&self) -> &Arc<BackhaulPool> {
        &self.backhaul_pool
    }

    /// Sets an optional distributed session cache backend.
    pub fn with_cache(mut self, cache: Arc<dyn SessionCacheBackend>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Sets a shared connection semaphore applied across TCP, WebTransport, and WebSocket accepts.
    pub fn with_connection_semaphore(
        mut self,
        connection_semaphore: Arc<tokio::sync::Semaphore>,
    ) -> Self {
        self.connection_semaphore = Some(connection_semaphore);
        self
    }

    /// Sets an optional social pub/sub message bus backend.
    pub fn with_social_bus(mut self, social_bus: Arc<dyn shardspan_storage::SocialBus>) -> Self {
        self.social_bus = Some(social_bus);
        self
    }

    /// Accesses the social bus, if configured.
    pub fn social_bus(&self) -> Option<&Arc<dyn shardspan_storage::SocialBus>> {
        self.social_bus.as_ref()
    }

    /// Publishes a chat message to the social bus.
    pub async fn dispatch_chat(
        &self,
        message: shardspan_storage::ChatMessage,
    ) -> Result<(), shardspan_storage::SocialBusError> {
        if let Some(bus) = &self.social_bus {
            let topic = match message.channel {
                shardspan_storage::ChatChannel::Global => "chat:global".to_string(),
                shardspan_storage::ChatChannel::Area => "chat:area".to_string(),
                shardspan_storage::ChatChannel::Guild => {
                    format!("chat:guild:{}", message.target_guid.unwrap_or(0))
                }
                shardspan_storage::ChatChannel::Party => {
                    format!("chat:party:{}", message.target_guid.unwrap_or(0))
                }
                shardspan_storage::ChatChannel::Whisper => {
                    format!("whisper:{}", message.target_guid.unwrap_or(0))
                }
            };
            bus.publish(&topic, &shardspan_storage::SocialEnvelope::Chat(message))
                .await?;
        }
        Ok(())
    }

    /// Accesses the underlying `SessionRouter`.
    pub fn router(&self) -> &Arc<SessionRouter> {
        &self.router
    }

    /// Configures a custom gateway subscription manager.
    pub fn with_subscription_manager(
        mut self,
        subscription_manager: Arc<GatewaySubscriptionManager>,
    ) -> Self {
        self.subscription_manager = subscription_manager;
        self
    }

    /// Configures an asynchronous marketplace service operating at the edge gateway.
    pub fn with_marketplace(mut self, marketplace_service: Arc<GatewayMarketplaceService>) -> Self {
        self.interceptors.push(marketplace_service);
        self
    }

    /// Registers a generic edge packet interceptor consulted before packets are routed to nodes.
    pub fn with_interceptor(mut self, interceptor: Arc<dyn EdgePacketInterceptor>) -> Self {
        self.interceptors.push(interceptor);
        self
    }

    /// Accesses the gateway subscription manager.
    pub fn subscription_manager(&self) -> &Arc<GatewaySubscriptionManager> {
        &self.subscription_manager
    }

    /// Constructs a `GatewayInterceptHandler` capturing current routing, subscription, and marketplace services.
    pub fn intercept_handler(&self) -> GatewayInterceptHandler {
        GatewayInterceptHandler {
            router: self.router.clone(),
            subscription_manager: self.subscription_manager.clone(),
            interceptors: self.interceptors.clone(),
            social_bus: self.social_bus.clone(),
            session_sinks: self.session_sinks.clone(),
            active_bus_subscriptions: self.active_bus_subscriptions.clone(),
        }
    }

    /// Creates a [`GatewayServiceImpl`] backed by this server's routing table and session sinks.
    pub fn create_service(&self) -> GatewayServiceImpl {
        GatewayServiceImpl::with_sinks(Arc::clone(&self.router), Arc::clone(&self.session_sinks))
    }

    /// Spawns a background task registering this gateway with the Director and emitting periodic heartbeats.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_heartbeat_loop(
        director_addr: String,
        gateway_id: String,
        region: String,
        listen_addr: String,
        grpc_addr: String,
        probe_addr: String,
        capacity: u32,
        session_sinks: Arc<DashMap<u64, SessionSink>>,
    ) -> tokio::task::JoinHandle<()> {
        Self::spawn_heartbeat_loop_with_router(
            director_addr,
            gateway_id,
            region,
            listen_addr,
            grpc_addr,
            probe_addr,
            capacity,
            session_sinks,
            None,
        )
    }

    /// Spawns a background task registering this gateway with the Director, emitting periodic
    /// heartbeats, and synchronizing cluster topology partitions into `router` when provided.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_heartbeat_loop_with_router(
        director_addr: String,
        gateway_id: String,
        region: String,
        listen_addr: String,
        grpc_addr: String,
        probe_addr: String,
        capacity: u32,
        session_sinks: Arc<DashMap<u64, SessionSink>>,
        router: Option<Arc<SessionRouter>>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let director_endpoint =
                if director_addr.starts_with("http://") || director_addr.starts_with("https://") {
                    director_addr
                } else {
                    format!("http://{director_addr}")
                };

            let mut client = None;
            let mut attempts = 0;
            while client.is_none() && attempts < 10 {
                match DirectorServiceClient::connect(director_endpoint.clone()).await {
                    Ok(c) => client = Some(c),
                    Err(_) => {
                        attempts += 1;
                        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
                    }
                }
            }

            let mut client = match client {
                Some(c) => c,
                None => {
                    eprintln!("[Gateway] Failed to connect to Director at {director_endpoint}");
                    return;
                }
            };

            let reg_req = RegisterGatewayRequest {
                gateway_id: gateway_id.clone(),
                region,
                listen_addr,
                grpc_addr,
                probe_addr,
                capacity,
            };

            let mut interval_ms = 1000;
            if let Ok(res) = client.register_gateway(reg_req.clone()).await {
                interval_ms = res.into_inner().heartbeat_interval_ms.max(200);
            }

            let mut hb_interval =
                tokio::time::interval(tokio::time::Duration::from_millis(interval_ms));
            hb_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

            loop {
                hb_interval.tick().await;
                let active = session_sinks.len() as u32;
                let hb = GatewayHeartbeatRequest {
                    gateway_id: gateway_id.clone(),
                    active_sessions: active,
                    cpu_percent: 0.0,
                    memory_percent: 0.0,
                    timestamp_ms: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                };
                match client.gateway_heartbeat(hb).await {
                    Ok(resp) => {
                        let inner = resp.into_inner();
                        if !inner.acknowledged {
                            if let Ok(res) = client.register_gateway(reg_req.clone()).await {
                                let next_ms = res.into_inner().heartbeat_interval_ms.max(200);
                                if next_ms != interval_ms {
                                    interval_ms = next_ms;
                                    hb_interval = tokio::time::interval(
                                        tokio::time::Duration::from_millis(interval_ms),
                                    );
                                    hb_interval.set_missed_tick_behavior(
                                        tokio::time::MissedTickBehavior::Delay,
                                    );
                                    hb_interval.tick().await;
                                }
                            }
                            continue;
                        }
                        if let Some(ref r) = router {
                            let routes = parse_proto_partitions(&inner.partitions);
                            if !routes.is_empty() || inner.partitions.is_empty() {
                                r.update_topology_partitions(inner.topology_epoch, routes);
                            }
                        }
                    }
                    Err(_) => {
                        // Try reconnecting next loop
                        if let Ok(mut c) =
                            DirectorServiceClient::connect(director_endpoint.clone()).await
                        {
                            let _ = c.register_gateway(reg_req.clone()).await;
                            client = c;
                        }
                    }
                }
            }
        })
    }

    /// Executes the orderly gateway draining sequence upon receiving a termination signal:
    /// 1. Marks telemetry readiness probe unready (`telemetry.mark_unready()`).
    /// 2. Aborts the background Director heartbeat task to prevent re-registration races.
    /// 3. Invokes Director's `DeregisterGateway` RPC with a bounded 2-second timeout.
    /// 4. Waits up to `drain_grace_period` for active client sessions to drain in-flight writes,
    ///    then closes all remaining session sinks and pub/sub subscriptions.
    pub async fn drain_and_shutdown(
        &self,
        telemetry: &shardspan_core::TelemetryServer,
        heartbeat_handle: Option<tokio::task::JoinHandle<()>>,
        director_addr: &str,
        gateway_id: &str,
        drain_grace_period: Duration,
    ) -> usize {
        telemetry.mark_unready();
        if let Some(hb) = heartbeat_handle {
            hb.abort();
        }

        let endpoint =
            if director_addr.starts_with("http://") || director_addr.starts_with("https://") {
                director_addr.to_string()
            } else {
                format!("http://{director_addr}")
            };
        let gw_id = gateway_id.to_string();

        let dereg_res: Result<Result<_, String>, _> =
            tokio::time::timeout(Duration::from_secs(2), async move {
                let mut client = DirectorServiceClient::connect(endpoint)
                    .await
                    .map_err(|e| e.to_string())?;
                client
                    .deregister_gateway(shardspan_schema::cluster::DeregisterGatewayRequest {
                        gateway_id: gw_id,
                    })
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;

        match dereg_res {
            Ok(Ok(resp)) => {
                println!(
                    "[Gateway] Deregistered '{gateway_id}' from Director (success={})",
                    resp.into_inner().success
                );
            }
            Ok(Err(e)) => {
                eprintln!(
                    "[Gateway] Director deregistration failed (proceeding with shutdown): {e}"
                );
            }
            Err(_) => {
                eprintln!(
                    "[Gateway] Director deregistration timed out after 2s (proceeding with shutdown)"
                );
            }
        }

        if !self.session_sinks.is_empty() && !drain_grace_period.is_zero() {
            tokio::time::sleep(drain_grace_period).await;
        }

        let closed_sinks = self.session_sinks.len();
        self.session_sinks.clear();
        metrics::gauge!("mmo_gateway_active_sessions").set(0.0);

        for entry in self.active_bus_subscriptions.iter() {
            entry.value().abort();
        }
        self.active_bus_subscriptions.clear();

        closed_sinks
    }

    /// Accesses the session sinks map.
    pub fn session_sinks(&self) -> Arc<DashMap<u64, SessionSink>> {
        Arc::clone(&self.session_sinks)
    }

    /// Accesses the packet dispatcher.
    pub fn dispatcher(&self) -> &PacketDispatcher {
        &self.dispatcher
    }

    /// Accesses the session cache backend, if configured.
    pub fn cache(&self) -> Option<&Arc<dyn SessionCacheBackend>> {
        self.cache.as_ref()
    }

    /// Generates the next monotonic unique session ID.
    pub fn next_session_id(&self) -> u64 {
        self.session_counter.fetch_add(1, Ordering::Relaxed)
    }

    /// Registers a session in the gateway routing table.
    pub fn register_session(
        &self,
        session_id: u64,
        guid: Guid,
        node_address: String,
    ) -> Result<(), GatewayError> {
        self.router.register_session(session_id, guid, node_address);
        Ok(())
    }

    /// Registers a fallback route for a session in the gateway routing table.
    pub fn register_session_fallback(
        &self,
        session_id: u64,
        node_address: String,
    ) -> Result<(), GatewayError> {
        self.router
            .register_session_fallback(session_id, node_address);
        Ok(())
    }

    /// Registers a session in the gateway routing table, and updates the distributed session cache if configured.
    pub async fn register_session_with_cache(
        &self,
        session_id: u64,
        guid: Guid,
        node_address: String,
        ttl_secs: u64,
    ) -> Result<(), GatewayError> {
        self.register_session(session_id, guid, node_address.clone())?;
        if let Some(ref cache) = self.cache {
            let session_data = SessionData {
                session_id,
                guid: guid.raw(),
                node_address,
                expires_at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
                    + ttl_secs,
            };
            cache.set_session(&session_data, ttl_secs).await?;
        }
        Ok(())
    }

    /// Updates the destination route for a player during seamless node handovers.
    pub fn update_route(&self, guid: Guid, new_node_address: String) -> Result<bool, GatewayError> {
        Ok(self.router.update_route(guid, new_node_address))
    }

    /// Resolves the current authoritative route for a player GUID.
    pub fn get_route_by_guid(&self, guid: Guid) -> Result<Option<String>, GatewayError> {
        Ok(self.router.get_route_by_guid(guid))
    }

    /// Resolves the current authoritative route for a session ID.
    pub fn get_route_by_session(&self, session_id: u64) -> Result<Option<String>, GatewayError> {
        Ok(self.router.get_route_by_session(session_id))
    }

    /// Resolves the authoritative route for a session ID. Checks local router first,
    /// falling back to querying the distributed session cache (and synchronizing into the local router if found).
    pub async fn resolve_route_or_cache(
        &self,
        session_id: u64,
    ) -> Result<Option<String>, GatewayError> {
        if let Some(addr) = self.get_route_by_session(session_id)? {
            return Ok(Some(addr));
        }

        if let Some(ref cache) = self.cache {
            if let Some(data) = cache.get_session(session_id).await? {
                let guid = Guid::from_raw(data.guid);
                let addr = data.node_address.clone();
                self.register_session(session_id, guid, addr.clone())?;
                return Ok(Some(addr));
            }
        }

        Ok(None)
    }

    /// Removes a session from the routing table.
    pub fn remove_session(&self, session_id: u64) -> Result<Option<Guid>, GatewayError> {
        Ok(self.router.remove_session(session_id))
    }

    /// Removes a session synchronously without allocating or erroring.
    pub fn remove_session_sync(&self, session_id: u64) -> Option<Guid> {
        self.router.remove_session(session_id)
    }

    /// Removes a session from the local routing table and distributed cache.
    pub async fn remove_session_with_cache(
        &self,
        session_id: u64,
    ) -> Result<Option<Guid>, GatewayError> {
        let guid = self.remove_session(session_id)?;
        if let Some(ref cache) = self.cache {
            let _ = cache.remove_session(session_id).await?;
        }
        Ok(guid)
    }

    /// Registers a downstream packet sink for a client session.
    pub fn register_session_sink(
        &self,
        session_id: u64,
        sink: impl Into<SessionSink>,
    ) -> Result<(), GatewayError> {
        self.session_sinks.insert(session_id, sink.into());
        metrics::gauge!("mmo_gateway_active_sessions").set(self.session_sinks.len() as f64);
        Ok(())
    }

    /// Removes a downstream packet sink for a client session.
    pub fn remove_session_sink(
        &self,
        session_id: u64,
    ) -> Result<Option<SessionSink>, GatewayError> {
        let res = self.session_sinks.remove(&session_id).map(|(_, s)| s);
        metrics::gauge!("mmo_gateway_active_sessions").set(self.session_sinks.len() as f64);
        Ok(res)
    }

    /// Returns the number of active downstream session sinks.
    pub fn active_sink_count(&self) -> Result<usize, GatewayError> {
        Ok(self.session_sinks.len())
    }

    /// Checks if a downstream session sink is registered for the given session ID.
    pub fn has_session_sink(&self, session_id: u64) -> Result<bool, GatewayError> {
        Ok(self.session_sinks.contains_key(&session_id))
    }

    /// Sends raw framed bytes downstream to a specific client session without blocking.
    ///
    /// Ephemeral packets (e.g. movement, entity deltas) are routed to the bounded datagram channel
    /// (dropping on saturation), while reliable packets (e.g. interactions, trades, auth) are routed
    /// to the unbounded reliable stream channel (never dropped under backpressure).
    pub async fn send_bytes_to_session(
        &self,
        session_id: u64,
        bytes: Bytes,
    ) -> Result<bool, GatewayError> {
        if let Some(entry) = self.session_sinks.get(&session_id) {
            let byte_len = bytes.len() as u64;
            let sink = entry.value();
            let is_ephemeral = is_ephemeral_packet(&bytes);
            let sent = if is_ephemeral {
                match sink.datagram_tx.try_send(bytes) {
                    Ok(_) => true,
                    Err(_) => {
                        metrics::counter!("mmo_gateway_packets_dropped_total").increment(1);
                        false
                    }
                }
            } else {
                match sink.stream_tx.try_send(bytes) {
                    Ok(_) => true,
                    Err(_) => {
                        metrics::counter!("mmo_gateway_session_stream_full_dropped").increment(1);
                        metrics::counter!("mmo_gateway_packets_dropped_total").increment(1);
                        false
                    }
                }
            };
            if sent {
                metrics::counter!("mmo_gateway_bytes_sent_total").increment(byte_len);
            }
            Ok(sent)
        } else {
            Ok(false)
        }
    }

    /// Encodes and sends a `ClientPacket` downstream to a specific client session.
    pub async fn send_packet_to_session(
        &self,
        session_id: u64,
        packet: &ClientPacket,
    ) -> Result<bool, GatewayError> {
        metrics::counter!("mmo_gateway_packets_sent_total", "opcode" => packet.opcode().as_str())
            .increment(1);
        let encoded = Bytes::from(packet.encode());
        self.send_bytes_to_session(session_id, encoded).await
    }

    /// Broadcasts a `ClientPacket` non-blockingly to all connected client sessions.
    pub async fn broadcast_packet(&self, packet: &ClientPacket) -> Result<usize, GatewayError> {
        let encoded = Bytes::from(packet.encode());
        let byte_len = encoded.len() as u64;
        let is_ephemeral = is_ephemeral_packet(&encoded);
        let mut sent_count = 0;
        for entry in self.session_sinks.iter() {
            let sink = entry.value();
            let success = if is_ephemeral {
                sink.datagram_tx.try_send(encoded.clone()).is_ok()
            } else {
                let res = sink.stream_tx.try_send(encoded.clone());
                if res.is_err() {
                    metrics::counter!("mmo_gateway_session_stream_full_dropped").increment(1);
                }
                res.is_ok()
            };
            if success {
                sent_count += 1;
            } else {
                metrics::counter!("mmo_gateway_packets_dropped_total").increment(1);
            }
        }
        if sent_count > 0 {
            metrics::counter!("mmo_gateway_packets_sent_total", "opcode" => packet.opcode().as_str())
                .increment(sent_count as u64);
            metrics::counter!("mmo_gateway_bytes_sent_total")
                .increment(byte_len * sent_count as u64);
        }
        Ok(sent_count)
    }

    /// Binds a TCP connection listener to the specified address.
    pub async fn bind(&self, addr: &str) -> Result<TcpListener, GatewayError> {
        TcpListener::bind(addr).await.map_err(GatewayError::Io)
    }

    /// Handles an active client connection socket:
    /// Splits the stream into concurrent read and write tasks, streams incoming bytes
    /// into a framing buffer, decodes client packets, and forwards downstream broadcasts.
    pub async fn handle_connection(
        &self,
        socket: TcpStream,
        session_id: u64,
    ) -> Result<(), GatewayError> {
        let (mut read_half, mut write_half) = socket.into_split();
        let (datagram_tx, mut datagram_rx) = mpsc::channel::<Bytes>(1024);
        let (stream_tx, mut stream_rx) = mpsc::channel::<Bytes>(DEFAULT_STREAM_CHANNEL_CAPACITY);

        let writer_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    Some(bytes) = stream_rx.recv() => {
                        if write_half.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                    Some(bytes) = datagram_rx.recv() => {
                        if write_half.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                    else => break,
                }
            }
        });

        let intercept_handler = self.intercept_handler();
        let _drop_guard = SessionDropGuard {
            session_id,
            router: self.router.clone(),
            session_sinks: self.session_sinks.clone(),
            cache: self.cache.clone(),
            subscription_manager: Some(self.subscription_manager.clone()),
            writer_handle: Some(writer_handle),
            intercept_handler: Some(Arc::new(intercept_handler.clone())),
        };

        let mut buf = BytesMut::with_capacity(8192);

        // Enforce edge authentication handshake if authenticator is configured
        let mut first_packet = None;
        if let Some(ref auth) = self.authenticator {
            let timeout_duration = auth.auth_timeout();
            let auth_fut = async {
                loop {
                    if let Some(packet) =
                        ClientPacket::decode_frame(&mut buf).map_err(GatewayError::Codec)?
                    {
                        return Ok::<ClientPacket, GatewayError>(packet);
                    }
                    let bytes_read = read_half
                        .read_buf(&mut buf)
                        .await
                        .map_err(GatewayError::Io)?;
                    if bytes_read == 0 {
                        return Err(GatewayError::Io(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "Client disconnected before authentication",
                        )));
                    }
                    if buf.len() > shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE {
                        return Err(GatewayError::Codec(
                            shardspan_schema::client::ClientCodecError::PacketTooLarge {
                                size: buf.len(),
                                max: shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE,
                            },
                        ));
                    }
                    metrics::counter!("mmo_gateway_bytes_received_total")
                        .increment(bytes_read as u64);
                }
            };

            let first_pkt = match tokio::time::timeout(timeout_duration, auth_fut).await {
                Ok(res) => res?,
                Err(_) => {
                    metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "timeout")
                        .increment(1);
                    return Err(GatewayError::Auth(crate::auth::AuthError::Timeout));
                }
            };

            match first_pkt {
                ClientPacket::AuthRequest(auth_req) => {
                    match auth_handshake::authenticate_and_register_session(
                        auth,
                        &auth_req.token,
                        session_id,
                        &self.router,
                        self.default_node_address.as_deref(),
                        self.cache.as_ref(),
                        Some(&intercept_handler),
                    )
                    .await
                    {
                        Ok(auth_sess) => {
                            self.register_session_sink(
                                session_id,
                                SessionSink::new(datagram_tx, stream_tx),
                            )?;
                            let resp = ClientPacket::AuthResponse(auth_sess.auth_response);
                            let _ = self.send_packet_to_session(session_id, &resp).await;
                        }
                        Err((err, err_resp)) => {
                            let resp = ClientPacket::AuthResponse(err_resp);
                            let _ = stream_tx.send(Bytes::from(resp.encode())).await;
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            return Err(err);
                        }
                    }
                }
                _ => {
                    metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "unauthenticated_action").increment(1);
                    return Err(GatewayError::Auth(crate::auth::AuthError::InvalidToken(
                        "Expected AuthRequest packet".to_string(),
                    )));
                }
            }
        } else {
            self.register_session_sink(session_id, SessionSink::new(datagram_tx, stream_tx))?;
            // Unauthenticated connection: enforce handshake timeout (Slowloris mitigation)
            let timeout_duration = self.handshake_timeout();
            let handshake_fut = async {
                loop {
                    if let Some(packet) =
                        ClientPacket::decode_frame(&mut buf).map_err(GatewayError::Codec)?
                    {
                        return Ok::<ClientPacket, GatewayError>(packet);
                    }
                    let bytes_read = read_half
                        .read_buf(&mut buf)
                        .await
                        .map_err(GatewayError::Io)?;
                    if bytes_read == 0 {
                        return Err(GatewayError::Io(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            "Client disconnected before completing initial handshake frame",
                        )));
                    }
                    metrics::counter!("mmo_gateway_bytes_received_total")
                        .increment(bytes_read as u64);
                }
            };

            match tokio::time::timeout(timeout_duration, handshake_fut).await {
                Ok(res) => {
                    first_packet = Some(res?);
                }
                Err(_) => {
                    metrics::counter!("mmo_gateway_handshake_timeout").increment(1);
                    return Err(GatewayError::Io(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "Client connection handshake timed out (Slowloris mitigation)",
                    )));
                }
            }
        }

        let handle_incoming_packet = |packet: ClientPacket| async {
            metrics::counter!("mmo_gateway_packets_received_total", "opcode" => packet.opcode().as_str())
                .increment(1);
            if let ClientPacket::AuthRequest(_) = &packet {
                if self.authenticator.is_none() {
                    let resp = handle_unauthenticated_auth_request(
                        session_id,
                        &self.router,
                        self.default_node_address.as_deref(),
                        Some(&intercept_handler),
                    );
                    let _ = self.send_packet_to_session(session_id, &resp).await;
                    return Ok::<(), GatewayError>(());
                }
            }
            if let ClientPacket::Ping(ping) = &packet {
                let pong = build_pong_packet(ping.timestamp);
                let _ = self.send_packet_to_session(session_id, &pong).await;
                return Ok::<(), GatewayError>(());
            }

            process_authenticated_packet(
                session_id,
                packet,
                &self.dispatcher,
                &self.packet_tx,
                Some(&self.backhaul_pool),
                Some(&intercept_handler),
            )
            .await
        };

        if let Some(packet) = first_packet {
            handle_incoming_packet(packet).await?;
        }

        loop {
            let bytes_read = read_half
                .read_buf(&mut buf)
                .await
                .map_err(GatewayError::Io)?;
            if bytes_read == 0 {
                // Client cleanly closed connection
                break;
            }
            metrics::counter!("mmo_gateway_bytes_received_total").increment(bytes_read as u64);

            while let Some(packet) =
                ClientPacket::decode_frame(&mut buf).map_err(GatewayError::Codec)?
            {
                handle_incoming_packet(packet).await?;
            }
        }

        Ok(())
    }

    /// Binds a QUIC UDP connection listener to the specified address with given TLS certificates.
    pub fn bind_quic(
        &self,
        addr: SocketAddr,
        certs: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<quinn::Endpoint, GatewayError> {
        create_quic_server(addr, certs, key).map_err(GatewayError::from)
    }

    /// Convenience method to bind a QUIC listener with automatically generated self-signed certificates.
    pub fn bind_quic_self_signed(
        &self,
        addr: SocketAddr,
        subject_alt_names: &[&str],
    ) -> Result<quinn::Endpoint, GatewayError> {
        let (certs, key) = generate_self_signed_cert(subject_alt_names)?;
        self.bind_quic(addr, certs, key)
    }

    /// Binds a WebTransport HTTP/3 UDP connection listener to the specified address with development self-signed certificates.
    pub async fn bind_webtransport(
        &self,
        addr: SocketAddr,
    ) -> Result<crate::webtransport::WebTransportServer, crate::webtransport::WebTransportError>
    {
        let mut server = crate::webtransport::WebTransportServer::bind(
            addr,
            self.router.clone(),
            self.session_sinks.clone(),
            self.session_counter.clone(),
            self.packet_tx.clone(),
        )
        .await?
        .with_backhaul_pool(self.backhaul_pool.clone())
        .with_intercept_handler(self.intercept_handler());

        if let Some(ref auth) = self.authenticator {
            server = server.with_authenticator(auth.clone());
        }
        if let Some(ref node) = self.default_node_address {
            server = server.with_default_node_address(node.clone());
        }
        if let Some(ref cache) = self.cache {
            server = server.with_cache(cache.clone());
        }
        if let Some(ref sem) = self.connection_semaphore {
            server = server.with_connection_semaphore(sem.clone());
        }

        Ok(server)
    }

    /// Binds a WebSocket (`ws://`) fallback TCP listener to the specified address.
    pub async fn bind_websocket(
        &self,
        addr: SocketAddr,
    ) -> Result<crate::websocket::WebSocketServer, crate::websocket::WebSocketError> {
        let mut server = crate::websocket::WebSocketServer::bind(
            addr,
            self.router.clone(),
            self.session_sinks.clone(),
            self.session_counter.clone(),
            self.packet_tx.clone(),
        )
        .await?
        .with_backhaul_pool(self.backhaul_pool.clone())
        .with_intercept_handler(self.intercept_handler())
        .with_handshake_timeout(self.handshake_timeout());

        if let Some(ref auth) = self.authenticator {
            server = server.with_authenticator(auth.clone());
        }
        if let Some(ref node) = self.default_node_address {
            server = server.with_default_node_address(node.clone());
        }
        if let Some(ref cache) = self.cache {
            server = server.with_cache(cache.clone());
        }
        if let Some(ref sem) = self.connection_semaphore {
            server = server.with_connection_semaphore(sem.clone());
        }

        Ok(server)
    }

    /// Binds a TLS-encrypted WebSocket (`wss://`) fallback TCP listener to the specified address.
    pub async fn bind_websocket_tls(
        &self,
        addr: SocketAddr,
        tls_config: Arc<rustls::ServerConfig>,
    ) -> Result<crate::websocket::WebSocketServer, crate::websocket::WebSocketError> {
        Ok(self.bind_websocket(addr).await?.with_tls_config(tls_config))
    }

    /// Handles an active client QUIC connection:
    /// Multiplexes unreliable datagrams (movement, entity state sync) and reliable streams (interactions, chat),
    /// decodes client packets, forwards routed packets to simulation nodes, and handles downstream broadcasts.
    pub async fn handle_quic_connection(
        &self,
        connection: quinn::Connection,
        session_id: u64,
    ) -> Result<(), GatewayError> {
        const MAX_CONCURRENT_BI_STREAMS: usize = 16;
        const MAX_STREAM_BUFFER: usize = shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE
            + shardspan_schema::client::HEADER_SIZE;

        struct StreamTasksGuard(Vec<tokio::task::AbortHandle>);
        impl Drop for StreamTasksGuard {
            fn drop(&mut self) {
                for handle in &self.0 {
                    handle.abort();
                }
            }
        }

        let active_send_stream: Arc<
            tokio::sync::Mutex<Option<Arc<tokio::sync::Mutex<quinn::SendStream>>>>,
        > = Arc::new(tokio::sync::Mutex::new(None));
        let (datagram_tx, mut datagram_rx) = mpsc::channel::<Bytes>(1024);
        let (stream_tx, mut stream_rx) = mpsc::channel::<Bytes>(DEFAULT_STREAM_CHANNEL_CAPACITY);

        let intercept_handler = self.intercept_handler();
        let mut _drop_guard = SessionDropGuard {
            session_id,
            router: self.router.clone(),
            session_sinks: self.session_sinks.clone(),
            cache: self.cache.clone(),
            subscription_manager: Some(self.subscription_manager.clone()),
            writer_handle: None,
            intercept_handler: Some(Arc::new(intercept_handler.clone())),
        };
        let mut _stream_tasks = StreamTasksGuard(Vec::new());
        let bi_stream_semaphore = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_BI_STREAMS));

        let has_auth = self.authenticator.is_some();
        let spawn_stream_reader =
            |stream_send: Arc<tokio::sync::Mutex<quinn::SendStream>>,
             mut recv: quinn::RecvStream,
             mut buf: BytesMut,
             permit: tokio::sync::OwnedSemaphorePermit| {
                let dispatcher = self.dispatcher.clone();
                let packet_tx = self.packet_tx.clone();
                let backhaul_pool = self.backhaul_pool.clone();
                let intercept = intercept_handler.clone();
                let router = self.router.clone();
                let default_node_address = self.default_node_address.clone();
                tokio::spawn(async move {
                let _permit = permit;
                let mut chunk = [0u8; 4096];

                loop {
                    // Drain any already-buffered frames (e.g. frames coalesced after AuthRequest).
                    loop {
                        match ClientPacket::decode_frame(&mut buf) {
                            Ok(Some(pkt)) => {
                                metrics::counter!("mmo_gateway_packets_received_total", "opcode" => pkt.opcode().as_str())
                                    .increment(1);
                                if let ClientPacket::AuthRequest(_) = &pkt {
                                    if !has_auth {
                                        let resp = handle_unauthenticated_auth_request(
                                            session_id,
                                            &router,
                                            default_node_address.as_deref(),
                                            Some(&intercept),
                                        );
                                        let resp_bytes = resp.encode();
                                        metrics::counter!("mmo_gateway_packets_sent_total", "opcode" => "AuthResponse").increment(1);
                                        metrics::counter!("mmo_gateway_bytes_sent_total").increment(resp_bytes.len() as u64);
                                        let _ = stream_send.lock().await.write_all(&resp_bytes).await;
                                        continue;
                                    }
                                }
                                if let ClientPacket::Ping(ref ping) = pkt {
                                    let pong = build_pong_packet(ping.timestamp);
                                    let pong_bytes = pong.encode();
                                    metrics::counter!("mmo_gateway_packets_sent_total", "opcode" => "Pong").increment(1);
                                    metrics::counter!("mmo_gateway_bytes_sent_total").increment(pong_bytes.len() as u64);
                                    let _ = stream_send.lock().await.write_all(&pong_bytes).await;
                                    continue;
                                }

                                if process_authenticated_packet(
                                    session_id,
                                    pkt,
                                    &dispatcher,
                                    &packet_tx,
                                    Some(&backhaul_pool),
                                    Some(&intercept),
                                )
                                .await
                                .is_err()
                                {
                                    metrics::counter!("mmo_gateway_packets_dropped_total").increment(1);
                                }
                            }
                            Ok(None) => break,
                            Err(_codec_err) => {
                                metrics::counter!("mmo_gateway_framing_errors_total").increment(1);
                                buf.clear();
                                return;
                            }
                        }
                    }

                    match recv.read(&mut chunk).await {
                        Ok(Some(n)) if n > 0 => {
                            if buf.len() + n > MAX_STREAM_BUFFER {
                                metrics::counter!("mmo_gateway_buffer_overflow_dropped_total")
                                    .increment(1);
                                buf.clear();
                                return;
                            }
                            metrics::counter!("mmo_gateway_bytes_received_total")
                                .increment(n as u64);
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        _ => break,
                    }
                }
            })
            .abort_handle()
            };

        // Pre-authentication phase: authenticate on the single initial stream BEFORE
        // registering SessionSink or accepting secondary bidirectional streams.
        let mut initial_stream: Option<(
            Arc<tokio::sync::Mutex<quinn::SendStream>>,
            quinn::RecvStream,
            BytesMut,
        )> = None;
        if let Some(ref auth) = self.authenticator {
            let timeout_duration = auth.auth_timeout();
            let auth_fut = async {
                let (send, mut recv) = loop {
                    tokio::select! {
                        dgram_res = connection.read_datagram() => {
                            match dgram_res {
                                Ok(_) => {
                                    metrics::counter!("mmo_gateway_unauthenticated_packets_dropped_total")
                                        .increment(1);
                                }
                                Err(_) => {
                                    return Err(GatewayError::Io(std::io::Error::new(
                                        std::io::ErrorKind::UnexpectedEof,
                                        "QUIC connection closed before authentication",
                                    )));
                                }
                            }
                        }
                        bi_res = connection.accept_bi() => {
                            match bi_res {
                                Ok(pair) => break pair,
                                Err(_) => {
                                    return Err(GatewayError::Io(std::io::Error::new(
                                        std::io::ErrorKind::UnexpectedEof,
                                        "QUIC connection closed before auth stream",
                                    )));
                                }
                            }
                        }
                    }
                };

                let mut buf = BytesMut::with_capacity(8192);
                let mut chunk = [0u8; 4096];
                let first_pkt = loop {
                    match ClientPacket::decode_frame(&mut buf) {
                        Ok(Some(pkt)) => break pkt,
                        Ok(None) => {}
                        Err(e) => {
                            metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "malformed_frame")
                                .increment(1);
                            return Err(GatewayError::Codec(e));
                        }
                    }
                    if buf.len() > shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE {
                        return Err(GatewayError::Codec(
                            shardspan_schema::client::ClientCodecError::PacketTooLarge {
                                size: buf.len(),
                                max: shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE,
                            },
                        ));
                    }
                    match recv.read(&mut chunk).await {
                        Ok(Some(n)) if n > 0 => {
                            metrics::counter!("mmo_gateway_bytes_received_total")
                                .increment(n as u64);
                            buf.extend_from_slice(&chunk[..n]);
                            if buf.len() > shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE {
                                return Err(GatewayError::Codec(
                                    shardspan_schema::client::ClientCodecError::PacketTooLarge {
                                        size: buf.len(),
                                        max: shardspan_schema::client::MAX_PACKET_PAYLOAD_SIZE,
                                    },
                                ));
                            }
                        }
                        _ => {
                            return Err(GatewayError::Io(std::io::Error::new(
                                std::io::ErrorKind::UnexpectedEof,
                                "Connection closed before auth",
                            )));
                        }
                    }
                };

                Ok((send, recv, buf, first_pkt))
            };

            let (mut send, recv, buf, first_pkt) =
                match tokio::time::timeout(timeout_duration, auth_fut).await {
                    Ok(res) => res?,
                    Err(_) => {
                        metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "timeout")
                            .increment(1);
                        return Err(GatewayError::Auth(crate::auth::AuthError::Timeout));
                    }
                };

            match first_pkt {
                ClientPacket::AuthRequest(auth_req) => {
                    match auth_handshake::authenticate_and_register_session(
                        auth,
                        &auth_req.token,
                        session_id,
                        &self.router,
                        self.default_node_address.as_deref(),
                        self.cache.as_ref(),
                        Some(&intercept_handler),
                    )
                    .await
                    {
                        Ok(auth_sess) => {
                            let resp = ClientPacket::AuthResponse(auth_sess.auth_response);
                            let _ = send.write_all(&resp.encode()).await;
                            let send_arc = Arc::new(tokio::sync::Mutex::new(send));
                            *active_send_stream.lock().await = Some(send_arc.clone());
                            initial_stream = Some((send_arc, recv, buf));
                        }
                        Err((err, err_resp)) => {
                            let resp = ClientPacket::AuthResponse(err_resp);
                            let _ = send.write_all(&resp.encode()).await;
                            let _ = send.finish();
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            return Err(err);
                        }
                    }
                }
                _ => {
                    metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "unauthenticated_action").increment(1);
                    return Err(GatewayError::Auth(crate::auth::AuthError::InvalidToken(
                        "Expected AuthRequest packet".to_string(),
                    )));
                }
            }
        }

        // Register SessionSink ONLY after authentication has succeeded (or in unauthenticated PoC mode).
        self.register_session_sink(session_id, SessionSink::new(datagram_tx, stream_tx))?;

        let active_stream_writer = active_send_stream.clone();
        let conn_writer = connection.clone();
        let downstream_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(bytes) = datagram_rx.recv() => {
                        let _ = conn_writer.send_datagram(bytes);
                    }
                    Some(bytes) = stream_rx.recv() => {
                        let mut lock = active_stream_writer.lock().await;
                        if let Some(ref send_arc) = *lock {
                            if send_arc.lock().await.write_all(&bytes).await.is_err() {
                                *lock = None;
                            }
                        } else if let Ok((send, _recv)) = conn_writer.open_bi().await {
                            let send_arc = Arc::new(tokio::sync::Mutex::new(send));
                            if send_arc.lock().await.write_all(&bytes).await.is_err() {
                                *lock = None;
                            } else {
                                *lock = Some(send_arc);
                            }
                        }
                    }
                    else => break,
                }
            }
        });
        _drop_guard.writer_handle = Some(downstream_handle);

        if let Some((send_arc, recv, buf)) = initial_stream {
            if let Ok(permit) = bi_stream_semaphore.clone().try_acquire_owned() {
                _stream_tasks
                    .0
                    .push(spawn_stream_reader(send_arc, recv, buf, permit));
            }
        }

        loop {
            tokio::select! {
                dgram_res = connection.read_datagram() => {
                    match dgram_res {
                        Ok(dg) => {
                            metrics::counter!("mmo_gateway_bytes_received_total").increment(dg.len() as u64);
                            let mut dgram_buf = BytesMut::from(dg.as_ref());
                            while let Ok(Some(packet)) = ClientPacket::decode_frame(&mut dgram_buf) {
                                metrics::counter!("mmo_gateway_packets_received_total", "opcode" => packet.opcode().as_str())
                                    .increment(1);
                                if let ClientPacket::AuthRequest(_) = &packet {
                                    if self.authenticator.is_none() {
                                        let resp = handle_unauthenticated_auth_request(
                                            session_id,
                                            &self.router,
                                            self.default_node_address.as_deref(),
                                            Some(&intercept_handler),
                                        );
                                        let _ = self.send_packet_to_session(session_id, &resp).await;
                                        continue;
                                    }
                                }
                                if let ClientPacket::Ping(ref ping) = packet {
                                    let pong = build_pong_packet(ping.timestamp);
                                    let pong_bytes = Bytes::from(pong.encode());
                                    metrics::counter!("mmo_gateway_packets_sent_total", "opcode" => "Pong").increment(1);
                                    metrics::counter!("mmo_gateway_bytes_sent_total").increment(pong_bytes.len() as u64);
                                    let _ = connection.send_datagram(pong_bytes);
                                    continue;
                                }

                                if process_authenticated_packet(
                                    session_id,
                                    packet,
                                    &self.dispatcher,
                                    &self.packet_tx,
                                    Some(&self.backhaul_pool),
                                    Some(&intercept_handler),
                                )
                                .await
                                .is_err()
                                {
                                    metrics::counter!("mmo_gateway_packets_dropped_total").increment(1);
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                bi_res = connection.accept_bi() => {
                    match bi_res {
                        Ok((send, recv)) => {
                            let Ok(permit) = bi_stream_semaphore.clone().try_acquire_owned() else {
                                metrics::counter!("mmo_gateway_quic_stream_limit_exceeded_total")
                                    .increment(1);
                                drop(send);
                                drop(recv);
                                continue;
                            };
                            let stream_send = Arc::new(tokio::sync::Mutex::new(send));
                            {
                                let mut lock = active_send_stream.lock().await;
                                if lock.is_none() {
                                    *lock = Some(stream_send.clone());
                                }
                            }
                            _stream_tasks.0.push(spawn_stream_reader(
                                stream_send,
                                recv,
                                BytesMut::with_capacity(8192),
                                permit,
                            ));
                        }
                        Err(_) => break,
                    }
                }
                _ = connection.closed() => {
                    break;
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use shardspan_core::guid::EntityType;
    use shardspan_schema::client::{InteractionPacket, InteractionType, MovementPacket, Vec3};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn test_framing_and_dispatch_mock_client_packets() {
        let router = SessionRouter::new();
        let player_guid = Guid::new(EntityType::Player, 1, 100);
        let session_id = 1;
        let node_addr = "127.0.0.1:50051".to_string();

        router.register_session(session_id, player_guid, node_addr.clone());

        // 1. Build a MovementPacket
        let move_pkt = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(10.0, 20.0, 30.0),
            velocity: Vec3::new(1.0, 0.0, -1.0),
            yaw: 1.57,
            pitch: 0.25,
            timestamp: 1700000000,
            sequence: 1,
        });

        // 2. Build an InteractionPacket
        let target_guid = Guid::new(EntityType::Npc, 1, 200);
        let interact_pkt = ClientPacket::Interaction(InteractionPacket {
            source_guid: player_guid.raw(),
            target_guid: target_guid.raw(),
            interaction_type: InteractionType::Attack,
            action_id: 42,
            payload: Bytes::from_static(&[1, 2, 3, 4]),
        });

        // 3. Serialize both into wire format bytes
        let move_bytes = move_pkt.encode();
        let interact_bytes = interact_pkt.encode();

        let mut stream_buffer = BytesMut::new();

        // Feed partial bytes of the first packet (packet framer should return empty)
        stream_buffer.extend_from_slice(&move_bytes[..10]);
        let partial_res =
            PacketDispatcher::process_frames_with_router(&router, session_id, &mut stream_buffer)
                .expect("Framing partial bytes should not fail");
        assert!(partial_res.is_empty());
        assert_eq!(stream_buffer.len(), 10);

        // Feed remainder of movement packet and all of interaction packet
        stream_buffer.extend_from_slice(&move_bytes[10..]);
        stream_buffer.extend_from_slice(&interact_bytes);

        let routed =
            PacketDispatcher::process_frames_with_router(&router, session_id, &mut stream_buffer)
                .expect("Should frame and dispatch all complete packets");

        assert_eq!(routed.len(), 2);
        assert!(stream_buffer.is_empty());

        // Verify MovementPacket routing
        assert_eq!(routed[0].session_id, session_id);
        assert_eq!(routed[0].guid, Some(player_guid));
        assert_eq!(routed[0].node_address, "127.0.0.1:50051");
        assert!(routed[0].is_movement());
        assert_eq!(routed[0].packet, move_pkt);

        // Verify InteractionPacket routing
        assert_eq!(routed[1].session_id, session_id);
        assert_eq!(routed[1].guid, Some(player_guid));
        assert_eq!(routed[1].node_address, "127.0.0.1:50051");
        assert!(routed[1].is_interaction());
        assert_eq!(routed[1].packet, interact_pkt);
    }

    #[test]
    fn test_dynamic_route_handoff_seamless_packet_routing() {
        let router = Arc::new(SessionRouter::new());
        let dispatcher = PacketDispatcher::new(router.clone());

        let player_guid = Guid::new(EntityType::Player, 1, 555);
        let session_id = 99;
        let node1 = "127.0.0.1:50051".to_string();
        let node2 = "127.0.0.1:50052".to_string();

        // Step 1: Initial registration to Node 1
        router.register_session(session_id, player_guid, node1.clone());

        // Step 2: Client sends movement packet #1 while in Node 1's domain
        let pkt1 = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(10.0, 0.0, 10.0),
            velocity: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 1000,
            sequence: 1,
        });

        let mut buf = BytesMut::from(&pkt1.encode()[..]);
        let routed1 = dispatcher
            .process_frames(session_id, &mut buf)
            .expect("Packet 1 routing failed");
        assert_eq!(routed1.len(), 1);
        assert_eq!(routed1[0].node_address, node1);

        // Step 3: Client sends movement packet #2 still on Node 1
        let pkt2 = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(15.0, 0.0, 10.0),
            velocity: Vec3::new(5.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 1050,
            sequence: 2,
        });
        buf.extend_from_slice(&pkt2.encode());
        let routed2 = dispatcher
            .process_frames(session_id, &mut buf)
            .expect("Packet 2 routing failed");
        assert_eq!(routed2.len(), 1);
        assert_eq!(routed2[0].node_address, node1);

        // Step 4: Player crosses boundary! Simulation triggers seamless handover to Node 2.
        let updated = router.update_route(player_guid, node2.clone());
        assert!(updated, "Route should exist and be updated");

        // Step 5: Client sends movement packet #3 and #4 immediately without reconnecting
        let pkt3 = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(20.0, 0.0, 10.0),
            velocity: Vec3::new(5.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 1100,
            sequence: 3,
        });
        let pkt4 = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(25.0, 0.0, 10.0),
            velocity: Vec3::new(5.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 1150,
            sequence: 4,
        });

        buf.extend_from_slice(&pkt3.encode());
        buf.extend_from_slice(&pkt4.encode());

        let routed_handoff = dispatcher
            .process_frames(session_id, &mut buf)
            .expect("Handoff packets routing failed");

        // Both packets routed seamlessly to Node 2 without packet loss
        assert_eq!(routed_handoff.len(), 2);
        assert_eq!(routed_handoff[0].node_address, node2);
        assert_eq!(routed_handoff[0].packet, pkt3);
        assert_eq!(routed_handoff[1].node_address, node2);
        assert_eq!(routed_handoff[1].packet, pkt4);
    }

    #[test]
    fn test_unrouted_packet_returns_error() {
        let router = Arc::new(SessionRouter::new());
        let dispatcher = PacketDispatcher::new(router);

        let unk_guid = Guid::new(EntityType::Player, 9, 999);
        let pkt = ClientPacket::Movement(MovementPacket {
            entity_id: unk_guid.raw(),
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 0,
            sequence: 1,
        });

        let mut buf = BytesMut::from(&pkt.encode()[..]);
        let res = dispatcher.process_frames(12345, &mut buf);
        assert!(res.is_err());
        match res.unwrap_err() {
            GatewayError::NoRouteFound { session_id, guid } => {
                assert_eq!(session_id, 12345);
                assert_eq!(guid, Some(unk_guid));
            }
            other => panic!("Expected NoRouteFound, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_gateway_server_tcp_listener_and_packet_stream() {
        let router = Arc::new(SessionRouter::new());
        let (packet_tx, mut packet_rx) = mpsc::channel(16);

        let server = Arc::new(GatewayServer::with_packet_channel(
            router.clone(),
            packet_tx,
        ));

        // Bind listener on an ephemeral port
        let listener = server.bind("127.0.0.1:0").await.unwrap();
        let local_addr = listener.local_addr().unwrap();

        let player_guid = Guid::new(EntityType::Player, 1, 777);
        let session_id = server.next_session_id();
        server
            .register_session(session_id, player_guid, "127.0.0.1:50051".into())
            .unwrap();

        // Spawn server accept task for 1 client
        let server_clone = server.clone();
        let server_handle = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            server_clone.handle_connection(socket, session_id).await
        });

        // Client connects
        let mut client_stream = TcpStream::connect(local_addr).await.unwrap();

        let move_pkt = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(1.0, 2.0, 3.0),
            velocity: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 100,
            sequence: 1,
        });

        // Write packet across TCP socket
        client_stream.write_all(&move_pkt.encode()).await.unwrap();

        // Receive routed packet from server channel
        let routed = packet_rx.recv().await.expect("Expected routed packet");
        assert_eq!(routed.session_id, session_id);
        assert_eq!(routed.guid, Some(player_guid));
        assert_eq!(routed.node_address, "127.0.0.1:50051");
        assert_eq!(routed.packet, move_pkt);

        // Close connection and wait for server task
        drop(client_stream);
        let _ = server_handle.await;

        // Session removed on disconnect
        assert_eq!(server.get_route_by_session(session_id).unwrap(), None);
    }

    #[tokio::test]
    async fn test_gateway_server_with_cache_backend() {
        use shardspan_storage::cache::MemoryCache;

        let router = Arc::new(SessionRouter::new());
        let cache = Arc::new(MemoryCache::new());
        let server = GatewayServer::new(router).with_cache(cache.clone());

        let player_guid = Guid::new(EntityType::Player, 1, 888);
        let session_id = 42;
        let node_addr = "127.0.0.1:50053".to_string();

        // 1. Register with cache
        server
            .register_session_with_cache(session_id, player_guid, node_addr.clone(), 60)
            .await
            .unwrap();

        // Verify route in local router
        assert_eq!(
            server.get_route_by_session(session_id).unwrap(),
            Some(node_addr.clone())
        );

        // Verify route in cache backend
        let cached = cache
            .get_session(session_id)
            .await
            .unwrap()
            .expect("Session in cache");
        assert_eq!(cached.guid, player_guid.raw());
        assert_eq!(cached.node_address, node_addr);

        // 2. Clear local router to simulate separate gateway replica resolving route from cache
        server.router().clear();
        assert_eq!(server.get_route_by_session(session_id).unwrap(), None);

        // Resolving route via resolve_route_or_cache should query cache and populate local router
        let resolved = server.resolve_route_or_cache(session_id).await.unwrap();
        assert_eq!(resolved, Some(node_addr.clone()));
        assert_eq!(
            server.get_route_by_session(session_id).unwrap(),
            Some(node_addr)
        );

        // 3. Remove with cache
        let removed = server.remove_session_with_cache(session_id).await.unwrap();
        assert_eq!(removed, Some(player_guid));
        assert_eq!(server.get_route_by_session(session_id).unwrap(), None);
        assert!(cache.get_session(session_id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_gateway_session_sink_registry() {
        let router = Arc::new(SessionRouter::new());
        let server = GatewayServer::new(router);

        let (tx1, mut rx1) = mpsc::channel(16);
        let (tx2, mut _rx2) = mpsc::channel(16);

        server.register_session_sink(1, tx1).unwrap();
        server.register_session_sink(2, tx2).unwrap();

        assert_eq!(server.active_sink_count().unwrap(), 2);
        assert!(server.has_session_sink(1).unwrap());
        assert!(server.has_session_sink(2).unwrap());
        assert!(!server.has_session_sink(3).unwrap());

        // Send to session 1
        let pkt = ClientPacket::EntityDespawn(shardspan_schema::client::EntityDespawnPacket {
            entity_id: 12345,
        });
        assert!(server.send_packet_to_session(1, &pkt).await.unwrap());
        assert!(!server.send_packet_to_session(999, &pkt).await.unwrap());

        let received1 = rx1.recv().await.expect("received packet bytes");
        let decoded =
            ClientPacket::decode_frame(&mut bytes::BytesMut::from(received1.as_ref())).unwrap();
        assert_eq!(decoded, Some(pkt.clone()));

        // Broadcast
        let count = server.broadcast_packet(&pkt).await.unwrap();
        assert_eq!(count, 2);

        // Remove sink 1
        server.remove_session_sink(1).unwrap();
        assert_eq!(server.active_sink_count().unwrap(), 1);
        assert!(!server.has_session_sink(1).unwrap());
    }

    #[tokio::test]
    async fn test_gateway_downstream_packet_streaming() {
        let router = Arc::new(SessionRouter::new());
        let (packet_tx, _packet_rx) = mpsc::channel(100);
        let server = GatewayServer::with_packet_channel(router.clone(), packet_tx);

        let listener = server.bind("127.0.0.1:0").await.unwrap();
        let local_addr = listener.local_addr().unwrap();

        let session_id = server.next_session_id();
        let player_guid = Guid::new(EntityType::Player, 1, 999);
        server
            .register_session(session_id, player_guid, "127.0.0.1:50051".to_string())
            .unwrap();

        let server_clone = Arc::new(server);
        let srv = server_clone.clone();

        let server_task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = srv.handle_connection(socket, session_id).await;
        });

        let mut client_stream = TcpStream::connect(local_addr).await.unwrap();

        // Wait brief moment for handle_connection to register the sink
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
        assert!(server_clone.has_session_sink(session_id).unwrap());

        // Send an EntityState packet downstream from server to client
        let entity_state = ClientPacket::EntityState(shardspan_schema::client::EntityStatePacket {
            entity_id: 8888,
            position: Vec3::new(10.0, 20.0, 30.0),
            velocity: Vec3::new(1.0, 0.0, 0.0),
            yaw: 1.5,
            pitch: 0.0,
            health: 100,
            max_health: 100,
            state_flags: 0,
            timestamp: 5000,
        });

        assert!(server_clone
            .send_packet_to_session(session_id, &entity_state)
            .await
            .unwrap());

        // Client reads the framed packet
        let mut read_buf = BytesMut::with_capacity(1024);
        let n = client_stream.read_buf(&mut read_buf).await.unwrap();
        assert!(n > 0);

        let client_packet = ClientPacket::decode_frame(&mut read_buf).unwrap();
        assert_eq!(client_packet, Some(entity_state));

        // Clean disconnect
        drop(client_stream);
        let _ = server_task.await;

        // Verify sink was unregistered
        assert!(!server_clone.has_session_sink(session_id).unwrap());
    }

    #[test]
    fn test_is_ephemeral_packet() {
        let move_pkt = ClientPacket::Movement(MovementPacket {
            entity_id: 1,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            timestamp: 0,
            sequence: 0,
        });
        assert!(is_ephemeral_packet(&move_pkt.encode()));

        let entity_state_pkt =
            ClientPacket::EntityState(shardspan_schema::client::EntityStatePacket {
                entity_id: 1,
                position: Vec3::ZERO,
                velocity: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                health: 100,
                max_health: 100,
                state_flags: 0,
                timestamp: 0,
            });
        assert!(is_ephemeral_packet(&entity_state_pkt.encode()));

        let interact_pkt = ClientPacket::Interaction(InteractionPacket {
            source_guid: 1,
            target_guid: 2,
            interaction_type: InteractionType::Attack,
            action_id: 10,
            payload: Bytes::new(),
        });
        assert!(!is_ephemeral_packet(&interact_pkt.encode()));
    }

    #[tokio::test]
    async fn test_gateway_quic_server_datagram_and_stream_handling() {
        use crate::quic::QuicClientSession;

        let router = Arc::new(SessionRouter::new());
        let (packet_tx, mut packet_rx) = mpsc::channel(100);
        let server = Arc::new(GatewayServer::with_packet_channel(
            router.clone(),
            packet_tx,
        ));

        let session_id = 99;
        let player_guid = Guid::new(EntityType::Player, 1, 999);
        let node_addr = "127.0.0.1:50051".to_string();
        server
            .register_session(session_id, player_guid, node_addr.clone())
            .unwrap();

        let quic_endpoint = server
            .bind_quic_self_signed("127.0.0.1:0".parse().unwrap(), &["localhost", "127.0.0.1"])
            .expect("bind quic");
        let local_addr = quic_endpoint.local_addr().unwrap();

        let srv = server.clone();
        let srv_endpoint = quic_endpoint.clone();
        let server_task = tokio::spawn(async move {
            let incoming = srv_endpoint.accept().await.unwrap();
            let conn = incoming.await.unwrap();
            let _ = srv.handle_quic_connection(conn, session_id).await;
        });

        let mut client = QuicClientSession::connect(local_addr, "localhost")
            .await
            .expect("client connect");

        // 1. Inbound Datagram (Movement)
        let move_pkt = ClientPacket::Movement(MovementPacket {
            entity_id: player_guid.raw(),
            position: Vec3::new(10.0, 20.0, 30.0),
            velocity: Vec3::ZERO,
            yaw: 1.0,
            pitch: 0.0,
            timestamp: 1234,
            sequence: 1,
        });
        client.send_datagram(&move_pkt).expect("send datagram");

        let routed_move =
            tokio::time::timeout(tokio::time::Duration::from_secs(2), packet_rx.recv())
                .await
                .expect("timeout waiting for routed movement")
                .expect("routed move pkt");
        assert_eq!(routed_move.session_id, session_id);
        assert_eq!(routed_move.packet, move_pkt);

        // 2. Inbound Stream (Interaction)
        let interact_pkt = ClientPacket::Interaction(InteractionPacket {
            source_guid: player_guid.raw(),
            target_guid: 555,
            interaction_type: InteractionType::Loot,
            action_id: 1,
            payload: Bytes::from_static(&[1, 2, 3]),
        });
        client
            .send_packet_stream(&interact_pkt)
            .await
            .expect("send stream");

        let routed_interact =
            tokio::time::timeout(tokio::time::Duration::from_secs(2), packet_rx.recv())
                .await
                .expect("timeout waiting for routed interaction")
                .expect("routed interact pkt");
        assert_eq!(routed_interact.session_id, session_id);
        assert_eq!(routed_interact.packet, interact_pkt);

        // 3. Bidirectional Stream Ping -> Pong
        let ping_pkt = ClientPacket::Ping(shardspan_schema::client::PingPacket { timestamp: 7777 });
        client
            .send_packet_stream(&ping_pkt)
            .await
            .expect("send ping");
        let pong_pkt = tokio::time::timeout(
            tokio::time::Duration::from_secs(2),
            client.recv_packet_stream(),
        )
        .await
        .expect("timeout waiting for pong")
        .expect("pong pkt");
        if let ClientPacket::Pong(pong) = pong_pkt {
            assert_eq!(pong.client_timestamp, 7777);
        } else {
            panic!("Expected Pong packet, got {pong_pkt:?}");
        }

        // 4. Downstream ephemeral broadcast from server via datagram
        let entity_state = ClientPacket::EntityState(shardspan_schema::client::EntityStatePacket {
            entity_id: 12345,
            position: Vec3::new(5.0, 6.0, 7.0),
            velocity: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            health: 80,
            max_health: 100,
            state_flags: 1,
            timestamp: 9000,
        });
        server
            .send_packet_to_session(session_id, &entity_state)
            .await
            .unwrap();

        let received_state =
            tokio::time::timeout(tokio::time::Duration::from_secs(2), client.read_datagram())
                .await
                .expect("timeout waiting for downstream entity state")
                .expect("read datagram");
        assert_eq!(received_state, entity_state);

        // Disconnect
        client.close(0, "normal test close");
        let _ = server_task.await;
        assert!(!server.has_session_sink(session_id).unwrap());
    }

    #[tokio::test]
    async fn test_quic_datagram_interception_and_stream_isolation() {
        use crate::quic::QuicClientSession;

        let router = Arc::new(SessionRouter::new());
        let (packet_tx, mut packet_rx) = mpsc::channel(100);
        let server = Arc::new(GatewayServer::with_packet_channel(
            router.clone(),
            packet_tx,
        ));

        let session_id = 101;
        let player_guid = Guid::new(EntityType::Player, 1, 101);
        let node_addr = "127.0.0.1:50051".to_string();
        server
            .register_session(session_id, player_guid, node_addr.clone())
            .unwrap();

        let quic_endpoint = server
            .bind_quic_self_signed("127.0.0.1:0".parse().unwrap(), &["localhost", "127.0.0.1"])
            .expect("bind quic");
        let local_addr = quic_endpoint.local_addr().unwrap();

        let srv = server.clone();
        let srv_endpoint = quic_endpoint.clone();
        let server_task = tokio::spawn(async move {
            let incoming = srv_endpoint.accept().await.unwrap();
            let conn = incoming.await.unwrap();
            let _ = srv.handle_quic_connection(conn, session_id).await;
        });

        let client = QuicClientSession::connect(local_addr, "localhost")
            .await
            .expect("client connect");

        // Wait for sink registration
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        // 1. Send Ping via datagram -> Should receive Pong via datagram, and packet_rx should NOT receive anything
        let ping = ClientPacket::Ping(shardspan_schema::client::PingPacket { timestamp: 8888 });
        client.send_datagram(&ping).expect("send datagram ping");

        let pong_dgram =
            tokio::time::timeout(tokio::time::Duration::from_secs(2), client.read_datagram())
                .await
                .expect("timeout waiting for datagram pong")
                .expect("read datagram pong");
        match pong_dgram {
            ClientPacket::Pong(pong) => assert_eq!(pong.client_timestamp, 8888),
            other => panic!("Expected Pong datagram, got {other:?}"),
        }

        // Verify datagram ping did NOT get routed to packet_rx (short-circuited)
        assert!(packet_rx.try_recv().is_err());

        // 2. Send SocialMessage via datagram -> intercept_handler intercepts it, and packet_rx should NOT receive anything
        let chat = ClientPacket::SocialMessage(shardspan_schema::client::SocialMessagePacket {
            channel_type: 0,
            sender_guid: player_guid.raw(),
            sender_name: "Hero".to_string(),
            target_id: 0,
            content: "Hello datagram chat".to_string(),
            timestamp: 1000,
        });
        client.send_datagram(&chat).expect("send datagram chat");
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
        assert!(packet_rx.try_recv().is_err());

        // 3. Stream isolation: open another bidirectional stream and verify downstream push still works
        let (mut extra_send, _extra_recv) = client.connection.open_bi().await.unwrap();
        let stream_ping =
            ClientPacket::Ping(shardspan_schema::client::PingPacket { timestamp: 9999 });
        extra_send.write_all(&stream_ping.encode()).await.unwrap();

        let interaction_res =
            ClientPacket::InteractionResult(shardspan_schema::client::InteractionResultPacket {
                action_id: 42,
                success: true,
                error_code: 0,
                payload: vec![1, 2, 3],
            });
        server
            .send_packet_to_session(session_id, &interaction_res)
            .await
            .unwrap();

        client.close(0, "test done");
        let _ = server_task.await;
    }

    #[tokio::test]
    async fn test_session_drop_guard_on_task_abort() {
        let router = Arc::new(SessionRouter::new());
        let server = Arc::new(GatewayServer::new(router));

        let listener = server.bind("127.0.0.1:0").await.unwrap();
        let local_addr = listener.local_addr().unwrap();

        let session_id = 555;
        let player_guid = Guid::new(EntityType::Player, 1, 555);
        let node_addr = "127.0.0.1:50051".to_string();
        server
            .register_session(session_id, player_guid, node_addr)
            .unwrap();

        let srv = server.clone();
        let handle = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = srv.handle_connection(socket, session_id).await;
        });

        let client = TcpStream::connect(local_addr).await.unwrap();

        // Wait brief moment for handle_connection to set up sink
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
        assert!(server.has_session_sink(session_id).unwrap());
        assert!(server.get_route_by_session(session_id).unwrap().is_some());

        // Abort the server task violently
        handle.abort();
        let _ = handle.await;

        // Verify RAII cleanup was triggered despite task abort
        assert!(!server.has_session_sink(session_id).unwrap());
        assert_eq!(server.get_route_by_session(session_id).unwrap(), None);
        drop(client);
    }

    #[tokio::test]
    async fn test_gateway_telemetry_metrics() {
        let telemetry = shardspan_core::TelemetryServer::init().unwrap();
        let router = Arc::new(SessionRouter::new());
        let server = GatewayServer::new(router);

        let session_id = 999;
        let (tx, rx) = mpsc::channel(1);
        server.register_session_sink(session_id, tx).unwrap();

        let render_active = telemetry.render_metrics();
        assert!(render_active.contains("mmo_gateway_active_sessions"));

        let ping = ClientPacket::Ping(shardspan_schema::client::PingPacket { timestamp: 12345 });
        server
            .send_packet_to_session(session_id, &ping)
            .await
            .unwrap();

        // Saturate buffer and send again to trigger packet drop
        let dropped = server
            .send_packet_to_session(session_id, &ping)
            .await
            .unwrap();
        assert!(!dropped);

        let render_metrics = telemetry.render_metrics();
        assert!(render_metrics.contains("mmo_gateway_packets_sent_total"));
        assert!(render_metrics.contains("mmo_gateway_bytes_sent_total"));
        assert!(render_metrics.contains("mmo_gateway_packets_dropped_total"));

        server.remove_session_sink(session_id).unwrap();
        drop(rx);
    }

    #[tokio::test]
    async fn test_gateway_service_update_route() {
        let router = Arc::new(SessionRouter::new());
        let service = GatewayServiceImpl::new(Arc::clone(&router));

        let guid = Guid::new(shardspan_core::guid::EntityType::Player, 1, 100);
        let session_id = 77;
        let initial_node = "127.0.0.1:50051".to_string();
        router.register_session(session_id, guid, initial_node);

        assert_eq!(
            router.get_route_by_guid(guid).as_deref(),
            Some("127.0.0.1:50051")
        );

        let update_req = tonic::Request::new(RouteUpdateRequest {
            guid: guid.raw(),
            session_id,
            node_address: "127.0.0.1:50052".to_string(),
        });

        let resp = service.update_route(update_req).await.unwrap().into_inner();
        assert!(resp.success);

        assert_eq!(
            router.get_route_by_guid(guid).as_deref(),
            Some("127.0.0.1:50052")
        );
        assert_eq!(
            router.get_route_by_session(session_id).as_deref(),
            Some("127.0.0.1:50052")
        );
    }

    #[tokio::test]
    async fn test_gateway_service_update_batch_routes() {
        let router = Arc::new(SessionRouter::new());
        let service = GatewayServiceImpl::new(Arc::clone(&router));

        let guid1 = Guid::new(shardspan_core::guid::EntityType::Player, 1, 101);
        let guid2 = Guid::new(shardspan_core::guid::EntityType::Player, 1, 102);
        let s1 = 81;
        let s2 = 82;
        let initial_node = "127.0.0.1:50051".to_string();

        router.register_session(s1, guid1, initial_node.clone());
        router.register_session(s2, guid2, initial_node.clone());

        assert_eq!(
            router.get_route_by_guid(guid1).as_deref(),
            Some("127.0.0.1:50051")
        );
        assert_eq!(
            router.get_route_by_guid(guid2).as_deref(),
            Some("127.0.0.1:50051")
        );

        let batch_req = tonic::Request::new(shardspan_schema::cluster::BatchRouteUpdateRequest {
            updates: vec![
                RouteUpdateRequest {
                    guid: guid1.raw(),
                    session_id: s1,
                    node_address: "127.0.0.1:50052".to_string(),
                },
                RouteUpdateRequest {
                    guid: guid2.raw(),
                    session_id: s2,
                    node_address: "127.0.0.1:50052".to_string(),
                },
            ],
        });

        let resp = service
            .update_batch_routes(batch_req)
            .await
            .unwrap()
            .into_inner();
        assert!(resp.success);
        assert_eq!(resp.updated_count, 2);

        assert_eq!(
            router.get_route_by_guid(guid1).as_deref(),
            Some("127.0.0.1:50052")
        );
        assert_eq!(
            router.get_route_by_guid(guid2).as_deref(),
            Some("127.0.0.1:50052")
        );
        assert_eq!(
            router.get_route_by_session(s1).as_deref(),
            Some("127.0.0.1:50052")
        );
        assert_eq!(
            router.get_route_by_session(s2).as_deref(),
            Some("127.0.0.1:50052")
        );
    }

    #[tokio::test]
    async fn test_gateway_service_revoke_and_broadcast() {
        let router = Arc::new(SessionRouter::new());
        let sinks = Arc::new(DashMap::new());
        let (dtx, _drx) = mpsc::channel(10);
        let (stx, _srx) = mpsc::channel(10);
        sinks.insert(99, SessionSink::new(dtx, stx));

        let service = GatewayServiceImpl::with_sinks(Arc::clone(&router), Arc::clone(&sinks));
        let guid = Guid::new(shardspan_core::guid::EntityType::Player, 1, 999);
        router.register_session(99, guid, "127.0.0.1:50051".to_string());

        assert_eq!(
            router.get_route_by_guid(guid).as_deref(),
            Some("127.0.0.1:50051")
        );
        assert!(sinks.contains_key(&99));

        // 1. Test broadcast route
        let bcast_req = tonic::Request::new(MultiGatewayRouteBroadcastRequest {
            guid: guid.raw(),
            session_id: 99,
            new_node_address: "127.0.0.1:50053".to_string(),
            session_epoch: 2,
        });
        let bcast_resp = service
            .broadcast_route(bcast_req)
            .await
            .unwrap()
            .into_inner();
        assert!(bcast_resp.success);
        assert_eq!(
            router.get_route_by_guid(guid).as_deref(),
            Some("127.0.0.1:50053")
        );

        // 2. Test revoke session
        let revoke_req = tonic::Request::new(RevokeGatewaySessionRequest {
            guid: guid.raw(),
            session_id: 99,
            superseded_by_epoch: 3,
        });
        let revoke_resp = service
            .revoke_gateway_session(revoke_req)
            .await
            .unwrap()
            .into_inner();
        assert!(revoke_resp.success);
        assert_eq!(router.get_route_by_guid(guid), None);
        assert!(!sinks.contains_key(&99));
    }

    #[tokio::test]
    async fn test_slowloris_handshake_timeout_disconnects_idle_client() {
        let router = Arc::new(SessionRouter::new());
        let server =
            Arc::new(GatewayServer::new(router).with_handshake_timeout(Duration::from_millis(50)));
        let listener = server.bind("127.0.0.1:0").await.unwrap();
        let local_addr = listener.local_addr().unwrap();

        let srv = server.clone();
        let server_task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            srv.handle_connection(socket, 123).await
        });

        let mut client_stream = TcpStream::connect(local_addr).await.unwrap();

        // Server should timeout and terminate connection because client sends no handshake
        let res = server_task.await.unwrap();
        assert!(res.is_err());

        // Client stream should read EOF
        let mut buf = [0u8; 10];
        let n = client_stream.read(&mut buf).await.unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn test_bounded_stream_backpressure_drops_when_saturated() {
        let router = Arc::new(SessionRouter::new());
        let server = Arc::new(GatewayServer::new(router));
        let session_id = 456;

        let (dtx, _drx) = mpsc::channel(10);
        let (stx, mut srx) = mpsc::channel(2); // tiny capacity of 2
        server
            .register_session_sink(session_id, SessionSink::new(dtx, stx))
            .unwrap();

        let pkt =
            ClientPacket::InteractionResult(shardspan_schema::client::InteractionResultPacket {
                action_id: 1,
                success: true,
                error_code: 0,
                payload: Vec::new(),
            });

        // First 2 sends succeed and fill the channel
        assert!(server
            .send_packet_to_session(session_id, &pkt)
            .await
            .unwrap());
        assert!(server
            .send_packet_to_session(session_id, &pkt)
            .await
            .unwrap());

        // Third send encounters backpressure and drops packet cleanly (returns false, doesn't panic)
        assert!(!server
            .send_packet_to_session(session_id, &pkt)
            .await
            .unwrap());

        // Drain one packet from the stream receiver
        assert!(srx.recv().await.is_some());

        // Now channel has slot again, next send succeeds
        assert!(server
            .send_packet_to_session(session_id, &pkt)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn test_gateway_drain_and_shutdown_clears_sinks_and_marks_unready() {
        let router = Arc::new(SessionRouter::new());
        let server = Arc::new(GatewayServer::new(router));

        let (dtx, _drx) = mpsc::channel(10);
        let (stx, mut srx) = mpsc::channel(10);
        server
            .register_session_sink(1001, SessionSink::new(dtx, stx))
            .unwrap();
        assert_eq!(server.active_sink_count().unwrap(), 1);

        let telemetry = shardspan_core::TelemetryServer::init().unwrap();
        telemetry.mark_ready();
        assert!(telemetry.is_ready());

        let hb_handle = tokio::spawn(async {
            std::future::pending::<()>().await;
        });

        let closed = server
            .drain_and_shutdown(
                &telemetry,
                Some(hb_handle),
                "http://127.0.0.1:59997",
                "gw-test-drain",
                Duration::from_millis(20),
            )
            .await;

        assert_eq!(closed, 1);
        assert!(!telemetry.is_ready());
        assert_eq!(server.active_sink_count().unwrap(), 0);
        // Sink sender was dropped, so receiver closes
        assert!(srx.recv().await.is_none());
    }

    #[test]
    fn test_parse_proto_partitions_filters_invalid_entries_and_trims_addresses() {
        use shardspan_schema::cluster::{BoundingBox, PartitionAssignment, Vector3};

        let proto = vec![
            PartitionAssignment {
                bounds: Some(BoundingBox {
                    min: Some(Vector3 {
                        x: -10.0,
                        y: -10.0,
                        z: -10.0,
                    }),
                    max: Some(Vector3 {
                        x: 10.0,
                        y: 10.0,
                        z: 10.0,
                    }),
                }),
                node_id: 1,
                node_address: "  127.0.0.1:50051  ".to_string(),
            },
            // Missing bounds
            PartitionAssignment {
                bounds: None,
                node_id: 2,
                node_address: "127.0.0.1:50052".to_string(),
            },
            // Empty address
            PartitionAssignment {
                bounds: Some(BoundingBox {
                    min: Some(Vector3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    }),
                    max: Some(Vector3 {
                        x: 5.0,
                        y: 5.0,
                        z: 5.0,
                    }),
                }),
                node_id: 3,
                node_address: "   ".to_string(),
            },
            // Non-finite coordinates
            PartitionAssignment {
                bounds: Some(BoundingBox {
                    min: Some(Vector3 {
                        x: f32::NAN,
                        y: 0.0,
                        z: 0.0,
                    }),
                    max: Some(Vector3 {
                        x: 5.0,
                        y: 5.0,
                        z: 5.0,
                    }),
                }),
                node_id: 4,
                node_address: "127.0.0.1:50054".to_string(),
            },
            // Inverted bounds (min.x > max.x)
            PartitionAssignment {
                bounds: Some(BoundingBox {
                    min: Some(Vector3 {
                        x: 20.0,
                        y: 0.0,
                        z: 0.0,
                    }),
                    max: Some(Vector3 {
                        x: 10.0,
                        y: 5.0,
                        z: 5.0,
                    }),
                }),
                node_id: 5,
                node_address: "127.0.0.1:50055".to_string(),
            },
        ];

        let parsed = parse_proto_partitions(&proto);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].node_id, 1);
        assert_eq!(parsed[0].node_address, "127.0.0.1:50051");
        assert_eq!(
            parsed[0].bounds,
            shardspan_core::BoundingBox3D::new((-10.0, -10.0, -10.0), (10.0, 10.0, 10.0))
        );
    }

    #[tokio::test]
    async fn test_gateway_heartbeat_syncs_topology_and_resolve_initial_node_balances_across_nodes()
    {
        use shardspan_core::BoundingBox3D;
        use shardspan_director::coordinator::GlobalOctreeCoordinator;
        use shardspan_director::registry::NodeRegistry;
        use shardspan_director::service::{bounding_box_3d_to_proto, DirectorServiceImpl};
        use shardspan_schema::cluster::director_service_server::{
            DirectorService, DirectorServiceServer,
        };
        use shardspan_schema::cluster::{RegisterNodeRequest, SplitReportRequest};

        let world = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
        let registry = Arc::new(tokio::sync::RwLock::new(NodeRegistry::new()));
        let coordinator = Arc::new(tokio::sync::RwLock::new(GlobalOctreeCoordinator::new(
            world,
        )));
        let director = DirectorServiceImpl::new(registry, coordinator);

        // Register two nodes and split world into 8 octants across them
        director
            .register_node(tonic::Request::new(RegisterNodeRequest {
                node_id: 1,
                listen_addr: "127.0.0.1:51001".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&world)),
            }))
            .await
            .unwrap();
        director
            .register_node(tonic::Request::new(RegisterNodeRequest {
                node_id: 2,
                listen_addr: "127.0.0.1:51002".to_string(),
                bounds: Some(bounding_box_3d_to_proto(&world)),
            }))
            .await
            .unwrap();
        let split_resp = director
            .report_split(tonic::Request::new(SplitReportRequest {
                node_id: 1,
                original_bounds: Some(bounding_box_3d_to_proto(&world)),
                child_bounds: vec![],
                total_entities: 80,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(split_resp.acknowledged);
        assert_eq!(split_resp.topology_epoch, 2);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let director_addr = listener.local_addr().unwrap();
        let incoming =
            tonic::transport::server::TcpIncoming::from_listener(listener, true, None).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let dir_handle = tokio::spawn(async move {
            let _ = tonic::transport::Server::builder()
                .add_service(DirectorServiceServer::new(director))
                .serve_with_incoming_shutdown(incoming, async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });

        let router = Arc::new(SessionRouter::new());
        let server =
            GatewayServer::new(Arc::clone(&router)).with_default_node_address("127.0.0.1:59999");

        // Before heartbeat sync, resolve_initial_node falls back to default_node
        let g0 = Guid::new(EntityType::Player, 1, 1);
        assert_eq!(
            server.resolve_initial_node(g0).await.unwrap(),
            "127.0.0.1:59999"
        );

        let hb_handle = GatewayServer::spawn_heartbeat_loop_with_router(
            format!("http://{director_addr}"),
            "gw-topo-test".to_string(),
            "us-east".to_string(),
            "127.0.0.1:8080".to_string(),
            "127.0.0.1:50050".to_string(),
            "127.0.0.1:8081".to_string(),
            1000,
            server.session_sinks(),
            Some(Arc::clone(&router)),
        );

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while router.topology_epoch() < 2 || router.get_topology_partitions().len() != 8 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "gateway heartbeat did not sync topology partitions in time"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        assert_eq!(router.topology_epoch(), 2);
        assert_eq!(router.get_topology_partitions().len(), 8);

        // New player sessions at default spawn (0, 0, 5) now balance across both nodes
        let pick1 = server
            .resolve_initial_node(Guid::new(EntityType::Player, 1, 10))
            .await
            .unwrap();
        let pick2 = server
            .resolve_initial_node(Guid::new(EntityType::Player, 1, 11))
            .await
            .unwrap();
        let picks: std::collections::HashSet<String> = [pick1, pick2].into_iter().collect();
        assert_eq!(
            picks,
            ["127.0.0.1:51001".to_string(), "127.0.0.1:51002".to_string()]
                .into_iter()
                .collect()
        );

        // Existing GUID route still takes precedence over topology selection
        let existing_guid = Guid::new(EntityType::Player, 1, 42);
        router.register_session(42, existing_guid, "127.0.0.1:51002".to_string());
        assert_eq!(
            server.resolve_initial_node(existing_guid).await.unwrap(),
            "127.0.0.1:51002"
        );

        hb_handle.abort();
        let _ = shutdown_tx.send(());
        let _ = dir_handle.await;
    }
}
