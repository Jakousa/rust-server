import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, it, expect, vi } from "vitest";
import {
  OPCODES,
  encodeAuthRequest,
  encodeClientAck,
  encodeInteraction,
  encodeMovement,
} from "../protocol.js";
import { WebTransportClient } from "../transport.js";
import { ClientWorldBridge } from "../main.js";

const __dirname = dirname(fileURLToPath(import.meta.url));
const fixturesPath = resolve(__dirname, "../../../crates/schema/fixtures/golden_packets.json");
const fixtures = JSON.parse(readFileSync(fixturesPath, "utf8"));

describe("Cross-layer 0x4D4D golden wire fixtures", () => {
  it("validates 0x4D4D header layout and covers all 26 opcodes (0x0001..=0x001A)", () => {
    expect(fixtures.magic).toBe("0x4D4D");
    expect(fixtures.protocol_version).toBe(1);

    const seenOpcodes = new Set();
    for (const c of fixtures.positive) {
      const buf = new Uint8Array(c.bytes);
      expect(buf.byteLength).toBeGreaterThanOrEqual(8);
      const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
      expect(view.getUint16(0, true)).toBe(0x4d4d);
      expect(view.getUint16(2, true)).toBe(c.opcode);
      expect(view.getUint32(4, true)).toBe(buf.byteLength - 8);
      seenOpcodes.add(c.opcode);
    }

    for (let op = 0x0001; op <= 0x001a; op++) {
      expect(seenOpcodes.has(op)).toBe(true);
    }

    // Verify OPCODES constants in protocol.js match golden fixture opcodes
    const opcodeByName = Object.fromEntries(fixtures.positive.map((c) => [c.name, c.opcode]));
    expect(OPCODES.MOVEMENT).toBe(opcodeByName.movement);
    expect(OPCODES.MOVEMENT_CORRECTION).toBe(opcodeByName.movement_correction);
    expect(OPCODES.INTERACTION).toBe(opcodeByName.interaction);
    expect(OPCODES.INTERACTION_RESULT).toBe(opcodeByName.interaction_result);
    expect(OPCODES.ENTITY_STATE).toBe(opcodeByName.entity_state);
    expect(OPCODES.ENTITY_DESPAWN).toBe(opcodeByName.entity_despawn);
    expect(OPCODES.PING).toBe(opcodeByName.ping);
    expect(OPCODES.PONG).toBe(opcodeByName.pong);
    expect(OPCODES.ENTITY_DELTA_BATCH).toBe(opcodeByName.entity_delta_batch_quantized);
    expect(OPCODES.CLIENT_ACK).toBe(opcodeByName.client_ack);
    expect(OPCODES.WORLD_OBJECT_SPAWN).toBe(opcodeByName.world_object_spawn);
    expect(OPCODES.WORLD_OBJECT_DELTA).toBe(opcodeByName.world_object_delta);
    expect(OPCODES.WORLD_OBJECT_DESPAWN).toBe(opcodeByName.world_object_despawn);
    expect(OPCODES.WORLD_OBJECT_RESYNC).toBe(opcodeByName.world_object_resync);
    expect(OPCODES.PLACE_OBJECT).toBe(opcodeByName.place_object);
    expect(OPCODES.INTERACT_OBJECT).toBe(opcodeByName.interact_object);
    expect(OPCODES.AUTH_REQUEST).toBe(opcodeByName.auth_request);
    expect(OPCODES.AUTH_RESPONSE).toBe(opcodeByName.auth_response);
  });

  it("encodes Movement, Interaction, ClientAck, and AuthRequest byte-for-byte identically to Rust", () => {
    const encoders = {
      encodeMovement: (p) => encodeMovement(p.entityId, p.sample),
      encodeInteraction: (p) =>
        encodeInteraction(
          p.sourceGuid,
          p.targetGuid,
          p.actionId,
          new Uint8Array(p.payload),
          p.interactionType
        ),
      encodeClientAck: (p) => encodeClientAck(p.sessionId, p.observedTick, p.ackMask),
      encodeAuthRequest: (p) => encodeAuthRequest(p.token, p.clientVersion),
    };

    const jsCases = fixtures.positive.filter((c) => c.js_encode);
    expect(jsCases.length).toBe(4);

    for (const c of jsCases) {
      const encoded = encoders[c.js_encode.fn](c.js_encode);
      expect(Array.from(encoded), `${c.name} byte mismatch`).toEqual(c.bytes);
    }
  });

  it("WebTransportClient._extractFrames slices all positive fixtures individually and concatenated", () => {
    const received = [];
    const client = new WebTransportClient();
    client.onPacket((pkt) => {
      received.push(new Uint8Array(pkt));
    });

    for (const c of fixtures.positive) {
      // Skip PONG because handleIncomingPacket intercepts PONG for RTT calculation
      if (c.opcode === OPCODES.PONG) continue;
      const before = received.length;
      const buf = new Uint8Array(c.bytes);
      const consumed = client._extractFrames(buf, false);
      expect(consumed, c.name).toBe(buf.byteLength);
      expect(received.length, c.name).toBe(before + 1);
      expect(Array.from(received[received.length - 1]), c.name).toEqual(c.bytes);
    }

    // Concatenated stream test (excluding PONG)
    const streamFixtures = fixtures.positive.filter((c) => c.opcode !== OPCODES.PONG);
    const totalLen = streamFixtures.reduce((acc, c) => acc + c.bytes.length, 0);
    const combined = new Uint8Array(totalLen);
    let offset = 0;
    for (const c of streamFixtures) {
      combined.set(c.bytes, offset);
      offset += c.bytes.length;
    }

    received.length = 0;
    const consumedAll = client._extractFrames(combined, true);
    expect(consumedAll).toBe(totalLen);
    expect(received.length).toBe(streamFixtures.length);
  });

  it("ClientWorldBridge.processPacket decodes server-to-client golden fixtures", () => {
    const byName = Object.fromEntries(fixtures.positive.map((c) => [c.name, c]));
    const bridge = new ClientWorldBridge();

    const corrections = [];
    bridge.onMovementCorrection((c) => corrections.push(c));
    bridge.processPacket(new Uint8Array(byName.movement_correction.bytes));
    expect(corrections).toHaveLength(1);
    expect(corrections[0].entityId).toBe(byName.movement_correction.expected.entity_id);
    expect(corrections[0].sequence).toBe(byName.movement_correction.expected.sequence);
    expect(corrections[0].reason).toBe(byName.movement_correction.expected.reason);

    const auths = [];
    bridge.onAuthResponse((a) => auths.push(a));
    bridge.processPacket(new Uint8Array(byName.auth_response.bytes));
    expect(auths).toHaveLength(1);
    expect(auths[0].sessionId).toBe(byName.auth_response.expected.session_id);
    expect(auths[0].playerGuid).toBe(byName.auth_response.expected.player_guid);

    const interactions = [];
    bridge.onInteractionResult((r) => interactions.push(r));
    bridge.processPacket(new Uint8Array(byName.interaction_result.bytes));
    expect(interactions).toHaveLength(1);
    expect(interactions[0].actionId).toBe(byName.interaction_result.expected.action_id);
    expect(interactions[0].success).toBe(true);

    bridge.processPacket(new Uint8Array(byName.entity_state.bytes));
    expect(bridge.entities.has(byName.entity_state.expected.entity_id)).toBe(true);
    expect(bridge.entities.get(byName.entity_state.expected.entity_id).health).toBe(85);

    bridge.processPacket(new Uint8Array(byName.entity_despawn.bytes));
    expect(bridge.entities.has(byName.entity_despawn.expected.entity_id)).toBe(false);

    bridge.processPacket(new Uint8Array(byName.entity_delta_batch_quantized.bytes));
    expect(bridge.latestServerTick).toBe(150);
    expect(bridge.entities.get(42).health).toBe(75);
    expect(bridge.entities.get(42).vx).toBeCloseTo(1.0);

    bridge.processPacket(new Uint8Array(byName.world_object_spawn.bytes));
    expect(bridge.worldObjects.has(700n)).toBe(true);
    bridge.processPacket(new Uint8Array(byName.world_object_delta.bytes));
    expect(bridge.worldObjects.get(700n).revision).toBe(2);
    bridge.processPacket(new Uint8Array(byName.world_object_despawn.bytes));
    expect(bridge.worldObjects.has(700n)).toBe(false);
  });

  it("rejects or safely handles malformed, version-mismatch, and trailing-bytes negative fixtures", () => {
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    try {
      for (const neg of fixtures.negative) {
        const received = [];
        const client = new WebTransportClient();
        client.onPacket((pkt) => {
          received.push(pkt);
        });
        const bridge = new ClientWorldBridge();
        const bytes = new Uint8Array(neg.bytes);

        if (neg.kind === "invalid_magic") {
          const consumed = client._extractFrames(bytes, false);
          expect(consumed).toBe(bytes.byteLength);
          expect(received).toHaveLength(0);
          bridge.processPacket(bytes);
          expect(bridge.receivedPackets).toBe(0);
        } else if (
          neg.kind === "truncated_header" ||
          neg.kind === "truncated_payload" ||
          neg.kind === "oversized_payload"
        ) {
          const consumed = client._extractFrames(bytes, false);
          expect(consumed).toBe(0);
          expect(received).toHaveLength(0);
        } else if (neg.kind === "trailing_bytes") {
          const consumed = client._extractFrames(bytes, false);
          expect(consumed).toBe(16);
          expect(consumed).toBeLessThan(bytes.byteLength);
          expect(received).toHaveLength(1);
        } else if (neg.kind === "version_mismatch") {
          const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
          const tokenLen = view.getUint16(8, true);
          const clientVersion = view.getUint32(10 + tokenLen, true);
          expect(clientVersion).toBe(neg.expected_client_version);
          expect(clientVersion).not.toBe(fixtures.protocol_version);
        } else if (neg.kind === "unknown_opcode" || neg.kind === "malformed_payload") {
          // Transport framing still slices the frame, bridge ignores unknown/malformed payloads safely
          bridge.processPacket(bytes);
          expect(bridge.entities.size).toBe(0);
        }
      }
    } finally {
      warnSpy.mockRestore();
    }
  });
});
