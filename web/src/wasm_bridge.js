import * as THREE from "three";

let cachedWasmModule = null;
let wasmLoadPromise = null;

/**
 * Normalizes a 64-bit BigInt GUID to a JS Number when within MAX_SAFE_INTEGER,
 * or keeps it as BigInt for lossless Map keys.
 */
export function normalizeGuid(rawBigInt) {
  const big = typeof rawBigInt === "bigint" ? rawBigInt : BigInt(rawBigInt);
  return big <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(big) : big;
}

/**
 * Loads and initializes the compiled `shardspan-client-wasm` package if available.
 * Uses `import.meta.glob` so Vite bundles `./wasm-pkg/shardspan_client_wasm.js` when
 * built via `wasm-pack`, while remaining safe in isolated Vitest environments.
 */
export async function loadClientWasm(customLoader = null) {
  if (cachedWasmModule) return cachedWasmModule;
  if (wasmLoadPromise) return wasmLoadPromise;

  wasmLoadPromise = (async () => {
    try {
      let mod = null;
      if (typeof customLoader === "function") {
        mod = await customLoader();
      } else if (typeof import.meta !== "undefined" && typeof import.meta.glob === "function") {
        const modules = import.meta.glob("./wasm-pkg/shardspan_client_wasm.js");
        const loader = modules["./wasm-pkg/shardspan_client_wasm.js"];
        if (!loader) {
          return null;
        }
        mod = await loader();
      }

      if (!mod) return null;
      if (typeof mod.default === "function") {
        await mod.default();
      }
      cachedWasmModule = mod;
      return cachedWasmModule;
    } catch (err) {
      console.warn("[WASM] Failed to initialize shardspan-client-wasm, falling back to JS bridge:", err);
      return null;
    } finally {
      wasmLoadPromise = null;
    }
  })();

  return wasmLoadPromise;
}

/**
 * Adapter wrapping Rust `WasmClientWorld` (`shardspan-client-wasm`) with the same
 * interface as `ClientWorldBridge` for `web/src/main.js`.
 */
export class WasmWorldAdapter {
  constructor(wasmModule, wasmWorld = null) {
    this.isWasmBacked = true;
    this.wasmModule = wasmModule;
    this.wasm = wasmWorld || new wasmModule.WasmClientWorld();
    this.entities = new Map();
    this.localPlayerGuid = 1;
    this.sessionId = 0;
    this.isAuthenticated = false;
    this.latestServerTick = 0;
    this.latestBaselineTick = 0;
    this.receivedPackets = 0;
    this.clientTime = 0.0;
    this._telemetry = {};
    this._decoder = new TextDecoder();

    this.onInteractionResultCallback = null;
    this.onAuthResponseCallback = null;
    this.onMovementCorrectionCallback = null;
    this.onLocalPlayerKeyframeCallback = null;
    this.onServerTickCallback = null;
  }

  onLocalPlayerKeyframe(callback) {
    this.onLocalPlayerKeyframeCallback = callback;
  }

  onServerTick(callback) {
    this.onServerTickCallback = callback;
  }

  onMovementCorrection(callback) {
    this.onMovementCorrectionCallback = callback;
  }

  onInteractionResult(callback) {
    this.onInteractionResultCallback = callback;
  }

  onAuthResponse(callback) {
    this.onAuthResponseCallback = callback;
  }

  clear() {
    this.wasm.clear();
    this.entities.clear();
    this.localPlayerGuid = 1;
    this.sessionId = 0;
    this.isAuthenticated = false;
    this.latestServerTick = 0;
    this.latestBaselineTick = 0;
    this.receivedPackets = 0;
    this.clientTime = 0.0;
  }

