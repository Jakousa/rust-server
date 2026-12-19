//! Integration tests verifying that `GatewayServer::new` (with direct `BackhaulPool` dispatch,
//! no `packet_tx` funnel) works end-to-end with QUIC, Edge JWT Auth, Social Pub/Sub, and
//! Edge Marketplace subsystems wired together.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use shardspan_core::guid::{EntityType, Guid};
use shardspan_core::BoundingBox3D;
use shardspan_gateway::{
    EdgeAuthenticator, GatewayMarketplaceService, GatewayServer, QuicClientSession, SessionRouter,
};
use shardspan_schema::client::{
    AuthRequestPacket, ClientPacket, InteractionPacket, InteractionType, MarketQueryRequestPacket,
    MovementPacket, SocialSubscribePacket, Vec3,
};
use shardspan_storage::{Database, MarketplaceRepository, MemorySocialBus};
use tokio_tungstenite::tungstenite::Message;

use crate::common::TestClusterBuilder;

const TEST_JWT_SECRET: &[u8] = b"daemon_wiring_test_jwt_secret_key_32bytes!";

#[tokio::test]
async fn test_gateway_direct_backhaul_with_quic_auth_social_and_marketplace() {
    let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
    let cluster = TestClusterBuilder::new()
        .with_spawn_grpc(true)
        .with_node(1, bounds)
        .build()
        .await;
    let node_addr = cluster.node_addr(1).to_string();

    let player_guid = Guid::new(EntityType::Player, 1, 777);
    {
        let sim_arc = cluster.node_sim(1);
        let mut sim = sim_arc.write().await;
        assert!(sim.spawn_entity(player_guid, (0.0, 0.0, 0.0)));
    }

    let db = Database::connect_memory()
        .await
        .expect("in-memory sqlite db");
    let mkt_repo = Arc::new(MarketplaceRepository::new(db));
    let mkt_service = Arc::new(GatewayMarketplaceService::new(mkt_repo));
    let auth = Arc::new(EdgeAuthenticator::new_hs256(TEST_JWT_SECRET, None, None));
    let social_bus = Arc::new(MemorySocialBus::new());
    let router = Arc::new(SessionRouter::new());

    // Construct GatewayServer::new (no packet_tx channel — direct BackhaulPool dispatch).
    let server = Arc::new(
        GatewayServer::new(router)
            .with_default_node_address(node_addr.clone())
            .with_authenticator(auth)
            .with_social_bus(social_bus)
            .with_marketplace(mkt_service),
    );

    let quic_endpoint = server
        .bind_quic_self_signed("127.0.0.1:0".parse().unwrap(), &["localhost", "127.0.0.1"])
        .expect("bind quic");
    let quic_addr = quic_endpoint.local_addr().unwrap();

    let srv_accept = Arc::clone(&server);
    let ep_accept = quic_endpoint.clone();
    let accept_task = tokio::spawn(async move {
        if let Some(incoming) = ep_accept.accept().await {
            if let Ok(conn) = incoming.await {
                let sid = srv_accept.next_session_id();
                let _ = srv_accept.handle_quic_connection(conn, sid).await;
            }
        }
    });

    let mut client = QuicClientSession::connect(quic_addr, "localhost")
        .await
        .expect("quic connect");

    // 1. Authenticate with valid JWT over QUIC stream
    let token = EdgeAuthenticator::create_test_jwt(player_guid, TEST_JWT_SECRET, 3600, None, None);
    client
        .send_packet_stream(&ClientPacket::AuthRequest(AuthRequestPacket {
            token,
            client_version: shardspan_schema::client::PROTOCOL_VERSION,
        }))
        .await
        .expect("send auth request");

    let auth_resp = tokio::time::timeout(Duration::from_secs(2), client.recv_packet_stream())
        .await
        .expect("auth response timeout")
        .expect("auth response recv");
    match auth_resp {
        ClientPacket::AuthResponse(resp) => {
            assert!(resp.success, "auth should succeed: {}", resp.error_message);
            assert_eq!(resp.player_guid, player_guid.raw());
            assert_eq!(resp.assigned_node, node_addr);
        }
        other => panic!("expected AuthResponse, got {other:?}"),
    }

    // 2. Send Movement datagram -> dispatched directly into BackhaulPool -> forwarded via gRPC to Node 1
    let move_pkt = ClientPacket::Movement(MovementPacket {
        entity_id: player_guid.raw(),
        position: Vec3::new(3.0, 0.0, 0.0),
        velocity: Vec3::new(1.0, 0.0, 0.0),
        yaw: 0.0,
        pitch: 0.0,
        timestamp: 100,
        sequence: 1,
    });
    client.send_datagram(&move_pkt).expect("send datagram");

    // Verify BackhaulPool created a channel for `node_addr` directly without `packet_tx`
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if !server.backhaul_pool().is_empty()
                && server
                    .backhaul_pool()
                    .healthy_channels()
                    .contains(&node_addr)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("BackhaulPool should register healthy channel for node_addr");

    // 3. Send Interaction stream packet -> also dispatched directly via BackhaulPool
    let interact_pkt = ClientPacket::Interaction(InteractionPacket {
        source_guid: player_guid.raw(),
        target_guid: 999,
        interaction_type: InteractionType::Loot,
        action_id: 1,
        payload: Bytes::from_static(&[1, 2, 3]),
    });
    client
        .send_packet_stream(&interact_pkt)
        .await
        .expect("send interaction");

    // 4. Send Marketplace query -> intercepted at the edge, returns MarketResponse directly
    client
        .send_packet_stream(&ClientPacket::MarketQueryRequest(
            MarketQueryRequestPacket {
                item_def_id: 0,
                min_price: 0,
                max_price: 0,
                limit: 10,
                offset: 0,
            },
        ))
        .await
        .expect("send market query");

    let market_resp = tokio::time::timeout(Duration::from_secs(2), client.recv_packet_stream())
        .await
        .expect("market response timeout")
        .expect("market response recv");
    match market_resp {
        ClientPacket::MarketResponse(resp) => {
            assert!(resp.success, "market query should succeed");
            assert!(resp.listings.is_empty());
        }
        other => panic!("expected MarketResponse, got {other:?}"),
    }

    // 5. Send SocialSubscribe -> intercepted at the edge without hitting BackhaulPool
    client
        .send_packet_stream(&ClientPacket::SocialSubscribe(SocialSubscribePacket {
            channel_type: 1,
            target_id: 0,
            channel_name: "chat:global".to_string(),
        }))
        .await
        .expect("send social subscribe");

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(server.backhaul_pool().len(), 1);

    quic_endpoint.close(0u32.into(), b"done");
    accept_task.abort();
}

