use bytes::Bytes;
use dashmap::DashMap;
use shardspan_schema::client::ClientPacket;
use std::sync::Arc;

use super::sink::SessionSink;
use crate::interceptor::{EdgeInterceptOutcome, EdgePacketInterceptor};
use crate::router::SessionRouter;
use crate::social::GatewaySubscriptionManager;

/// Maximum number of social pub/sub topics a single session may subscribe to concurrently.
pub const MAX_TOPICS_PER_SESSION: usize = 16;

/// Maximum byte length allowed for a client-supplied social topic name.
pub const MAX_TOPIC_NAME_LEN: usize = 64;

fn is_valid_topic_chars(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_TOPIC_NAME_LEN
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-'))
}

fn validate_and_authorize_topic(topic: &str, bound_guid: shardspan_core::guid::Guid) -> bool {
    if !is_valid_topic_chars(topic) {
        return false;
    }

    if topic == "chat:global" || topic == "chat:area" {
        return true;
    }
    if topic.starts_with("whisper:") {
        return topic == format!("whisper:{}", bound_guid.raw());
    }
    if topic.starts_with("chat:whisper:") {
        return topic == format!("chat:whisper:{}", bound_guid.raw());
    }
    if let Some(rest) = topic.strip_prefix("chat:region:") {
        return !rest.is_empty();
    }
    if let Some(rest) = topic.strip_prefix("chat:party:") {
        return !rest.is_empty() && rest.parse::<u64>().is_ok();
    }
    if let Some(rest) = topic.strip_prefix("chat:guild:") {
        return !rest.is_empty() && rest.parse::<u64>().is_ok();
    }
    if let Some(rest) = topic.strip_prefix("trade:") {
        return !rest.is_empty();
    }
    false
}

#[derive(Clone)]
pub struct GatewayInterceptHandler {
    pub router: Arc<SessionRouter>,
    pub subscription_manager: Arc<GatewaySubscriptionManager>,
    pub interceptors: Vec<Arc<dyn EdgePacketInterceptor>>,
    pub social_bus: Option<Arc<dyn shardspan_storage::SocialBus>>,
    pub session_sinks: Arc<DashMap<u64, SessionSink>>,
    pub active_bus_subscriptions: Arc<DashMap<String, tokio::task::JoinHandle<()>>>,
}

impl GatewayInterceptHandler {
    /// Creates a new `GatewayInterceptHandler`.
    pub fn new(
        router: Arc<SessionRouter>,
        subscription_manager: Arc<GatewaySubscriptionManager>,
        interceptors: Vec<Arc<dyn EdgePacketInterceptor>>,
        social_bus: Option<Arc<dyn shardspan_storage::SocialBus>>,
        session_sinks: Arc<DashMap<u64, SessionSink>>,
        active_bus_subscriptions: Arc<DashMap<String, tokio::task::JoinHandle<()>>>,
    ) -> Self {
        Self {
            router,
            subscription_manager,
            interceptors,
            social_bus,
            session_sinks,
            active_bus_subscriptions,
        }
    }

    /// Subscribes a session to a named topic and ensures a background bus listener is active if needed.
    pub async fn subscribe_session_topic(&self, session_id: u64, topic: String) {
        let current_topics = self.subscription_manager.get_session_topics(session_id);
        if !current_topics.contains(&topic) && current_topics.len() >= MAX_TOPICS_PER_SESSION {
            metrics::counter!("mmo_gateway_social_topic_limit_exceeded_total").increment(1);
            return;
        }
        let is_new = self
            .subscription_manager
            .subscribe(session_id, topic.clone());
        if is_new {
            self.ensure_bus_listener(&topic).await;
        }
    }

