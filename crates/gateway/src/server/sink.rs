use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use dashmap::DashMap;
use tokio::sync::mpsc;

use super::dispatcher::{PacketDispatcher, DEFAULT_STREAM_CHANNEL_CAPACITY};
use super::intercept::GatewayInterceptHandler;
use super::{GatewayError, RoutedPacket};
use crate::backhaul::{BackhaulChannel, BackhaulError, BackhaulPool, BackhaulState};
use crate::router::SessionRouter;
use crate::social::GatewaySubscriptionManager;
use shardspan_core::{EntityType, Guid};
use shardspan_schema::client::{AuthResponsePacket, ClientPacket, PongPacket};
use shardspan_schema::cluster::node_service_client::NodeServiceClient;
use shardspan_schema::cluster::ForwardClientPacketRequest;
use shardspan_storage::cache::SessionCacheBackend;
use tracing::Instrument;

/// Sinks for forwarding outgoing packets to a connected client session.
#[derive(Clone)]
pub struct SessionSink {
    /// Bounded channel for unreliable datagrams (e.g. movement, entity deltas). Drops on full.
    pub datagram_tx: mpsc::Sender<Bytes>,
    /// Bounded channel for reliable packets (e.g. interaction results, trades, auth). Drops or disconnects on backpressure.
    pub stream_tx: mpsc::Sender<Bytes>,
}

impl SessionSink {
    pub fn new(datagram_tx: mpsc::Sender<Bytes>, stream_tx: mpsc::Sender<Bytes>) -> Self {
        Self {
            datagram_tx,
            stream_tx,
        }
    }
}

impl From<mpsc::Sender<Bytes>> for SessionSink {
    fn from(datagram_tx: mpsc::Sender<Bytes>) -> Self {
        let (stream_tx, _) = mpsc::channel(DEFAULT_STREAM_CHANNEL_CAPACITY);
        Self {
            datagram_tx,
            stream_tx,
        }
    }
}

/// RAII guard that ensures session routes, sinks, and writer tasks are cleanly
/// deregistered when a client connection handler terminates or is cancelled.
pub struct SessionDropGuard {
    pub session_id: u64,
    pub router: Arc<SessionRouter>,
    pub session_sinks: Arc<DashMap<u64, SessionSink>>,
    pub cache: Option<Arc<dyn SessionCacheBackend>>,
    pub subscription_manager: Option<Arc<GatewaySubscriptionManager>>,
    pub writer_handle: Option<tokio::task::JoinHandle<()>>,
    pub intercept_handler: Option<Arc<crate::server::intercept::GatewayInterceptHandler>>,
}

impl Drop for SessionDropGuard {
    fn drop(&mut self) {
        let _ = self.router.remove_session(self.session_id);
        self.session_sinks.remove(&self.session_id);
        metrics::gauge!("mmo_gateway_active_sessions").set(self.session_sinks.len() as f64);
        if let Some(ref intercept) = self.intercept_handler {
            intercept.remove_session(self.session_id);
        } else if let Some(ref sub_mgr) = self.subscription_manager {
            sub_mgr.remove_session(self.session_id);
        }
        if let Some(ref handle) = self.writer_handle {
            handle.abort();
        }
        if let Some(ref cache) = self.cache {
            let cache = cache.clone();
            let session_id = self.session_id;
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let _ = cache.remove_session(session_id).await;
                });
            }
        }
    }
}

/// Constructs a `ClientPacket::Pong` echoing `client_timestamp` with the current server UNIX epoch milliseconds.
pub fn build_pong_packet(client_timestamp: u64) -> ClientPacket {
    let server_timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    ClientPacket::Pong(PongPacket {
        client_timestamp,
        server_timestamp,
    })
}

/// Registers an unauthenticated (PoC) session in the router, subscribes it to `"chat:global"`,
/// and returns the resulting `ClientPacket::AuthResponse`.
pub fn handle_unauthenticated_auth_request(
    session_id: u64,
    router: &SessionRouter,
    default_node_address: Option<&str>,
    intercept_handler: Option<&GatewayInterceptHandler>,
) -> ClientPacket {
    let default_guid = Guid::new(EntityType::Player, 1, (session_id & 0xFFFF_FFFF) as u32);
    let assigned_node = router
        .get_route_by_session(session_id)
        .or_else(|| router.select_node_for_new_session(Some((0.0, 0.0, 5.0)), default_node_address))
        .unwrap_or_else(|| "127.0.0.1:50052".to_string());
    router.register_session(session_id, default_guid, assigned_node.clone());
    if let Some(handler) = intercept_handler {
        let _ = handler
            .subscription_manager
            .subscribe(session_id, "chat:global".to_string());
    }
    ClientPacket::AuthResponse(AuthResponsePacket {
        success: true,
        error_code: 0,
        session_id,
        player_guid: default_guid.raw(),
        assigned_node,
        error_message: String::new(),
    })
}