#[tokio::test]
async fn test_websocket_direct_backhaul_dispatch_without_packet_channel() {
    let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
    let cluster = TestClusterBuilder::new()
        .with_spawn_grpc(true)
        .with_node(1, bounds)
        .build()
        .await;
    let node_addr = cluster.node_addr(1).to_string();

    let player_guid = Guid::new(EntityType::Player, 1, 888);
    let auth = Arc::new(EdgeAuthenticator::new_hs256(TEST_JWT_SECRET, None, None));
    let router = Arc::new(SessionRouter::new());

    let server = Arc::new(
        GatewayServer::new(router)
            .with_default_node_address(node_addr.clone())
            .with_authenticator(auth),
    );

    let ws_server = server
        .bind_websocket("127.0.0.1:0".parse().unwrap())
        .await
        .expect("bind websocket");
    let ws_addr = ws_server.local_addr().expect("ws local addr");
    let (_ws_handle, ws_shutdown_tx) = ws_server.run_background();

    let url = format!("ws://{ws_addr}");
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("ws connect");

    // Authenticate
    let token = EdgeAuthenticator::create_test_jwt(player_guid, TEST_JWT_SECRET, 3600, None, None);
    let auth_req = ClientPacket::AuthRequest(AuthRequestPacket {
        token,
        client_version: shardspan_schema::client::PROTOCOL_VERSION,
    });
    ws_stream
        .send(Message::Binary(auth_req.encode().into()))
        .await
        .expect("send ws auth");

    let msg = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .expect("ws auth timeout")
        .expect("ws frame")
        .expect("ws ok");
    let Message::Binary(bytes) = msg else {
        panic!("expected binary auth response");
    };
    let mut buf = bytes::BytesMut::from(&bytes[..]);
    let resp = ClientPacket::decode_frame(&mut buf)
        .expect("decode")
        .expect("complete frame");
    assert!(matches!(resp, ClientPacket::AuthResponse(r) if r.success));

    // Send movement packet over WebSocket -> directly into BackhaulPool
    let move_pkt = ClientPacket::Movement(MovementPacket {
        entity_id: player_guid.raw(),
        position: Vec3::new(1.0, 2.0, 3.0),
        velocity: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        timestamp: 200,
        sequence: 1,
    });
    ws_stream
        .send(Message::Binary(move_pkt.encode().into()))
        .await
        .expect("send ws movement");

    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if server
                .backhaul_pool()
                .healthy_channels()
                .contains(&node_addr)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("WebSocket session should dispatch directly into BackhaulPool");

    let _ = ws_shutdown_tx.send(());
}