    /// Ensures a background listener task is subscribed to `topic` on `social_bus`.
    pub async fn ensure_bus_listener(&self, topic: &str) {
        if let Some(ref bus) = self.social_bus {
            if self.active_bus_subscriptions.contains_key(topic) {
                return;
            }
            if let Ok(mut rx) = bus.subscribe(topic).await {
                // If active subscribers for the topic already dropped to 0 while awaiting subscription, don't spawn
                if self.subscription_manager.get_subscribers(topic).is_empty() {
                    return;
                }
                let topic_name = topic.to_string();
                let sub_mgr = self.subscription_manager.clone();
                let sinks = self.session_sinks.clone();
                let handle = tokio::spawn(async move {
                    while let Ok(envelope) = rx.recv().await {
                        if let shardspan_storage::SocialEnvelope::Chat(chat) = envelope {
                            let packet = ClientPacket::SocialMessage(
                                shardspan_schema::client::SocialMessagePacket {
                                    channel_type: match chat.channel {
                                        shardspan_storage::ChatChannel::Global => 0,
                                        shardspan_storage::ChatChannel::Whisper => 1,
                                        shardspan_storage::ChatChannel::Party => 2,
                                        shardspan_storage::ChatChannel::Guild => 3,
                                        shardspan_storage::ChatChannel::Area => 4,
                                    },
                                    target_id: chat.target_guid.unwrap_or(0),
                                    sender_guid: chat.sender_guid,
                                    sender_name: chat.sender_name,
                                    content: chat.content,
                                    timestamp: chat.timestamp,
                                },
                            );
                            let encoded = Bytes::from(packet.encode());
                            let subscribers = sub_mgr.get_subscribers(&topic_name);
                            for sid in subscribers {
                                if let Some(sink) = sinks.get(&sid) {
                                    if sink.stream_tx.try_send(encoded.clone()).is_err() {
                                        metrics::counter!(
                                            "mmo_gateway_session_stream_full_dropped"
                                        )
                                        .increment(1);
                                    }
                                }
                            }
                        }
                    }
                });
                if let Some(old_handle) = self
                    .active_bus_subscriptions
                    .insert(topic.to_string(), handle)
                {
                    old_handle.abort();
                }
            }
        }
    }

    /// Cleanly deregisters all subscriptions for `session_id`, terminating idle topic listeners.
    pub fn remove_session(&self, session_id: u64) {
        let removed = self.subscription_manager.remove_session(session_id);
        for topic in removed {
            if self.subscription_manager.get_subscribers(&topic).is_empty() {
                if let Some((_, handle)) = self.active_bus_subscriptions.remove(&topic) {
                    handle.abort();
                }
                if let Some(ref bus) = self.social_bus {
                    let bus = bus.clone();
                    let topic_clone = topic.clone();
                    if let Ok(rt) = tokio::runtime::Handle::try_current() {
                        rt.spawn(async move {
                            let _ = bus.unsubscribe(&topic_clone).await;
                        });
                    }
                }
            }
        }
    }

    /// Sends a packet directly to a session's reliable stream sink.
    pub fn send_packet_to_session(&self, session_id: u64, packet: &ClientPacket) {
        if let Some(sink) = self.session_sinks.get(&session_id) {
            let encoded = Bytes::from(packet.encode());
            if sink.stream_tx.try_send(encoded).is_err() {
                metrics::counter!("mmo_gateway_session_stream_full_dropped").increment(1);
            }
        }
    }

