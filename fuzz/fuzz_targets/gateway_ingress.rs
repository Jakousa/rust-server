#![no_main]

use std::sync::{Arc, OnceLock};

use bytes::BytesMut;
use libfuzzer_sys::fuzz_target;
use shardspan_gateway::server::dispatcher::is_ephemeral_packet;
use shardspan_gateway::{
    parse_probe_request, parse_probe_response, EdgeAuthenticator, HandoverTicket, PacketDispatcher,
    SessionRouter, TokenValidator,
};

static VALIDATOR: OnceLock<TokenValidator> = OnceLock::new();
static DISPATCHER: OnceLock<PacketDispatcher> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    // 1. Gateway framing, probe, and handover binary parsers.
    let _ = parse_probe_request(data);
    let _ = parse_probe_response(data);
    let _ = is_ephemeral_packet(data);
    let _ = HandoverTicket::from_bytes(data);

    let dispatcher =
        DISPATCHER.get_or_init(|| PacketDispatcher::new(Arc::new(SessionRouter::new())));
    let mut buf = BytesMut::from(data);
    let _ = dispatcher.process_frames(1, &mut buf);

    // 2. JWT parsing and token validation on arbitrary strings.
    let validator = VALIDATOR
        .get_or_init(|| TokenValidator::new_hs256(b"fuzz-secret-key-for-testing-only", None, None));
    let authenticator =
        EdgeAuthenticator::new_hs256(b"fuzz-secret-key-for-testing-only", None, None)
            .with_handover_secret(b"fuzz-handover-secret-for-testing-only".to_vec());

    let token_cow = String::from_utf8_lossy(data);
    let _ = validator.validate(token_cow.as_ref());
    let _ = authenticator.authenticate(token_cow.as_ref());
});
