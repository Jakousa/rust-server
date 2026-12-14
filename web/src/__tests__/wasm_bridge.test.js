import { describe, it, expect, vi } from "vitest";
import { WasmWorldAdapter, buildBufferGeometryFromWasmVertices, normalizeGuid } from "../wasm_bridge.js";
import { AsteroidVoxelClient, VOXEL_TITANIUM, VOXEL_SOLAR_GOLD, CHUNK_VOXELS } from "../games/asteroid/voxel_client.js";

describe("WasmWorldAdapter and Voxel WASM bridge", () => {
  it("normalizes 64-bit GUIDs safely", () => {
    expect(normalizeGuid(12345n)).toBe(12345);
    const largeGuid = (2n << 56n) | 999n;
    expect(normalizeGuid(largeGuid)).toBe(largeGuid);
  });

  it("routes packets, events, binary interaction results, and render buffers through WasmClientWorld", () => {
    const events = [
      { type: "server_tick", session_id: "77", server_tick: 42, baseline_tick: 40 },
      { type: "auth_response", session_id: "77", player_guid: "55555", success: true, error_code: 0 },
      { type: "local_player_keyframe", entity_id: "55555", x: 1.0, y: 2.0, z: 3.0, yaw: 0.5 },
      { type: "movement_correction", entity_id: "55555", x: 1.5, y: 2.0, z: 3.0, vx: 0, vy: 0, vz: 0, sequence: 9, reason: 1 },
    ];

    const rawVoxelPayload = new Uint8Array([0x56, 0x58, 0x52, 0x31, 0x80, 0xff]);
    let interactionTaken = false;
    const freeSpy = vi.fn();

    const renderBuf = new Float32Array(18);
    const u32 = new Uint32Array(renderBuf.buffer);
    // Entity 0: local player 55555
    u32[0] = 55555;
    u32[1] = 0;
    renderBuf[2] = 1.0;
    renderBuf[3] = 2.0;
    renderBuf[4] = 3.0;
    renderBuf[5] = 0.5;
    renderBuf[6] = 1.0;
    renderBuf[7] = 0.0;
    renderBuf[8] = 1.0;
    // Entity 1: remote mob 90001
    u32[9] = 90001;
    u32[10] = 0;
    renderBuf[11] = 10.0;
    renderBuf[12] = 0.0;
    renderBuf[13] = -5.0;
    renderBuf[14] = 1.2;
    renderBuf[15] = 0.8;
    renderBuf[16] = 0.0;
    renderBuf[17] = 2.0;

    const mockWasmWorld = {
      process_packet: vi.fn(),
      drain_events_json: vi.fn(() => JSON.stringify(events)),
      take_interaction_result: vi.fn(() => {
        if (interactionTaken) return null;
        interactionTaken = true;
        return {
          action_id: () => (0x00a0 << 16) | 2,
          success: () => true,
          error_code: () => 0,
          payload: () => rawVoxelPayload,
          free: freeSpy,
        };
      }),
      get_render_buffer: vi.fn(() => renderBuf),
      get_world_objects_render_buffer: vi.fn(() => new Float32Array(16)),
      get_telemetry_json: vi.fn(() =>
        JSON.stringify({
          entity_count: 2,
          latest_server_tick: 42,
          latest_baseline_tick: 40,
          received_packets: 1,
        })
      ),
      update: vi.fn(),
      clear: vi.fn(),
      encode_movement: vi.fn(() => new Uint8Array([1, 2, 3])),
      drain_ack_packet: vi.fn(() => new Uint8Array([4, 5, 6])),
      encode_auth_request: vi.fn(() => new Uint8Array([7, 8, 9])),
      encode_custom_interaction: vi.fn(() => new Uint8Array([10, 11])),
    };

    const adapter = new WasmWorldAdapter({}, mockWasmWorld);
    const authCb = vi.fn();
    const tickCb = vi.fn();
    const keyframeCb = vi.fn();
    const corrCb = vi.fn();
    const interCb = vi.fn();

    adapter.onAuthResponse(authCb);
    adapter.onServerTick(tickCb);
    adapter.onLocalPlayerKeyframe(keyframeCb);
    adapter.onMovementCorrection(corrCb);
    adapter.onInteractionResult(interCb);

    adapter.processPacket(new Uint8Array([0x4d, 0x4d]));

    expect(adapter.isAuthenticated).toBe(true);
    expect(adapter.sessionId).toBe(77);
    expect(adapter.localPlayerGuid).toBe(55555);
    expect(adapter.latestServerTick).toBe(42);
    expect(authCb).toHaveBeenCalledWith({ sessionId: 77, playerGuid: 55555, success: true, errorCode: 0 });
    expect(tickCb).toHaveBeenCalledTimes(1);
    expect(keyframeCb).toHaveBeenCalledWith({ entityId: 55555, x: 1.0, y: 2.0, z: 3.0, yaw: 0.5 });
    expect(corrCb).toHaveBeenCalledTimes(1);
    expect(interCb).toHaveBeenCalledWith(
      expect.objectContaining({
        actionId: (0x00a0 << 16) | 2,
        success: true,
        rawBytes: rawVoxelPayload,
      })
    );
    expect(freeSpy).toHaveBeenCalledTimes(1);
    expect(adapter.entities.size).toBe(2);

    const outBuf = adapter.getRenderBuffer({ x: 9, y: 8, z: 7 }, 1.1);
    expect(outBuf[2]).toBe(9);
    expect(outBuf[3]).toBe(8);
    expect(outBuf[4]).toBe(7);
    expect(outBuf[5]).toBeCloseTo(1.1);

    expect(adapter.getTelemetry().latest_server_tick).toBe(42);
    expect(Array.from(adapter.encodeMovement(1, 2, 3, 0.5, 1))).toEqual([1, 2, 3]);
    expect(Array.from(adapter.drainAckPacket())).toEqual([4, 5, 6]);
    expect(Array.from(adapter.encodeAuthRequest("guest", 1))).toEqual([7, 8, 9]);

    adapter.clear();
    expect(mockWasmWorld.clear).toHaveBeenCalledTimes(1);
    expect(adapter.isAuthenticated).toBe(false);
    expect(adapter.entities.size).toBe(0);
  });

  it("builds Three.js BufferGeometry from flat WASM voxel vertices", () => {
    const flatVerts = new Float32Array([
      0, 0, 0, 0, 1, 0, VOXEL_TITANIUM,
      1, 0, 0, 0, 1, 0, VOXEL_TITANIUM,
      1, 0, 1, 0, 1, 0, VOXEL_SOLAR_GOLD,
    ]);
    const geom = buildBufferGeometryFromWasmVertices(flatVerts, (id) =>
      id === VOXEL_TITANIUM ? [0.2, 0.7, 0.9] : [1.0, 0.8, 0.1]
    );

    expect(geom.getAttribute("position").count).toBe(3);
    expect(geom.getAttribute("normal").count).toBe(3);
    expect(geom.getAttribute("color").count).toBe(3);
    expect(geom.getAttribute("color").getX(0)).toBeCloseTo(0.2);
    expect(geom.getAttribute("color").getX(2)).toBeCloseTo(1.0);
  });

  it("routes AsteroidVoxelClient chunk insertion and meshing through VoxelChunkStore when attached", () => {
    const mockStore = {
      insert_chunk_raw: vi.fn(),
      set_voxel: vi.fn(() => true),
      clear: vi.fn(),
      build_chunk_mesh_vertices: vi.fn(() => new Float32Array([0, 0, 0, 0, 0, 1, VOXEL_TITANIUM])),
    };

    const client = new AsteroidVoxelClient(mockStore);
    const voxels = new Uint16Array(CHUNK_VOXELS);
    voxels[0] = VOXEL_TITANIUM;

    client.setChunk(0, 0, 0, voxels, 3);
    expect(mockStore.insert_chunk_raw).toHaveBeenCalledWith(0, 0, 0, voxels, 3n);

    const geom = client.buildChunkGeometry(0, 0, 0);
    expect(mockStore.build_chunk_mesh_vertices).toHaveBeenCalledWith(0, 0, 0);
    expect(geom.getAttribute("position").count).toBe(1);

    client.setVoxel(0, 0, 0, 0);
    expect(mockStore.set_voxel).toHaveBeenCalledWith(0, 0, 0, 0, 0, 0, 0);

    client.clear();
    expect(mockStore.clear).toHaveBeenCalledTimes(1);
  });
});
