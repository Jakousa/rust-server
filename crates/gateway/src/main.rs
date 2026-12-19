use shardspan_gateway::{
    collect_tls_alt_names, load_pem_certs_and_key, EdgeAuthenticator, GatewayMarketplaceService,
    GatewayServer, SessionRouter,
};
use shardspan_storage::cache::{MemoryCache, RedisCache, SessionCacheBackend};
use shardspan_storage::{
    Database, MarketplaceRepository, MemorySocialBus, RedisSocialBus, SocialBus,
};
use std::path::PathBuf;
use std::sync::Arc;

fn parse_bool_env(val: Option<&str>, default: bool) -> bool {
    match val.map(|v| v.trim().to_ascii_lowercase()) {
        Some(ref s) if matches!(s.as_str(), "1" | "true" | "yes" | "on") => true,
        Some(ref s) if matches!(s.as_str(), "0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

fn non_empty_env(val: Option<String>) -> Option<String> {
    val.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[derive(Debug, Clone)]
struct GatewayDaemonConfig {
    listen_addr: String,
    quic_addr: Option<String>,
    quic_cert_path: Option<PathBuf>,
    quic_key_path: Option<PathBuf>,
    wt_bind_addr: String,
    ws_bind_addr: String,
    ws_tls_enabled: bool,
    admin_addr: std::net::SocketAddr,
    grpc_addr: std::net::SocketAddr,
    default_node_addr: String,
    director_addr: String,
    gateway_id: String,
    region: String,
    probe_addr: String,
    capacity: u32,
    redis_url: Option<String>,
    jwt_secret: Option<String>,
    jwt_issuer: Option<String>,
    jwt_audience: Option<String>,
    handover_secret: Option<String>,
    auth_required: bool,
    social_enabled: bool,
    marketplace_enabled: bool,
    database_url: Option<String>,
}

impl GatewayDaemonConfig {
    fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    fn from_lookup<F>(mut get_env: F) -> Result<Self, Box<dyn std::error::Error>>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let listen_addr =
            non_empty_env(get_env("LISTEN_ADDR")).unwrap_or_else(|| "0.0.0.0:8080".to_string());

        let quic_addr = match non_empty_env(get_env("GATEWAY_QUIC_ADDR")) {
            Some(v) if matches!(v.to_ascii_lowercase().as_str(), "disabled" | "none" | "off") => {
                None
            }
            Some(v) => Some(v),
            None => Some("0.0.0.0:4434".to_string()),
        };

        let quic_cert_path = non_empty_env(get_env("GATEWAY_QUIC_CERT_PATH")).map(PathBuf::from);
        let quic_key_path = non_empty_env(get_env("GATEWAY_QUIC_KEY_PATH")).map(PathBuf::from);

        let wt_bind_addr = non_empty_env(get_env("WEBTRANSPORT_ADDR"))
            .unwrap_or_else(|| "0.0.0.0:4433".to_string());
        let ws_bind_addr =
            non_empty_env(get_env("WEBSOCKET_ADDR")).unwrap_or_else(|| "0.0.0.0:8443".to_string());
        let ws_tls_enabled = parse_bool_env(get_env("WEBSOCKET_TLS").as_deref(), false);

        let admin_addr: std::net::SocketAddr = non_empty_env(get_env("ADMIN_ADDR"))
            .unwrap_or_else(|| "0.0.0.0:9091".to_string())
            .parse()?;

        let grpc_addr: std::net::SocketAddr = non_empty_env(get_env("GRPC_ADDR"))
            .unwrap_or_else(|| "0.0.0.0:50050".to_string())
            .parse()?;

        let default_node_addr = non_empty_env(get_env("DEFAULT_NODE_ADDR"))
            .unwrap_or_else(|| "127.0.0.1:50052".to_string());
        let director_addr = non_empty_env(get_env("DIRECTOR_ADDR"))
            .unwrap_or_else(|| "http://127.0.0.1:50051".to_string());
        let gateway_id =
            non_empty_env(get_env("GATEWAY_ID")).unwrap_or_else(|| "gw-local-1".to_string());
        let region = non_empty_env(get_env("REGION")).unwrap_or_else(|| "us-east".to_string());
        let probe_addr =
            non_empty_env(get_env("PROBE_ADDR")).unwrap_or_else(|| "0.0.0.0:8081".to_string());
        let capacity: u32 = non_empty_env(get_env("CAPACITY"))
            .unwrap_or_else(|| "10000".to_string())
            .parse()
            .unwrap_or(10000);

        let redis_url = non_empty_env(get_env("REDIS_URL"));
        let jwt_secret = non_empty_env(get_env("GATEWAY_JWT_SECRET"));
        let jwt_issuer = non_empty_env(get_env("GATEWAY_JWT_ISSUER"));
        let jwt_audience = non_empty_env(get_env("GATEWAY_JWT_AUDIENCE"));
        let handover_secret = non_empty_env(get_env("GATEWAY_HANDOVER_SECRET"));
        let auth_required = parse_bool_env(get_env("GATEWAY_AUTH_REQUIRED").as_deref(), false);

        if auth_required && jwt_secret.is_none() {
            return Err(
                "GATEWAY_AUTH_REQUIRED is enabled but GATEWAY_JWT_SECRET is not set".into(),
            );
        }

        let social_enabled = parse_bool_env(get_env("GATEWAY_SOCIAL_ENABLED").as_deref(), true);
        let database_url = non_empty_env(get_env("DATABASE_URL"));
        let marketplace_enabled = parse_bool_env(
            get_env("GATEWAY_MARKETPLACE_ENABLED").as_deref(),
            database_url.is_some(),
        );

        Ok(Self {
            listen_addr,
            quic_addr,
            quic_cert_path,
            quic_key_path,
            wt_bind_addr,
            ws_bind_addr,
            ws_tls_enabled,
            admin_addr,
            grpc_addr,
            default_node_addr,
            director_addr,
            gateway_id,
            region,
            probe_addr,
            capacity,
            redis_url,
            jwt_secret,
            jwt_issuer,
            jwt_audience,
            handover_secret,
            auth_required,
            social_enabled,
            marketplace_enabled,
            database_url,
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = GatewayDaemonConfig::from_env()?;
    let listen_addr = cfg.listen_addr;
    let wt_bind_addr = cfg.wt_bind_addr;
    let ws_bind_addr = cfg.ws_bind_addr;
    let ws_tls_enabled = cfg.ws_tls_enabled;
    let admin_addr = cfg.admin_addr;
    let grpc_addr = cfg.grpc_addr;
    let default_node_addr = cfg.default_node_addr;
    let director_addr = cfg.director_addr;
    let gateway_id = cfg.gateway_id;
    let region = cfg.region;
    let probe_addr = cfg.probe_addr;
    let capacity = cfg.capacity;
    let redis_url = cfg.redis_url;

    println!("============================================================");
    println!("          MMO Edge Gateway Daemon Initialized               ");
    println!("============================================================");
    println!("Gateway ID          : {gateway_id}");
    println!("Region              : {region}");
    println!("Listen Address      : {listen_addr} (TCP)");
    println!(
        "QUIC Address        : {}",
        cfg.quic_addr.as_deref().unwrap_or("Disabled")
    );
    println!("WebTransport Address: {wt_bind_addr} (UDP)");
    println!(
        "WebSocket Address   : {ws_bind_addr} ({})",
        if ws_tls_enabled { "WSS/TCP" } else { "WS/TCP" }
    );
    println!("Probe Address       : {probe_addr}");
    println!("Capacity            : {capacity}");
    println!("Admin Address       : {admin_addr}");
    println!("gRPC Address        : {grpc_addr}");
    println!("Default Node Route  : {default_node_addr}");
    println!("Director Address    : {director_addr}");
    println!(
        "Session Cache       : {}",
        redis_url
            .as_deref()
            .unwrap_or("In-Memory (REDIS_URL not set)")
    );
    println!(
        "Edge JWT Auth       : {}",
        if cfg.jwt_secret.is_some() {
            if cfg.auth_required {
                "Enabled (Required)"
            } else {
                "Enabled"
            }
        } else {
            "Disabled (PoC unauthenticated mode)"
        }
    );
    println!(
        "Social Pub/Sub      : {}",
        if cfg.social_enabled {
            if redis_url.is_some() {
                "Enabled (RedisSocialBus)"
            } else {
                "Enabled (MemorySocialBus)"
            }
        } else {
            "Disabled"
        }
    );
    println!(
        "Edge Marketplace    : {}",
        if cfg.marketplace_enabled {
            cfg.database_url
                .as_deref()
                .unwrap_or("Enabled (In-Memory SQLite)")
        } else {
            "Disabled"
        }
    );
    println!("------------------------------------------------------------");

    let telemetry = shardspan_core::TelemetryServer::init()?;
    telemetry.spawn(admin_addr);

    let cache: Arc<dyn SessionCacheBackend> = match redis_url {
        Some(ref url) => match RedisCache::new(url) {
            Ok(rc) => {
                println!("[Gateway] Connected to Redis session cache at {url}");
                Arc::new(rc)
            }
            Err(e) => {
                eprintln!(
                    "[Gateway] Failed to connect to Redis ({e}), falling back to MemoryCache"
                );
                Arc::new(MemoryCache::new())
            }
        },
        None => Arc::new(MemoryCache::new()),
    };

    let connection_semaphore = Arc::new(tokio::sync::Semaphore::new(capacity as usize));
    let router = Arc::new(SessionRouter::new());
    let mut server_builder = GatewayServer::new(router)
        .with_cache(cache)
        .with_default_node_address(default_node_addr.clone())
        .with_connection_semaphore(Arc::clone(&connection_semaphore));

    if let Some(ref secret) = cfg.jwt_secret {
        let mut auth = EdgeAuthenticator::new_hs256(
            secret.as_bytes(),
            cfg.jwt_issuer.clone(),
            cfg.jwt_audience.clone(),
        );
        if let Some(ref handover_secret) = cfg.handover_secret {
            auth = auth.with_handover_secret(handover_secret.as_bytes().to_vec());
        }
        server_builder = server_builder.with_authenticator(Arc::new(auth));
        println!("[Gateway] Edge JWT authenticator enabled (HS256)");
    }

    if cfg.social_enabled {
        let social_bus: Arc<dyn SocialBus> = match redis_url {
            Some(ref url) => match RedisSocialBus::new(url) {
                Ok(bus) => {
                    println!("[Gateway] Connected to Redis social pub/sub at {url}");
                    Arc::new(bus)
                }
                Err(e) => {
                    eprintln!(
                        "[Gateway] Failed to connect to RedisSocialBus ({e}), falling back to MemorySocialBus"
                    );
                    Arc::new(MemorySocialBus::new())
                }
            },
            None => Arc::new(MemorySocialBus::new()),
        };
        server_builder = server_builder.with_social_bus(social_bus);
    }

    if cfg.marketplace_enabled {
        let db = match cfg.database_url {
            Some(ref url) => Database::connect(url).await?,
            None => Database::connect_memory().await?,
        };
        let repo = Arc::new(MarketplaceRepository::new(db));
        let marketplace = Arc::new(GatewayMarketplaceService::new(repo));
        server_builder = server_builder.with_marketplace(marketplace);
        println!("[Gateway] Edge marketplace interceptor enabled");
    }

    let server = Arc::new(server_builder);

    let (grpc_shutdown_tx, grpc_shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let grpc_service = server.create_service();
    let grpc_handle = tokio::spawn(async move {
        println!("[Gateway] gRPC Service listening on {grpc_addr}");
        if let Err(e) = tonic::transport::Server::builder()
            .add_service(grpc_service.into_server())
            .serve_with_shutdown(grpc_addr, async move {
                let _ = grpc_shutdown_rx.await;
            })
            .await
        {
            eprintln!("[Gateway] gRPC Server failed: {e}");
        }
    });

    // Spawn UDP Anycast Probe Responder
    match tokio::net::UdpSocket::bind(&probe_addr).await {
        Ok(probe_sock) => {
            let sinks = server.session_sinks();
            let active_counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let s_counter = Arc::clone(&active_counter);
            let s_region = region.clone();
            tokio::spawn(async move {
                shardspan_gateway::probe::run_probe_server(
                    probe_sock, s_region, capacity, s_counter,
                )
                .await;
            });

            // Keep active session counter synchronized for lock-free probing
            let s_counter_sync = Arc::clone(&active_counter);
            let sinks_sync = Arc::clone(&sinks);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
                    s_counter_sync.store(
                        sinks_sync.len() as u32,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                }
            });
            println!("Anycast Latency & Health Probe active on UDP {probe_addr}");
        }
        Err(e) => {
            eprintln!("[Gateway] Failed to bind probe socket on {probe_addr}: {e}");
        }
    }

    // Spawn Director Gateway Heartbeat Loop
    let heartbeat_handle = GatewayServer::spawn_heartbeat_loop_with_router(
        director_addr.clone(),
        gateway_id.clone(),
        region,
        listen_addr.clone(),
        grpc_addr.to_string(),
        probe_addr,
        capacity,
        server.session_sinks(),
        Some(Arc::clone(server.router())),
    );

    // Bind and launch Native QUIC UDP listener
    let mut quic_shutdown_tx = None;
    if let Some(ref quic_bind_addr) = cfg.quic_addr {
        if let Ok(quic_addr) = quic_bind_addr.parse::<std::net::SocketAddr>() {
            let bind_res = match (&cfg.quic_cert_path, &cfg.quic_key_path) {
                (Some(cert_path), Some(key_path)) => {
                    match load_pem_certs_and_key(cert_path, key_path) {
                        Ok((certs, key)) => server.bind_quic(quic_addr, certs, key),
                        Err(e) => {
                            eprintln!("[Gateway] Failed to load QUIC TLS certs: {e}");
                            let alt_names = collect_tls_alt_names(&["GATEWAY_QUIC_ALT_NAMES"]);
                            let alt_refs: Vec<&str> =
                                alt_names.iter().map(String::as_str).collect();
                            server.bind_quic_self_signed(quic_addr, &alt_refs)
                        }
                    }
                }
                _ => {
                    let alt_names = collect_tls_alt_names(&["GATEWAY_QUIC_ALT_NAMES"]);
                    let alt_refs: Vec<&str> = alt_names.iter().map(String::as_str).collect();
                    server.bind_quic_self_signed(quic_addr, &alt_refs)
                }
            };

            match bind_res {
                Ok(quic_endpoint) => {
                    println!("[Gateway] Native QUIC UDP listener bound on UDP {quic_addr}");
                    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
                    quic_shutdown_tx = Some(tx);
                    let quic_server = Arc::clone(&server);
                    let quic_sem = Arc::clone(&connection_semaphore);
                    let quic_default_node = default_node_addr.clone();
                    tokio::spawn(async move {
                        loop {
                            tokio::select! {
                                _ = &mut rx => {
                                    quic_endpoint.close(0u32.into(), b"shutdown");
                                    break;
                                }
                                incoming_opt = quic_endpoint.accept() => {
                                    let Some(incoming) = incoming_opt else {
                                        break;
                                    };
                                    let Ok(permit) = quic_sem.clone().try_acquire_owned() else {
                                        metrics::counter!("mmo_gateway_connections_rejected_max_capacity")
                                            .increment(1);
                                        continue;
                                    };
                                    let session_id = quic_server.next_session_id();
                                    let srv = Arc::clone(&quic_server);
                                    let target_node = srv
                                        .router()
                                        .select_node_for_new_session(
                                            Some((0.0, 0.0, 5.0)),
                                            Some(&quic_default_node),
                                        )
                                        .unwrap_or_else(|| quic_default_node.clone());
                                    let _ = srv.register_session_fallback(session_id, target_node);
                                    tokio::spawn(async move {
                                        let _permit = permit;
                                        match incoming.await {
                                            Ok(conn) => {
                                                let _ = srv.handle_quic_connection(conn, session_id).await;
                                            }
                                            Err(e) => {
                                                tracing::debug!(error = %e, "QUIC incoming handshake failed");
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
                }
                Err(e) => {
                    eprintln!("[Gateway] Failed to bind QUIC UDP listener on {quic_addr}: {e}");
                }
            }
        } else {
            eprintln!("[Gateway] Invalid GATEWAY_QUIC_ADDR: {quic_bind_addr}");
        }
    }

    // Bind and launch WebTransport HTTP/3 listener (with self-signed cert discovery)
    let mut wt_shutdown_tx = None;
    if let Ok(wt_addr) = wt_bind_addr.parse::<std::net::SocketAddr>() {
        match server.bind_webtransport(wt_addr).await {
            Ok(wt_server) => {
                let digest = wt_server.cert_digest().to_string();
                println!("[Gateway] WebTransport HTTP/3 listener bound on UDP {wt_addr}");
                println!("[Gateway] WebTransport SHA-256 Certificate Fingerprint: {digest}");
                telemetry.set_cert_hash(&digest);

                let (_wt_handle, tx) = wt_server.run_background();
                wt_shutdown_tx = Some(tx);
            }
            Err(e) => {
                eprintln!(
                    "[Gateway] Failed to bind WebTransport HTTP/3 listener on {wt_addr}: {e}"
                );
            }
        }
    } else {
        eprintln!("[Gateway] Invalid WEBTRANSPORT_ADDR: {wt_bind_addr}");
    }

    // Bind and launch WebSocket / TLS over TCP fallback listener
    let mut ws_shutdown_tx = None;
    if let Ok(ws_addr) = ws_bind_addr.parse::<std::net::SocketAddr>() {
        let ws_res = if ws_tls_enabled {
            match shardspan_gateway::build_ws_tls_server_config() {
                Ok(cfg) => server.bind_websocket_tls(ws_addr, cfg).await,
                Err(e) => Err(e),
            }
        } else {
            server.bind_websocket(ws_addr).await
        };

        match ws_res {
            Ok(ws_server) => {
                let proto = if ws_server.is_tls() { "WSS" } else { "WS" };
                println!("[Gateway] WebSocket ({proto}) fallback listener bound on TCP {ws_addr}");
                let (_ws_handle, tx) = ws_server.run_background();
                ws_shutdown_tx = Some(tx);
            }
            Err(e) => {
                eprintln!("[Gateway] Failed to bind WebSocket fallback listener on {ws_addr}: {e}");
            }
        }
    } else {
        eprintln!("[Gateway] Invalid WEBSOCKET_ADDR: {ws_bind_addr}");
    }

    let listener = server.bind(&listen_addr).await?;
    telemetry.mark_ready();
    println!("Edge Gateway actively listening for client connections on {listen_addr}");

    let shutdown_fut = shardspan_core::shutdown_signal();
    tokio::pin!(shutdown_fut);

    loop {
        tokio::select! {
            _ = &mut shutdown_fut => {
                println!("[Gateway] Shutdown signal received, stopping TCP accept loop...");
                break;
            }
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((socket, _remote_addr)) => {
                        let permit = match connection_semaphore.clone().try_acquire_owned() {
                            Ok(permit) => permit,
                            Err(_) => {
                                metrics::counter!("mmo_gateway_connections_rejected_max_capacity")
                                    .increment(1);
                                eprintln!(
                                    "[Gateway] Connection rejected: maximum capacity ({capacity}) reached"
                                );
                                continue;
                            }
                        };

                        let session_id = server.next_session_id();
                        let server_clone = Arc::clone(&server);
                        let target_node = server_clone
                            .router()
                            .select_node_for_new_session(
                                Some((0.0, 0.0, 5.0)),
                                Some(&default_node_addr),
                            )
                            .unwrap_or_else(|| default_node_addr.clone());

                        // Register initial session routing to default node
                        let _ = server_clone.register_session_fallback(session_id, target_node);

                        tokio::spawn(async move {
                            let _permit = permit;
                            if let Err(e) = server_clone.handle_connection(socket, session_id).await {
                                // Connection ended or error
                                let _ = e;
                            }
                        });
                    }
                    Err(e) => {
                        eprintln!("[Gateway] Failed to accept client connection: {e}");
                    }
                }
            }
        }
    }

    if let Some(tx) = quic_shutdown_tx {
        let _ = tx.send(());
    }
    if let Some(tx) = wt_shutdown_tx {
        let _ = tx.send(());
    }
    if let Some(tx) = ws_shutdown_tx {
        let _ = tx.send(());
    }
    let drained = server
        .drain_and_shutdown(
            &telemetry,
            Some(heartbeat_handle),
            &director_addr,
            &gateway_id,
            std::time::Duration::from_secs(3),
        )
        .await;
    let _ = grpc_shutdown_tx.send(());
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), grpc_handle).await;
    println!("[Gateway] Clean shutdown complete (closed {drained} active session(s)).");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn test_gateway_daemon_config_defaults() {
        let env: HashMap<&str, &str> = HashMap::new();
        let cfg = GatewayDaemonConfig::from_lookup(|k| env.get(k).map(|v| (*v).to_string()))
            .expect("default config should succeed");

        assert_eq!(cfg.listen_addr, "0.0.0.0:8080");
        assert_eq!(cfg.quic_addr.as_deref(), Some("0.0.0.0:4434"));
        assert!(!cfg.auth_required);
        assert!(cfg.jwt_secret.is_none());
        assert!(cfg.social_enabled);
        assert!(!cfg.marketplace_enabled);
    }

    #[test]
    fn test_gateway_daemon_config_subsystems_enabled() {
        let mut env = HashMap::new();
        env.insert("GATEWAY_QUIC_ADDR", "127.0.0.1:14434");
        env.insert("GATEWAY_JWT_SECRET", "super_secret_key");
        env.insert("GATEWAY_JWT_ISSUER", "mmo-auth");
        env.insert("GATEWAY_JWT_AUDIENCE", "shardspan-gateway");
        env.insert("GATEWAY_AUTH_REQUIRED", "true");
        env.insert("GATEWAY_SOCIAL_ENABLED", "true");
        env.insert("GATEWAY_MARKETPLACE_ENABLED", "true");
        env.insert("DATABASE_URL", "sqlite::memory:");

        let cfg = GatewayDaemonConfig::from_lookup(|k| env.get(k).map(|v| (*v).to_string()))
            .expect("explicit config should succeed");

        assert_eq!(cfg.quic_addr.as_deref(), Some("127.0.0.1:14434"));
        assert!(cfg.auth_required);
        assert_eq!(cfg.jwt_secret.as_deref(), Some("super_secret_key"));
        assert_eq!(cfg.jwt_issuer.as_deref(), Some("mmo-auth"));
        assert_eq!(cfg.jwt_audience.as_deref(), Some("shardspan-gateway"));
        assert!(cfg.social_enabled);
        assert!(cfg.marketplace_enabled);
        assert_eq!(cfg.database_url.as_deref(), Some("sqlite::memory:"));
    }

    #[test]
    fn test_gateway_daemon_config_auth_required_without_secret_fails() {
        let mut env = HashMap::new();
        env.insert("GATEWAY_AUTH_REQUIRED", "true");

        let err = GatewayDaemonConfig::from_lookup(|k| env.get(k).map(|v| (*v).to_string()))
            .expect_err("auth_required without secret should fail");
        assert!(err.to_string().contains("GATEWAY_JWT_SECRET"));
    }

    #[test]
    fn test_gateway_daemon_config_disable_flags() {
        let mut env = HashMap::new();
        env.insert("GATEWAY_QUIC_ADDR", "disabled");
        env.insert("GATEWAY_SOCIAL_ENABLED", "false");
        env.insert("DATABASE_URL", "sqlite::memory:");
        env.insert("GATEWAY_MARKETPLACE_ENABLED", "false");

        let cfg = GatewayDaemonConfig::from_lookup(|k| env.get(k).map(|v| (*v).to_string()))
            .expect("disable flags should succeed");

        assert!(cfg.quic_addr.is_none());
        assert!(!cfg.social_enabled);
        assert!(!cfg.marketplace_enabled);
    }
}
