use shardspan_client_wasm::WasmClientWorld;
use shardspan_schema::client::{ClientPacket, PROTOCOL_VERSION};
use serde::Deserialize;
use serde_json::Value;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;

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
    bytes: Vec<u8>,
}

#[derive(Debug, Deserialize)]
struct NegativeFixture {
    name: String,
    kind: String,
    bytes: Vec<u8>,
    expected_client_version: Option<u32>,
}

fn load_fixtures() -> GoldenFixtures {
    let raw = include_str!("../../schema/fixtures/golden_packets.json");
    serde_json::from_str(raw).expect("valid golden_packets.json")
}

fn received_packets(world: &WasmClientWorld) -> u64 {
    let telemetry: Value =
        serde_json::from_str(&world.get_telemetry_json()).expect("valid telemetry json");
    telemetry["received_packets"]
        .as_u64()
        .expect("received_packets u64")
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn test_wasm_consumes_all_positive_golden_fixtures() {
    let fixtures = load_fixtures();
    assert_eq!(fixtures.magic, "0x4D4D");
    assert_eq!(fixtures.protocol_version, PROTOCOL_VERSION);

    for case in &fixtures.positive {
        let mut world = WasmClientWorld::new();
        world
            .process_packet(&case.bytes)
            .unwrap_or_else(|e| panic!("{}: process_packet failed: {e}", case.name));
        assert_eq!(
            received_packets(&world),
            1,
            "{} (opcode 0x{:04X}): expected 1 received packet",
            case.name,
            case.opcode
        );

        match case.name.as_str() {
            "entity_state" => {
                assert_eq!(world.entities_count(), 1);
            }
            "entity_delta_batch_quantized" => {
                assert_eq!(world.entities_count(), 1);
                assert_eq!(world.get_entity_attribute(42, 3), Some(300));
            }
            "world_object_spawn" => {
                assert_eq!(world.world_objects_count(), 1);
            }
            "interaction_result" => {
                assert!(world.take_last_interaction_result().is_some());
            }
            _ => {}
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn test_wasm_handles_negative_golden_fixtures() {
    let fixtures = load_fixtures();

    for neg in &fixtures.negative {
        let mut world = WasmClientWorld::new();
        let res = world.process_packet(&neg.bytes);

        match neg.kind.as_str() {
            "invalid_magic" | "unknown_opcode" | "oversized_payload" | "malformed_payload" => {
                assert!(res.is_err(), "{}: expected process_packet error", neg.name);
                assert_eq!(received_packets(&world), 0, "{}", neg.name);
            }
            "truncated_header" | "truncated_payload" => {
                assert!(
                    res.is_ok(),
                    "{}: partial frame should buffer cleanly",
                    neg.name
                );
                assert_eq!(received_packets(&world), 0, "{}", neg.name);
            }
            "version_mismatch" => {
                assert!(res.is_ok(), "{}: wire framing is valid", neg.name);
                assert_eq!(received_packets(&world), 1, "{}", neg.name);
                let pkt = ClientPacket::decode(&neg.bytes).expect("wire decodes");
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
                assert!(res.is_ok(), "{}: first frame decodes", neg.name);
                assert_eq!(received_packets(&world), 1, "{}", neg.name);
                // Feeding additional non-0x4D4D garbage completes an 8-byte invalid header
                let err_res = world.process_packet(&[0xCA, 0xFE, 0xBA, 0xBE]);
                assert!(err_res.is_err(), "trailing garbage must fail magic check");
            }
            other => panic!("Unhandled negative fixture kind: {other}"),
        }
    }
}
