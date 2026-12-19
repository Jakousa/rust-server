use std::collections::HashSet;

use bytes::BytesMut;
use serde::Deserialize;
use shardspan_schema::client::{
    ClientCodecError, ClientPacket, Opcode, HEADER_SIZE, PACKET_MAGIC, PROTOCOL_VERSION,
};

#[derive(Debug, Deserialize)]
struct GoldenFixtures {
    magic: String,
    protocol_version: u32,
    positive: Vec<PositiveFixture>,
    negative: Vec<NegativeFixture>,
}

#[derive(Debug, Deserialize)]
struct PositiveFixture {
    name: String,
    opcode: u16,
    opcode_hex: String,
    bytes: Vec<u8>,
}

#[derive(Debug, Deserialize)]
struct NegativeFixture {
    name: String,
    kind: String,
    bytes: Vec<u8>,
    expected_client_version: Option<u32>,
}

#[test]
fn test_shared_golden_fixtures_roundtrip_and_negative_cases() {
    let raw = include_str!("../fixtures/golden_packets.json");
    let fixtures: GoldenFixtures = serde_json::from_str(raw).expect("valid golden_packets.json");
    assert_eq!(fixtures.magic, "0x4D4D");
    assert_eq!(fixtures.protocol_version, PROTOCOL_VERSION);

    let mut seen_opcodes = HashSet::new();
    for case in &fixtures.positive {
        assert!(
            case.bytes.len() >= HEADER_SIZE,
            "{}: frame shorter than header",
            case.name
        );
        assert_eq!(
            u16::from_le_bytes([case.bytes[0], case.bytes[1]]),
            PACKET_MAGIC,
            "{}: bad magic",
            case.name
        );
        assert_eq!(
            case.opcode_hex,
            format!("0x{:04X}", case.opcode),
            "{}: opcode_hex mismatch",
            case.name
        );
        let opcode = Opcode::from_u16(case.opcode).expect("valid opcode");
        seen_opcodes.insert(opcode as u16);

        let decoded = ClientPacket::decode(&case.bytes)
            .unwrap_or_else(|e| panic!("{}: decode failed: {e:?}", case.name));
        assert_eq!(decoded.opcode() as u16, case.opcode, "{}", case.name);
        assert_eq!(
            decoded.encode(),
            case.bytes,
            "{}: re-encode mismatch",
            case.name
        );

        let mut buf = BytesMut::from(case.bytes.as_slice());
        let streamed = ClientPacket::decode_frame(&mut buf)
            .unwrap_or_else(|e| panic!("{}: decode_frame failed: {e:?}", case.name))
            .expect("complete frame");
        assert_eq!(streamed, decoded, "{}", case.name);
        assert!(
            buf.is_empty(),
            "{}: trailing bytes left after decode_frame",
            case.name
        );
    }

    // Ensure all 26 opcodes (0x0001..=0x001A) are covered.
    for code in 0x0001u16..=0x001Au16 {
        assert!(
            seen_opcodes.contains(&code),
            "Missing golden fixture for opcode 0x{code:04X}"
        );
    }

    for neg in &fixtures.negative {
        match neg.kind.as_str() {
            "invalid_magic" => {
                assert!(
                    matches!(
                        ClientPacket::decode(&neg.bytes),
                        Err(ClientCodecError::InvalidMagic { .. })
                    ),
                    "{}",
                    neg.name
                );
            }
            "unknown_opcode" => {
                assert!(
                    matches!(
                        ClientPacket::decode(&neg.bytes),
                        Err(ClientCodecError::UnknownOpcode(0xFFFF))
                    ),
                    "{}",
                    neg.name
                );
            }
            "truncated_header" => {
                assert!(
                    matches!(
                        ClientPacket::decode(&neg.bytes),
                        Err(ClientCodecError::BufferTooShort { .. })
                    ),
                    "{}",
                    neg.name
                );
                let mut buf = BytesMut::from(neg.bytes.as_slice());
                assert_eq!(ClientPacket::decode_frame(&mut buf).unwrap(), None);
            }
            "truncated_payload" => {
                assert!(
                    matches!(
                        ClientPacket::decode(&neg.bytes),
                        Err(ClientCodecError::LengthMismatch { .. })
                    ),
                    "{}",
                    neg.name
                );
                let mut buf = BytesMut::from(neg.bytes.as_slice());
                assert_eq!(ClientPacket::decode_frame(&mut buf).unwrap(), None);
            }
            "oversized_payload" => {
                assert!(
                    matches!(
                        ClientPacket::decode(&neg.bytes),
                        Err(ClientCodecError::PacketTooLarge { .. })
                    ),
                    "{}",
                    neg.name
                );
            }
            "malformed_payload" => {
                assert!(ClientPacket::decode(&neg.bytes).is_err(), "{}", neg.name);
            }
            "version_mismatch" => {
                let pkt = ClientPacket::decode(&neg.bytes).expect("wire framing decodes");
                match pkt {
                    ClientPacket::AuthRequest(req) => {
                        assert_ne!(req.client_version, PROTOCOL_VERSION);
                        if let Some(expected_ver) = neg.expected_client_version {
                            assert_eq!(req.client_version, expected_ver);
                        }
                    }
                    other => panic!("Expected AuthRequest, got {other:?}"),
                }
            }
            "trailing_bytes" => {
                let mut buf = BytesMut::from(neg.bytes.as_slice());
                let pkt = ClientPacket::decode_frame(&mut buf)
                    .expect("first frame decodes")
                    .expect("frame present");
                assert_eq!(pkt.opcode(), Opcode::Ping);
                assert!(!buf.is_empty(), "trailing bytes must remain in buffer");
                assert_eq!(ClientPacket::decode_frame(&mut buf).unwrap(), None);
            }
            other => panic!("Unhandled negative fixture kind: {other}"),
        }
    }
}