/// Spawns the persistent per-node gRPC backhaul worker consuming packets from `rx`.
fn spawn_backhaul_worker(
    node_addr: String,
    ch_clone: Arc<BackhaulChannel>,
    mut rx: mpsc::Receiver<RoutedPacket>,
) {
    tokio::spawn(async move {
        let endpoint = if node_addr.starts_with("http") {
            node_addr
        } else {
            format!("http://{}", node_addr)
        };
        let mut client_opt = None;
        let probe_duration = std::time::Duration::from_millis(ch_clone.probe_interval_ms());
        let mut probe_interval = tokio::time::interval(probe_duration);
        probe_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                pkt_opt = rx.recv() => {
                    match pkt_opt {
                        Some(packet) => {
                            let opcode = packet.packet.opcode().as_str();
                            let span = tracing::info_span!(
                                "client_packet_forward",
                                session_id = packet.session_id,
                                opcode = opcode,
                                target_node = %endpoint
                            );
                            async {
                                if client_opt.is_none() {
                                    client_opt =
                                        NodeServiceClient::connect(endpoint.clone()).await.ok();
                                }
                                if let Some(ref mut client) = client_opt {
                                    let req = ForwardClientPacketRequest {
                                        session_id: packet.session_id,
                                        guid: packet.guid.map(|g| g.raw()).unwrap_or(0),
                                        packet_data: packet.packet.encode(),
                                        session_epoch: packet.session_epoch,
                                    };
                                    match client.forward_client_packet(req).await {
                                        Ok(_) => ch_clone.record_success(),
                                        Err(e) => {
                                            ch_clone.record_failure();
                                            tracing::error!(error = %e, "Failed forwarding client packet to node");
                                            client_opt = None;
                                        }
                                    }
                                } else {
                                    ch_clone.record_failure();
                                }
                            }
                            .instrument(span)
                            .await;
                        }
                        None => break,
                    }
                }
                _ = probe_interval.tick() => {
                    if ch_clone.state() == BackhaulState::HalfOpen {
                        if client_opt.is_none() {
                            client_opt =
                                NodeServiceClient::connect(endpoint.clone()).await.ok();
                        }
                        if let Some(ref mut client) = client_opt {
                            let probe_req = ForwardClientPacketRequest {
                                session_id: 0,
                                guid: 0,
                                packet_data: ClientPacket::Ping(
                                    shardspan_schema::client::PingPacket {
                                        timestamp: std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .unwrap_or_default()
                                            .as_millis() as u64,
                                    },
                                )
                                .encode(),
                                session_epoch: 0,
                            };
                            match client.forward_client_packet(probe_req).await {
                                Ok(_) => {
                                    ch_clone.record_success();
                                    tracing::info!(
                                        target_node = %endpoint,
                                        "Backhaul circuit breaker successfully recovered to Connected via probe"
                                    );
                                }
                                Err(e) => {
                                    ch_clone.record_failure();
                                    tracing::debug!(
                                        target_node = %endpoint,
                                        error = %e,
                                        "Backhaul probe failed"
                                    );
                                    client_opt = None;
                                }
                            }
                        } else {
                            ch_clone.record_failure();
                        }
                    }
                }
            }
        }
    });
}

/// Dispatches a routed client packet directly from a session task into `BackhaulPool`.
///
/// Spawns a persistent per-node gRPC backhaul worker the first time a node address is seen,
/// and falls back to another healthy node if the target node's circuit breaker is open.
pub fn dispatch_to_backhaul(
    backhaul_pool: &Arc<BackhaulPool>,
    router: &SessionRouter,
    mut pkt: RoutedPacket,
) {
    let (ch, rx_opt) = backhaul_pool.get_or_create(&pkt.node_address);
    if let Some(rx) = rx_opt {
        spawn_backhaul_worker(pkt.node_address.clone(), ch, rx);
    }
    if let Err(e) = backhaul_pool.send_packet(pkt.clone()) {
        match e {
            BackhaulError::CircuitBreakerOpen(ref dead_node)
            | BackhaulError::NodeUnreachable(ref dead_node) => {
                let healthy = backhaul_pool.healthy_channels();
                if let Some(fallback_node) = healthy.into_iter().find(|addr| addr != dead_node) {
                    tracing::warn!(
                        dead_node = %dead_node,
                        fallback_node = %fallback_node,
                        "Reassigning routes from broken node to healthy node"
                    );
                    router.reassign_node_routes(dead_node, &fallback_node);
                    pkt.node_address = fallback_node;
                    if let Err(err) = backhaul_pool.send_packet(pkt) {
                        tracing::error!(
                            error = ?err,
                            "Failed forwarding packet to reassigned node"
                        );
                    }
                } else {
                    tracing::warn!(error = ?e, "Failed forwarding packet to BackhaulPool");
                }
            }
            _ => {
                tracing::warn!(error = ?e, "Failed forwarding packet to BackhaulPool");
            }
        }
    }
}

/// Runs edge packet interceptors, dispatches the packet to the session's assigned node, and forwards it.
pub async fn process_authenticated_packet(
    session_id: u64,
    packet: ClientPacket,
    dispatcher: &PacketDispatcher,
    packet_tx: &Option<mpsc::Sender<RoutedPacket>>,
    backhaul_pool: Option<&Arc<BackhaulPool>>,
    intercept_handler: Option<&GatewayInterceptHandler>,
) -> Result<(), GatewayError> {
    if let Some(handler) = intercept_handler {
        if handler.handle_packet(session_id, &packet).await {
            return Ok(());
        }
    }

    let routed = dispatcher.dispatch_packet(session_id, packet)?;
    if let Some(ref tx) = packet_tx {
        let _ = tx.send(routed).await;
    } else if let Some(pool) = backhaul_pool {
        dispatch_to_backhaul(pool, dispatcher.router(), routed);
    }
    Ok(())
}