    /// Attempts to intercept and process a packet if it belongs to social pub/sub or a registered [`EdgePacketInterceptor`].
    ///
    /// Returns `true` if intercepted (do not route to simulation node), `false` otherwise.
    pub async fn handle_packet(&self, session_id: u64, packet: &ClientPacket) -> bool {
        match packet {
            ClientPacket::SocialMessage(msg) => {
                // Anti-Spoofing: Must be an authenticated session and sender_guid must match bound_guid.
                let bound_guid = match self.router.get_guid_by_session(session_id) {
                    Some(guid) => guid,
                    None => {
                        metrics::counter!("mmo_gateway_spoofed_social_packets_dropped_total")
                            .increment(1);
                        return true;
                    }
                };
                if msg.sender_guid != bound_guid.raw() {
                    metrics::counter!("mmo_gateway_spoofed_social_packets_dropped_total")
                        .increment(1);
                    return true;
                }

                let topic = match msg.channel_type {
                    0 => "chat:global".to_string(),
                    1 => format!("whisper:{}", msg.target_id),
                    2 => format!("chat:party:{}", msg.target_id),
                    3 => format!("chat:guild:{}", msg.target_id),
                    4 => "chat:area".to_string(),
                    _ => format!("custom:{}", msg.target_id),
                };

                let chat_channel = match msg.channel_type {
                    0 => shardspan_storage::ChatChannel::Global,
                    1 => shardspan_storage::ChatChannel::Whisper,
                    2 => shardspan_storage::ChatChannel::Party,
                    3 => shardspan_storage::ChatChannel::Guild,
                    4 => shardspan_storage::ChatChannel::Area,
                    _ => shardspan_storage::ChatChannel::Global,
                };

                let chat_msg = shardspan_storage::ChatMessage {
                    channel: chat_channel,
                    sender_guid: msg.sender_guid,
                    sender_name: msg.sender_name.clone(),
                    target_guid: if msg.target_id > 0 {
                        Some(msg.target_id)
                    } else {
                        None
                    },
                    content: msg.content.clone(),
                    timestamp: msg.timestamp,
                };

                if let Some(ref bus) = self.social_bus {
                    let _ = bus
                        .publish(&topic, &shardspan_storage::SocialEnvelope::Chat(chat_msg))
                        .await;
                } else {
                    let encoded = Bytes::from(packet.encode());
                    let subscribers = self.subscription_manager.get_subscribers(&topic);
                    for sid in subscribers {
                        if let Some(sink) = self.session_sinks.get(&sid) {
                            if sink.stream_tx.try_send(encoded.clone()).is_err() {
                                metrics::counter!("mmo_gateway_session_stream_full_dropped")
                                    .increment(1);
                            }
                        }
                    }
                }
                true
            }
            ClientPacket::SocialSubscribe(sub) => {
                // Authorization: Must be an authenticated session to subscribe to social topics.
                let bound_guid = match self.router.get_guid_by_session(session_id) {
                    Some(guid) => guid,
                    None => {
                        metrics::counter!("mmo_gateway_spoofed_social_packets_dropped_total")
                            .increment(1);
                        return true;
                    }
                };

                let topic = if !sub.channel_name.is_empty() {
                    if !validate_and_authorize_topic(&sub.channel_name, bound_guid) {
                        metrics::counter!("mmo_gateway_spoofed_social_packets_dropped_total")
                            .increment(1);
                        return true;
                    }
                    sub.channel_name.clone()
                } else {
                    match sub.channel_type {
                        0 => "chat:global".to_string(),
                        1 => {
                            // Whisper subscription is strictly restricted to the session's own GUID
                            if sub.target_id != bound_guid.raw() {
                                metrics::counter!(
                                    "mmo_gateway_spoofed_social_packets_dropped_total"
                                )
                                .increment(1);
                                return true;
                            }
                            format!("whisper:{}", bound_guid.raw())
                        }
                        2 => format!("chat:party:{}", sub.target_id),
                        3 => format!("chat:guild:{}", sub.target_id),
                        4 => "chat:area".to_string(),
                        _ => {
                            metrics::counter!("mmo_gateway_spoofed_social_packets_dropped_total")
                                .increment(1);
                            return true;
                        }
                    }
                };
                self.subscribe_session_topic(session_id, topic).await;
                true
            }
            ClientPacket::SocialUnsubscribe(unsub) => {
                let topic = if !unsub.channel_name.is_empty() {
                    unsub.channel_name.clone()
                } else {
                    match unsub.channel_type {
                        0 => "chat:global".to_string(),
                        1 => format!("whisper:{}", unsub.target_id),
                        2 => format!("chat:party:{}", unsub.target_id),
                        3 => format!("chat:guild:{}", unsub.target_id),
                        4 => "chat:area".to_string(),
                        _ => format!("custom:{}", unsub.target_id),
                    }
                };
                if self.subscription_manager.unsubscribe(session_id, &topic)
                    && self.subscription_manager.get_subscribers(&topic).is_empty()
                {
                    if let Some((_, handle)) = self.active_bus_subscriptions.remove(&topic) {
                        handle.abort();
                    }
                    if let Some(ref bus) = self.social_bus {
                        let _ = bus.unsubscribe(&topic).await;
                    }
                }
                true
            }
            _ => {
                let player_guid = self.router.get_guid_by_session(session_id).map(|g| g.raw());
                for interceptor in &self.interceptors {
                    match interceptor.intercept(player_guid, packet).await {
                        EdgeInterceptOutcome::Pass => continue,
                        EdgeInterceptOutcome::Handled => return true,
                        EdgeInterceptOutcome::Respond(resp) => {
                            self.send_packet_to_session(session_id, &resp);
                            return true;
                        }
                    }
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::guid::Guid;
    use shardspan_schema::client::{
        market_error_codes, MarketBuyRequestPacket, MarketCancelRequestPacket,
        MarketListRequestPacket, MarketQueryRequestPacket, MarketResponsePacket,
        SocialMessagePacket, SocialSubscribePacket, SocialUnsubscribePacket,
    };
    use tokio::sync::mpsc;

    #[allow(clippy::type_complexity)]
    fn create_test_handler() -> (
        GatewayInterceptHandler,
        Arc<SessionRouter>,
        Arc<GatewaySubscriptionManager>,
        Arc<DashMap<u64, SessionSink>>,
    ) {
        let router = Arc::new(SessionRouter::new());
        let subscription_manager = Arc::new(GatewaySubscriptionManager::new());
        let session_sinks = Arc::new(DashMap::new());
        let active_bus_subscriptions = Arc::new(DashMap::new());

        let handler = GatewayInterceptHandler::new(
            router.clone(),
            subscription_manager.clone(),
            Vec::new(),
            None,
            session_sinks.clone(),
            active_bus_subscriptions,
        );

        (handler, router, subscription_manager, session_sinks)
    }

    #[tokio::test]
    async fn test_social_message_anti_spoofing_drops_mismatched_sender() {
        let (handler, router, sub_mgr, sinks) = create_test_handler();
        let s1 = 1u64;
        let s2 = 2u64;
        let bound_guid = Guid::from_raw(100);
        router.register_session(s1, bound_guid, "127.0.0.1:50051".to_string());

        // Subscribe session 2 to chat:global
        sub_mgr.subscribe(s2, "chat:global".to_string());
        let (stx2, mut srx2) = mpsc::channel(16);
        let (dtx2, _drx2) = mpsc::channel(16);
        sinks.insert(s2, SessionSink::new(dtx2, stx2));

        // 1. Spoofed sender_guid = 200 (bound is 100) -> dropped
        let spoofed_packet = ClientPacket::SocialMessage(SocialMessagePacket {
            channel_type: 0,
            target_id: 0,
            sender_guid: 200,
            sender_name: "Imposter".to_string(),
            content: "Spoofed message".to_string(),
            timestamp: 1000,
        });
        assert!(handler.handle_packet(s1, &spoofed_packet).await);
        assert!(
            srx2.try_recv().is_err(),
            "spoofed packet must not be delivered"
        );

        // 2. Legitimate sender_guid = 100 -> delivered
        let legit_packet = ClientPacket::SocialMessage(SocialMessagePacket {
            channel_type: 0,
            target_id: 0,
            sender_guid: 100,
            sender_name: "RealPlayer".to_string(),
            content: "Hello friends".to_string(),
            timestamp: 1001,
        });
        assert!(handler.handle_packet(s1, &legit_packet).await);
        assert!(
            srx2.try_recv().is_ok(),
            "legit packet must be delivered to subscriber"
        );
    }

    #[tokio::test]
    async fn test_social_message_unbound_session_dropped() {
        let (handler, _router, sub_mgr, sinks) = create_test_handler();
        let unauthenticated_session = 999u64;
        let s2 = 2u64;

        sub_mgr.subscribe(s2, "chat:global".to_string());
        let (stx2, mut srx2) = mpsc::channel(16);
        let (dtx2, _drx2) = mpsc::channel(16);
        sinks.insert(s2, SessionSink::new(dtx2, stx2));

        // Unbound session sends message claiming sender_guid = 100
        let msg_pkt = ClientPacket::SocialMessage(SocialMessagePacket {
            channel_type: 0,
            target_id: 0,
            sender_guid: 100,
            sender_name: "Anonymous".to_string(),
            content: "Spoofed global message".to_string(),
            timestamp: 1000,
        });
        assert!(
            handler
                .handle_packet(unauthenticated_session, &msg_pkt)
                .await
        );
        assert!(
            srx2.try_recv().is_err(),
            "unbound session message must be dropped"
        );
    }

    #[tokio::test]
    async fn test_social_subscribe_unauthorized_whisper_dropped() {
        let (handler, router, sub_mgr, _sinks) = create_test_handler();
        let s1 = 101u64;
        let my_guid = Guid::from_raw(500);
        let victim_guid = 600u64;
        router.register_session(s1, my_guid, "127.0.0.1:50051".to_string());

        // 1. Attempt to eavesdrop via channel_type = 1 and victim's target_id
        let eavesdrop_type1 = ClientPacket::SocialSubscribe(SocialSubscribePacket {
            channel_type: 1,
            channel_name: String::new(),
            target_id: victim_guid,
        });
        handler.handle_packet(s1, &eavesdrop_type1).await;
        assert!(
            !sub_mgr.get_subscribers("whisper:600").contains(&s1),
            "cannot subscribe to victim's whisper channel via channel_type=1"
        );

        // 2. Attempt to eavesdrop via channel_name = "whisper:600"
        let eavesdrop_named = ClientPacket::SocialSubscribe(SocialSubscribePacket {
            channel_type: 0,
            channel_name: "whisper:600".to_string(),
            target_id: 0,
        });
        handler.handle_packet(s1, &eavesdrop_named).await;
        assert!(
            !sub_mgr.get_subscribers("whisper:600").contains(&s1),
            "cannot subscribe to victim's whisper channel via channel_name"
        );

        // 3. Subscribing to own whisper succeeds
        let own_whisper = ClientPacket::SocialSubscribe(SocialSubscribePacket {
            channel_type: 1,
            channel_name: String::new(),
            target_id: 500,
        });
        handler.handle_packet(s1, &own_whisper).await;
        assert!(
            sub_mgr.get_subscribers("whisper:500").contains(&s1),
            "subscribing to own whisper channel must succeed"
        );
    }

    #[tokio::test]
    async fn test_social_subscribe_unsubscribe_and_remove_session() {
        let (handler, router, sub_mgr, _sinks) = create_test_handler();
        let s1 = 10u64;
        router.register_session(s1, Guid::from_raw(55), "127.0.0.1:50051".to_string());

        // Subscribe all standard channel types and custom name
        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialSubscribe(SocialSubscribePacket {
                    channel_type: 0,
                    channel_name: String::new(),
                    target_id: 0,
                }),
            )
            .await;
        assert!(sub_mgr.get_subscribers("chat:global").contains(&s1));

        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialSubscribe(SocialSubscribePacket {
                    channel_type: 1,
                    channel_name: String::new(),
                    target_id: 55,
                }),
            )
            .await;
        assert!(sub_mgr.get_subscribers("whisper:55").contains(&s1));

        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialSubscribe(SocialSubscribePacket {
                    channel_type: 2,
                    channel_name: String::new(),
                    target_id: 77,
                }),
            )
            .await;
        assert!(sub_mgr.get_subscribers("chat:party:77").contains(&s1));

        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialSubscribe(SocialSubscribePacket {
                    channel_type: 3,
                    channel_name: String::new(),
                    target_id: 88,
                }),
            )
            .await;
        assert!(sub_mgr.get_subscribers("chat:guild:88").contains(&s1));

        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialSubscribe(SocialSubscribePacket {
                    channel_type: 4,
                    channel_name: String::new(),
                    target_id: 0,
                }),
            )
            .await;
        assert!(sub_mgr.get_subscribers("chat:area").contains(&s1));

        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialSubscribe(SocialSubscribePacket {
                    channel_type: 99,
                    channel_name: "trade:lfg".to_string(),
                    target_id: 0,
                }),
            )
            .await;
        assert!(sub_mgr.get_subscribers("trade:lfg").contains(&s1));

        // Unsubscribe custom name
        handler
            .handle_packet(
                s1,
                &ClientPacket::SocialUnsubscribe(SocialUnsubscribePacket {
                    channel_type: 0,
                    channel_name: "trade:lfg".to_string(),
                    target_id: 0,
                }),
            )
            .await;
        assert!(!sub_mgr.get_subscribers("trade:lfg").contains(&s1));

        // remove_session cleans up remaining subscriptions
        handler.remove_session(s1);
        assert!(sub_mgr.get_subscribers("whisper:55").is_empty());
    }

    #[tokio::test]
    async fn test_market_requests_unauthenticated_and_unavailable_errors() {
        let (mut handler, _router, _sub_mgr, sinks) = create_test_handler();
        let db = shardspan_storage::Database::connect_memory().await.unwrap();
        let repo = Arc::new(shardspan_storage::MarketplaceRepository::new(db));
        handler.interceptors.push(Arc::new(
            crate::marketplace::GatewayMarketplaceService::new(repo),
        ));
        let s1 = 42u64;
        let (stx, mut srx) = mpsc::channel(16);
        let (dtx, _drx) = mpsc::channel(16);
        sinks.insert(s1, SessionSink::new(dtx, stx));

        // 1. Unauthenticated MarketListRequest -> UNAUTHORIZED
        let list_pkt = ClientPacket::MarketListRequest(MarketListRequestPacket {
            item_instance_id: "inst_1".to_string(),
            src_container_id: 10,
            src_slot: 0,
            price: 100,
            duration_secs: 3600,
        });
        assert!(handler.handle_packet(s1, &list_pkt).await);
        let bytes = srx.try_recv().expect("response sent");
        let resp = ClientPacket::decode(&bytes).expect("decodable");
        match resp {
            ClientPacket::MarketResponse(m) => {
                assert_eq!(m.request_type, 1);
                assert!(!m.success);
                assert_eq!(m.error_code, market_error_codes::UNAUTHORIZED);
            }
            other => panic!("expected MarketResponse, got {other:?}"),
        }

        // 2. Unauthenticated MarketBuyRequest -> UNAUTHORIZED
        let buy_pkt = ClientPacket::MarketBuyRequest(MarketBuyRequestPacket {
            listing_id: "list_1".to_string(),
            buyer_container_id: 10,
            payment_container_id: 11,
            price: 100,
        });
        assert!(handler.handle_packet(s1, &buy_pkt).await);
        let bytes = srx.try_recv().expect("response sent");
        let resp = ClientPacket::decode(&bytes).expect("decodable");
        match resp {
            ClientPacket::MarketResponse(m) => {
                assert_eq!(m.request_type, 2);
                assert_eq!(m.error_code, market_error_codes::UNAUTHORIZED);
            }
            other => panic!("expected MarketResponse, got {other:?}"),
        }

        // 3. Unauthenticated MarketCancelRequest -> UNAUTHORIZED
        let cancel_pkt = ClientPacket::MarketCancelRequest(MarketCancelRequestPacket {
            listing_id: "list_1".to_string(),
            dst_container_id: 10,
        });
        assert!(handler.handle_packet(s1, &cancel_pkt).await);
        let bytes = srx.try_recv().expect("response sent");
        let resp = ClientPacket::decode(&bytes).expect("decodable");
        match resp {
            ClientPacket::MarketResponse(m) => {
                assert_eq!(m.request_type, 3);
                assert_eq!(m.error_code, market_error_codes::UNAUTHORIZED);
            }
            other => panic!("expected MarketResponse, got {other:?}"),
        }

        // 4. MarketQueryRequest is answered by the registered interceptor
        let query_pkt = ClientPacket::MarketQueryRequest(MarketQueryRequestPacket {
            item_def_id: 1,
            min_price: 10,
            max_price: 1000,
            offset: 0,
            limit: 10,
        });
        assert!(handler.handle_packet(s1, &query_pkt).await);
        let bytes = srx.try_recv().expect("response sent");
        let resp = ClientPacket::decode(&bytes).expect("decodable");
        match resp {
            ClientPacket::MarketResponse(m) => {
                assert_eq!(m.request_type, 4);
            }
            other => panic!("expected MarketResponse, got {other:?}"),
        }

        // 4b. Without any registered interceptor, market packets are forwarded untouched
        let (bare, _r, _s, _k) = create_test_handler();
        assert!(!bare.handle_packet(s1, &query_pkt).await);

        // 5. Unsolicited MarketResponse from client intercepted & dropped
        let unsolicited = ClientPacket::MarketResponse(MarketResponsePacket {
            request_type: 1,
            success: true,
            error_code: 0,
            error_message: String::new(),
            listings: vec![],
        });
        assert!(handler.handle_packet(s1, &unsolicited).await);
        assert!(srx.try_recv().is_err());
    }

    #[derive(Default)]
    struct TrackingSocialBus {
        subscribes: std::sync::Mutex<Vec<String>>,
        unsubscribes: std::sync::Mutex<Vec<String>>,
        inner: shardspan_storage::MemorySocialBus,
    }

    #[tonic::async_trait]
    impl shardspan_storage::SocialBus for TrackingSocialBus {
        async fn publish(
            &self,
            topic: &str,
            envelope: &shardspan_storage::SocialEnvelope,
        ) -> Result<(), shardspan_storage::SocialBusError> {
            self.inner.publish(topic, envelope).await
        }

        async fn subscribe(
            &self,
            topic: &str,
        ) -> Result<
            tokio::sync::broadcast::Receiver<shardspan_storage::SocialEnvelope>,
            shardspan_storage::SocialBusError,
        > {
            self.subscribes.lock().unwrap().push(topic.to_string());
            self.inner.subscribe(topic).await
        }

        async fn unsubscribe(&self, topic: &str) -> Result<(), shardspan_storage::SocialBusError> {
            self.unsubscribes.lock().unwrap().push(topic.to_string());
            self.inner.unsubscribe(topic).await
        }
    }

    #[tokio::test]
    async fn test_social_subscribe_limits_validation_and_unsubscribe_cleanup() {
        let (mut handler, router, sub_mgr, sinks) = create_test_handler();
        let bus = Arc::new(TrackingSocialBus::default());
        handler.social_bus = Some(bus.clone());

        let s1 = 101;
        let s2 = 102;
        router.register_session(s1, Guid::from_raw(101), "127.0.0.1:50051".to_string());
        router.register_session(s2, Guid::from_raw(102), "127.0.0.1:50051".to_string());
        let (tx1, _rx1) = mpsc::channel(16);
        let (tx2, _rx2) = mpsc::channel(16);
        let (stx1, _srx1) = mpsc::channel(16);
        let (stx2, _srx2) = mpsc::channel(16);
        sinks.insert(s1, SessionSink::new(tx1, stx1));
        sinks.insert(s2, SessionSink::new(tx2, stx2));

        // 1. Unauthorized / malformed topics must be rejected before touching SocialBus.
        for bad_topic in [
            "",
            "admin:secret",
            "chat:global*",
            "chat:guild:has space",
            &format!("chat:region:{}", "a".repeat(80)),
        ] {
            let pkt = ClientPacket::SocialSubscribe(SocialSubscribePacket {
                channel_type: 99,
                target_id: 0,
                channel_name: bad_topic.to_string(),
            });
            assert!(handler.handle_packet(s1, &pkt).await);
        }
        assert!(
            bus.subscribes.lock().unwrap().is_empty(),
            "Rejected topics must not subscribe on SocialBus"
        );
        assert!(handler.active_bus_subscriptions.is_empty());

        // 2. Enforce MAX_TOPICS_PER_SESSION (16).
        for i in 0..16u64 {
            let pkt = ClientPacket::SocialSubscribe(SocialSubscribePacket {
                channel_type: 3,
                target_id: i,
                channel_name: String::new(),
            });
            assert!(handler.handle_packet(s1, &pkt).await);
        }
        assert_eq!(sub_mgr.get_session_topics(s1).len(), 16);
        assert_eq!(handler.active_bus_subscriptions.len(), 16);

        // 17th distinct topic for s1 must be rejected.
        let pkt_17 = ClientPacket::SocialSubscribe(SocialSubscribePacket {
            channel_type: 0,
            target_id: 0,
            channel_name: String::new(),
        });
        assert!(handler.handle_packet(s1, &pkt_17).await);
        assert_eq!(sub_mgr.get_session_topics(s1).len(), 16);
        assert!(
            !handler.active_bus_subscriptions.contains_key("chat:global"),
            "17th topic beyond MAX_TOPICS_PER_SESSION must not create bus subscription"
        );

        // 3. Another session subscribing to chat:guild:0 shares the bus task;
        // unsubscribing s1 leaves it active, then unsubscribing s2 aborts & removes it.
        let shared_sub = ClientPacket::SocialSubscribe(SocialSubscribePacket {
            channel_type: 3,
            target_id: 0,
            channel_name: String::new(),
        });
        assert!(handler.handle_packet(s2, &shared_sub).await);
        assert!(handler
            .active_bus_subscriptions
            .contains_key("chat:guild:0"));

        let unsub = ClientPacket::SocialUnsubscribe(SocialUnsubscribePacket {
            channel_type: 3,
            target_id: 0,
            channel_name: String::new(),
        });
        assert!(handler.handle_packet(s1, &unsub).await);
        assert!(
            handler
                .active_bus_subscriptions
                .contains_key("chat:guild:0"),
            "Bus subscription must stay active while s2 is still subscribed"
        );
        assert!(bus.unsubscribes.lock().unwrap().is_empty());

        assert!(handler.handle_packet(s2, &unsub).await);
        assert!(
            !handler
                .active_bus_subscriptions
                .contains_key("chat:guild:0"),
            "Bus subscription must be aborted and removed once subscriber count reaches 0"
        );
        assert_eq!(
            bus.unsubscribes.lock().unwrap().as_slice(),
            &["chat:guild:0".to_string()]
        );
    }
}