  processPacket(data) {
    const bytes = data instanceof Uint8Array ? data : new Uint8Array(data.buffer || data, data.byteOffset || 0, data.byteLength);
    try {
      this.wasm.process_packet(bytes);
    } catch (err) {
      console.warn("[WASM] process_packet error:", err);
      return;
    }

    this.receivedPackets++;

    // Drain structured Rust events (server_tick, auth_response, movement_correction, local_player_keyframe)
    const eventsJson = this.wasm.drain_events_json();
    if (eventsJson && eventsJson !== "[]") {
      try {
        const events = JSON.parse(eventsJson);
        for (const ev of events) {
          if (ev.type === "server_tick") {
            this.latestServerTick = ev.server_tick ?? this.latestServerTick;
            this.latestBaselineTick = ev.baseline_tick ?? this.latestBaselineTick;
            if (this.onServerTickCallback) {
              this.onServerTickCallback({
                sessionId: this.sessionId,
                serverTick: this.latestServerTick,
                baselineTick: this.latestBaselineTick,
              });
            }
          } else if (ev.type === "auth_response") {
            const sessionId = normalizeGuid(ev.session_id);
            const playerGuid = normalizeGuid(ev.player_guid);
            if (ev.success) {
              this.sessionId = sessionId;
              this.localPlayerGuid = playerGuid;
              this.isAuthenticated = true;
              console.log(`[Auth/WASM] Authenticated as Player Guid ${playerGuid}, Session ${sessionId}`);
              if (this.onAuthResponseCallback) {
                this.onAuthResponseCallback({
                  sessionId,
                  playerGuid,
                  success: true,
                  errorCode: ev.error_code ?? 0,
                });
              }
            }
          } else if (ev.type === "movement_correction") {
            const rawEntityId = BigInt(ev.entity_id);
            const entityId = normalizeGuid(rawEntityId);
            if (this.onMovementCorrectionCallback) {
              this.onMovementCorrectionCallback({
                entityId,
                rawEntityId,
                x: ev.x,
                y: ev.y,
                z: ev.z,
                vx: ev.vx,
                vy: ev.vy,
                vz: ev.vz,
                sequence: ev.sequence,
                reason: ev.reason,
              });
            }
          } else if (ev.type === "local_player_keyframe") {
            const entityId = normalizeGuid(ev.entity_id);
            if (this.onLocalPlayerKeyframeCallback) {
              this.onLocalPlayerKeyframeCallback({
                entityId,
                x: ev.x,
                y: ev.y,
                z: ev.z,
                yaw: ev.yaw,
              });
            }
          }
        }
      } catch (err) {
        console.warn("[WASM] Failed to parse events JSON:", err);
      }
    }

    // Drain lossless binary InteractionResult packets
    while (true) {
      const res = this.wasm.take_interaction_result();
      if (!res) break;
      try {
        const actionId = res.action_id();
        const success = res.success();
        const errorCode = res.error_code();
        const rawBytes = res.payload();
        let payloadText = "";
        let payloadJson = null;
        const moduleId = (actionId >>> 16) & 0xffff;
        if (rawBytes && rawBytes.byteLength > 0 && moduleId !== 0x00a0) {
          payloadText = this._decoder.decode(rawBytes);
          try {
            payloadJson = JSON.parse(payloadText);
          } catch (_) {}
        }
        if (this.onInteractionResultCallback) {
          this.onInteractionResultCallback({
            actionId,
            success,
            errorCode,
            text: payloadText,
            data: payloadJson,
            rawBytes: rawBytes || new Uint8Array(0),
          });
        }
      } finally {
        if (typeof res.free === "function") {
          res.free();
        }
      }
    }

    this._syncEntitiesFromWasm();
  }

  update(dt) {
    this.clientTime += dt;
    this.wasm.update(dt);
    this._syncEntitiesFromWasm();
  }

  _syncEntitiesFromWasm() {
    const buf = this.wasm.get_render_buffer();
    const stride = 9;
    const count = Math.floor(buf.length / stride);
    const u32 = new Uint32Array(buf.buffer, buf.byteOffset, buf.length);
    const seen = new Set();

    for (let i = 0; i < count; i++) {
      const off = i * stride;
      const guidBig = (BigInt(u32[off + 1]) << 32n) | BigInt(u32[off]);
      const id = normalizeGuid(guidBig);
      seen.add(id);

      const x = buf[off + 2];
      const y = buf[off + 3];
      const z = buf[off + 4];
      const yaw = buf[off + 5];
      const hpPct = buf[off + 6];
      const castPct = buf[off + 7];
      const type = Math.floor(buf[off + 8]);

      const existing = this.entities.get(id);
      if (existing) {
        existing.x = x;
        existing.y = y;
        existing.z = z;
        existing.yaw = yaw;
        existing.hpPct = hpPct;
        existing.castPct = castPct;
        existing.type = type;
      } else {
        this.entities.set(id, {
          id,
          x,
          y,
          z,
          serverX: x,
          serverY: y,
          serverZ: z,
          vx: 0,
          vy: 0,
          vz: 0,
          yaw,
          serverYaw: yaw,
          pitch: 0,
          health: 100,
          maxHealth: 100,
          hpPct,
          castPct,
          stateFlags: 0,
          actionId: 0,
          type,
        });
      }
    }

    for (const key of this.entities.keys()) {
      if (!seen.has(key)) {
        this.entities.delete(key);
      }
    }
  }

