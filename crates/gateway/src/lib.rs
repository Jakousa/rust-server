//! Edge Gateway for Distributed MMO Engine.
//!
//! Provides client transport termination, binary packet framing via FlatBuffers,
//! dynamic session routing tables, and seamless simulation node handovers.

#![forbid(unsafe_code)]

pub mod auth;
pub mod backhaul;
pub mod handover;
pub mod interceptor;
pub mod marketplace;
pub mod probe;
pub mod quic;
pub mod rate_limit;
pub mod router;
pub mod server;
pub mod social;
pub mod tls;
pub mod websocket;
pub mod webtransport;

pub use auth::{
    AuthError, AuthResult, EdgeAuthenticator, FederatedIdentity, IdentityProvider, JwksKeyEntry,
    JwksKeyRing, JwtClaims, Role, TokenValidator,
};
pub use backhaul::{BackhaulChannel, BackhaulError, BackhaulPool, BackhaulState};
pub use handover::{HandoverError, HandoverRateLimiter, HandoverTicket};
pub use interceptor::{EdgeInterceptOutcome, EdgePacketInterceptor, InterceptFuture};
pub use marketplace::GatewayMarketplaceService;
pub use social::GatewaySubscriptionManager;

pub use probe::{
    encode_probe_response, parse_probe_request, parse_probe_response, run_probe_server,
    ProbeRequest, ProbeResponse, MIN_REQUEST_SIZE, PROBE_MAGIC, RESPONSE_SIZE,
};
pub use quic::{
    create_quic_server, generate_self_signed_cert, make_insecure_client_config, make_server_config,
    QuicClientSession, QuicTransportError,
};
pub use router::{PartitionRoute, SessionRouter};
pub use server::{
    extract_acting_guid, GatewayError, GatewayServer, GatewayServiceImpl, PacketDispatcher,
    RoutedPacket,
};
pub use tls::{build_ws_tls_server_config, collect_tls_alt_names, load_pem_certs_and_key};