  getRenderBuffer(localPlayerPos, localPlayerYaw) {
    const wasmBuf = this.wasm.get_render_buffer();
    const stride = 9;
    const count = Math.floor(wasmBuf.length / stride);
    const u32 = new Uint32Array(wasmBuf.buffer, wasmBuf.byteOffset, wasmBuf.length);
    const localBig = BigInt(this.localPlayerGuid);

    let localIndex = -1;
    for (let i = 0; i < count; i++) {
      const off = i * stride;
      const guidBig = (BigInt(u32[off + 1]) << 32n) | BigInt(u32[off]);
      if (guidBig === localBig) {
        localIndex = i;
        break;
      }
    }

    if (localIndex !== -1) {
      if (localPlayerPos) {
        const off = localIndex * stride;
        wasmBuf[off + 2] = localPlayerPos.x;
        wasmBuf[off + 3] = localPlayerPos.y;
        wasmBuf[off + 4] = localPlayerPos.z;
        wasmBuf[off + 5] = localPlayerYaw;
      }
      return wasmBuf;
    }

    // Local player not yet replicated by server (e.g. offline/sandbox): prepend local player
    const out = new Float32Array((count + 1) * stride);
    const outU32 = new Uint32Array(out.buffer);
    outU32[0] = Number(localBig & 0xffffffffn) >>> 0;
    outU32[1] = Number((localBig >> 32n) & 0xffffffffn) >>> 0;
    out[2] = localPlayerPos ? localPlayerPos.x : 0;
    out[3] = localPlayerPos ? localPlayerPos.y : 0;
    out[4] = localPlayerPos ? localPlayerPos.z : 0;
    out[5] = localPlayerYaw ?? 0;
    out[6] = 1.0;
    out[7] = 0.0;
    out[8] = 1.0;
    if (wasmBuf.length > 0) {
      out.set(wasmBuf, stride);
    }
    return out;
  }

  getWorldObjectsRenderBuffer() {
    return this.wasm.get_world_objects_render_buffer();
  }

  getTelemetry() {
    try {
      const parsed = JSON.parse(this.wasm.get_telemetry_json());
      const t = this._telemetry;
      t.entity_count = Math.max(1, parsed.entity_count ?? this.entities.size);
      t.latest_server_tick = parsed.latest_server_tick ?? this.latestServerTick;
      t.latest_baseline_tick = parsed.latest_baseline_tick ?? this.latestBaselineTick;
      t.received_packets = parsed.received_packets ?? this.receivedPackets;
      return t;
    } catch {
      return this._telemetry;
    }
  }

  getTelemetryJson() {
    return this.wasm.get_telemetry_json();
  }

  encodeMovement(x, y, z, yaw, sequence) {
    return this.wasm.encode_movement(x, y, z, yaw, sequence >>> 0);
  }

  drainAckPacket() {
    return this.wasm.drain_ack_packet() || null;
  }

  encodeAuthRequest(token = "guest", clientVersion = 1) {
    return this.wasm.encode_auth_request(token, clientVersion >>> 0);
  }

  encodeCustomInteraction(targetGuid, actionId, payloadBytes = new Uint8Array(0)) {
    return this.wasm.encode_custom_interaction(BigInt(targetGuid), actionId >>> 0, payloadBytes);
  }
}

/**
 * Converts flat Rust `VoxelChunkStore` vertex output (`[x, y, z, nx, ny, nz, voxel_id] * N`)
 * into a `THREE.BufferGeometry` with `position`, `normal`, and `color` attributes.
 */
export function buildBufferGeometryFromWasmVertices(flatVertices, getMaterialRgb) {
  const vertexStride = 7;
  const vertexCount = flatVertices ? Math.floor(flatVertices.length / vertexStride) : 0;
  const positions = new Float32Array(vertexCount * 3);
  const normals = new Float32Array(vertexCount * 3);
  const colors = new Float32Array(vertexCount * 3);

  for (let i = 0; i < vertexCount; i++) {
    const src = i * vertexStride;
    const dst = i * 3;
    positions[dst] = flatVertices[src];
    positions[dst + 1] = flatVertices[src + 1];
    positions[dst + 2] = flatVertices[src + 2];

    normals[dst] = flatVertices[src + 3];
    normals[dst + 1] = flatVertices[src + 4];
    normals[dst + 2] = flatVertices[src + 5];

    const voxelId = Math.round(flatVertices[src + 6]);
    const [r, g, b] = getMaterialRgb(voxelId);
    colors[dst] = r;
    colors[dst + 1] = g;
    colors[dst + 2] = b;
  }

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  geometry.setAttribute("normal", new THREE.BufferAttribute(normals, 3));
  geometry.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  if (vertexCount > 0) {
    geometry.computeBoundingBox();
    geometry.computeBoundingSphere();
  }
  return geometry;
}
