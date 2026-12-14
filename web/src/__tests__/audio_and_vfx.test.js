import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import * as THREE from "three";
import { SoundscapeEngine, getSoundscapeEngine } from "../audio.js";
import { WorldRenderer } from "../renderer.js";
import { AsteroidRenderer } from "../games/asteroid/renderer.js";
import { CHUNK_VOXELS, VOXEL_VOID_CRYSTAL } from "../games/asteroid/voxel_client.js";

function createMockAudioContext() {
  const createdOscillators = [];
  const createdGains = [];
  const createdFilters = [];
  const createdBufferSources = [];

  const makeParam = (initial = 0) => ({
    value: initial,
    setValueAtTime: vi.fn((v) => {
      paramValue = v;
    }),
    linearRampToValueAtTime: vi.fn(),
    exponentialRampToValueAtTime: vi.fn(),
    setTargetAtTime: vi.fn(),
  });

  let paramValue = 0;

  const ctx = {
    state: "running",
    currentTime: 1.0,
    sampleRate: 44100,
    destination: { kind: "destination" },
    resume: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    createGain: vi.fn(() => {
      const node = {
        gain: makeParam(1),
        connect: vi.fn(),
        disconnect: vi.fn(),
      };
      createdGains.push(node);
      return node;
    }),
    createOscillator: vi.fn(() => {
      const node = {
        type: "sine",
        frequency: makeParam(440),
        connect: vi.fn(),
        disconnect: vi.fn(),
        start: vi.fn(),
        stop: vi.fn(),
      };
      createdOscillators.push(node);
      return node;
    }),
    createBiquadFilter: vi.fn(() => {
      const node = {
        type: "lowpass",
        frequency: makeParam(350),
        Q: makeParam(1),
        connect: vi.fn(),
        disconnect: vi.fn(),
      };
      createdFilters.push(node);
      return node;
    }),
    createBuffer: vi.fn((channels, length, sampleRate) => ({
      numberOfChannels: channels,
      length,
      sampleRate,
      getChannelData: () => new Float32Array(length),
    })),
    createBufferSource: vi.fn(() => {
      const node = {
        buffer: null,
        loop: false,
        connect: vi.fn(),
        disconnect: vi.fn(),
        start: vi.fn(),
        stop: vi.fn(),
      };
      createdBufferSources.push(node);
      return node;
    }),
    _debug: {
      createdOscillators,
      createdGains,
      createdFilters,
      createdBufferSources,
      get lastParamValue() {
        return paramValue;
      },
    },
  };
  return ctx;
}

describe("SoundscapeEngine (WebAudio procedural synthesizer)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("safely no-ops when AudioContext is unavailable while tracking mute & volume", () => {
    const engine = new SoundscapeEngine({ bindKeyboard: false, volume: 0.7, muted: false });
    expect(engine.getVolume()).toBeCloseTo(0.7);
    expect(engine.isMuted()).toBe(false);

    expect(engine.setVolume(1.5)).toBe(1);
    expect(engine.setVolume(-0.5)).toBe(0);
    expect(engine.setVolume(0.5)).toBe(0.5);

    const events = [];
    const unsub = engine.onChange((s) => events.push(s));
    expect(engine.toggleMute()).toBe(true);
    expect(engine.isMuted()).toBe(true);
    expect(engine.toggleMute()).toBe(false);
    expect(events.length).toBe(2);
    unsub();

    // All synthesis calls must safely no-op without throwing
    expect(() => engine.setThrusterLevel(0.8)).not.toThrow();
    expect(engine.playMiningBeam(0.2)).toBe(false);
    expect(engine.playOreChime(3)).toBe(false);
    expect(engine.playPvpLaser()).toBe(false);
    expect(engine.playHullHit(1.0)).toBe(false);
    expect(engine.playDockingLock()).toBe(false);
    expect(engine.playCoinClink()).toBe(false);
    expect(() => engine.startVillageAmbience()).not.toThrow();
    expect(() => engine.stopVillageAmbience()).not.toThrow();
    expect(() => engine.dispose()).not.toThrow();
  });

  it("synthesizes all game sound effects with mocked AudioContext and respects mute/volume", () => {
    const mockCtx = createMockAudioContext();
    const engine = new SoundscapeEngine({
      bindKeyboard: false,
      volume: 0.8,
      audioContextFactory: () => mockCtx,
    });

    expect(engine.isSupported()).toBe(true);

    engine.setThrusterLevel(0.6);
    expect(mockCtx._debug.createdOscillators.length).toBeGreaterThanOrEqual(2);

    expect(engine.playMiningBeam(0.25)).toBe(true);
    expect(engine.playOreChime(1)).toBe(true);
    expect(engine.playOreChime(2)).toBe(true);
    expect(engine.playOreChime(3)).toBe(true);
    expect(engine.playPvpLaser()).toBe(true);
    expect(engine.playHullHit(1.2)).toBe(true);
    expect(engine.playDockingLock()).toBe(true);
    expect(engine.playCoinClink()).toBe(true);

    engine.startVillageAmbience();
    expect(mockCtx._debug.createdBufferSources.length).toBeGreaterThanOrEqual(2);
    engine.stopVillageAmbience();

    // Muting silences master gain and blocks one-shot triggers
    engine.toggleMute();
    expect(engine.masterGain.gain.setTargetAtTime).toHaveBeenCalledWith(0, 1.0, 0.02);
    expect(engine.playPvpLaser()).toBe(false);

    engine.setMuted(false);
    engine.setVolume(0.4);
    expect(engine.masterGain.gain.setTargetAtTime).toHaveBeenCalledWith(0.4, 1.0, 0.02);

    engine.dispose();
    expect(mockCtx.close).toHaveBeenCalledTimes(1);
  });

  it("toggles mute on M keydown on window while ignoring editable inputs", () => {
    const listeners = new Map();
    const origWindow = globalThis.window;
    globalThis.window = {
      addEventListener: (type, fn) => listeners.set(type, fn),
      removeEventListener: (type) => listeners.delete(type),
    };

    try {
      const engine = new SoundscapeEngine({ bindKeyboard: true });
      const onKeyDown = listeners.get("keydown");
      expect(typeof onKeyDown).toBe("function");

      // Should ignore when target is an INPUT
      onKeyDown({ key: "m", target: { tagName: "INPUT" } });
      expect(engine.isMuted()).toBe(false);

      // Should ignore repeats
      onKeyDown({ key: "m", repeat: true, target: { tagName: "BODY" } });
      expect(engine.isMuted()).toBe(false);

      // Should toggle on 'm' and 'M'
      onKeyDown({ key: "m", target: { tagName: "BODY" } });
      expect(engine.isMuted()).toBe(true);

      onKeyDown({ key: "M", target: { tagName: "BODY" } });
      expect(engine.isMuted()).toBe(false);

      engine.dispose();
      expect(listeners.has("keydown")).toBe(false);
    } finally {
      globalThis.window = origWindow;
    }
  });

  it("returns a shared singleton from getSoundscapeEngine()", () => {
    const a = getSoundscapeEngine();
    const b = getSoundscapeEngine();
    expect(a).toBe(b);
  });
});

describe("WorldRenderer selective bloom, particles, sprites, and recoil", () => {
  let renderer;

  beforeEach(() => {
    renderer = new WorldRenderer(null);
    renderer.camera = new THREE.PerspectiveCamera(60, 16 / 9, 0.1, 1000);
  });

  afterEach(() => {
    renderer.dispose();
  });

  it("falls back to direct renderer.render when EffectComposer is unavailable", () => {
    const mockWebGL = { render: vi.fn(), dispose: vi.fn() };
    renderer.renderer = mockWebGL;
    renderer.composer = null;

    renderer.render();
    expect(mockWebGL.render).toHaveBeenCalledWith(renderer.scene, renderer.camera);

    // Uses composer when available and bloomEnabled is true
    const mockComposer = { render: vi.fn(), setSize: vi.fn(), dispose: vi.fn() };
    renderer.composer = mockComposer;
    renderer.render();
    expect(mockComposer.render).toHaveBeenCalledTimes(1);

    // Falls back to direct render when bloomEnabled is false
    renderer.bloomEnabled = false;
    renderer.render();
    expect(mockWebGL.render).toHaveBeenCalledTimes(2);
  });

  it("spawns and expires floating feedback sprites and particle bursts", () => {
    const sprite = renderer.spawnFloatingSprite({ x: 1, y: 2, z: 3 }, "-25%", "#ef4444", {
      durationMs: 120,
    });
    expect(sprite).toBeTruthy();
    expect(renderer.floatingSprites.length).toBe(1);

    const burst = renderer.spawnParticleBurst({ x: 0, y: 1, z: 0 }, 0xfbbf24, 8, 100);
    expect(burst).toBeTruthy();
    expect(renderer.particleBursts.length).toBe(1);

    renderer.render();
    expect(renderer.floatingSprites.length).toBe(1);

    renderer.clear();
    expect(renderer.floatingSprites.length).toBe(0);
    expect(renderer.particleBursts.length).toBe(0);
  });

  it("applies subtle camera recoil and spawns damage sprite on HP drop", () => {
    const stride = 9;
    const makeBuf = (hp) => {
      const buf = new Float32Array(stride);
      const u32 = new Uint32Array(buf.buffer);
      u32[0] = 42;
      u32[1] = 0;
      buf[2] = 5;
      buf[3] = 0;
      buf[4] = 5;
      buf[5] = 0;
      buf[6] = hp;
      buf[7] = 0;
      buf[8] = 0;
      return buf;
    };

    renderer.syncEntities(makeBuf(1.0), 42n);
    expect(renderer.floatingSprites.length).toBe(0);

    renderer.syncEntities(makeBuf(0.7), 42n);
    expect(renderer.floatingSprites.length).toBe(1);
    expect(renderer._recoilState).toBeTruthy();

    renderer.updateCamera({ x: 5, y: 0, z: 5 });
    expect(Number.isFinite(renderer.camera.position.x)).toBe(true);
    expect(Number.isFinite(renderer.camera.position.y)).toBe(true);
  });
});

describe("AsteroidRenderer selective bloom, Void Crystal veins, voxel bursts, and recoil", () => {
  let renderer;

  beforeEach(() => {
    renderer = new AsteroidRenderer(null);
  });

  afterEach(() => {
    renderer.dispose();
  });

  it("spawns glowing laser beams (toneMapped=false), voxel bursts, and camera recoil", () => {
    const beam = renderer.spawnLaserBeam(
      { x: 0, y: 0, z: 0 },
      { x: 0, y: 0, z: -12 },
      0xef4444,
      200
    );
    expect(beam).toBeTruthy();
    expect(beam.userData.coreMesh.material.toneMapped).toBe(false);
    expect(beam.userData.glowMesh.material.toneMapped).toBe(false);
    expect(renderer.laserBeams.length).toBe(1);
    expect(renderer.voxelBursts.length).toBe(1);
    expect(renderer._recoilState).toBeTruthy();

    renderer.updateCamera({ x: 0, y: 0, z: 0 }, 0, 0, 0);
    expect(Number.isFinite(renderer.camera.position.y)).toBe(true);

    renderer.clear();
    expect(renderer.laserBeams.length).toBe(0);
    expect(renderer.voxelBursts.length).toBe(0);
  });

  it("renders Void Crystal vein bloom nodes when chunks contain VOXEL_VOID_CRYSTAL", () => {
    const voxels = new Uint16Array(CHUNK_VOXELS);
    voxels[0] = VOXEL_VOID_CRYSTAL;
    voxels[19] = VOXEL_VOID_CRYSTAL;

    const fakeClient = {
      dirtyMeshes: new Set(["0,0,0"]),
      chunks: new Map([["0,0,0", { x: 0, y: 0, z: 0, voxels, oreCount: 2 }]]),
      buildChunkGeometry: () => {
        const geo = new THREE.BufferGeometry();
        geo.setAttribute("position", new THREE.BufferAttribute(new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]), 3));
        return geo;
      },
    };

    renderer.syncVoxelChunks(fakeClient);
    expect(renderer.crystalVeins.has("0,0,0")).toBe(true);
    const veinGroup = renderer.crystalVeins.get("0,0,0");
    expect(veinGroup.children.length).toBe(2);
    expect(veinGroup.children[0].material.toneMapped).toBe(false);

    renderer.clear();
    expect(renderer.crystalVeins.size).toBe(0);
  });

  it("triggers floating sprites for ore shininess increase, docking lock, and hull damage", () => {
    const stride = 9;
    const makeBuf = (x, y, z, hp) => {
      const buf = new Float32Array(stride);
      const u32 = new Uint32Array(buf.buffer);
      u32[0] = 77;
      u32[1] = 0;
      buf[2] = x;
      buf[3] = y;
      buf[4] = z;
      buf[5] = 0;
      buf[6] = hp;
      buf[7] = 0;
      buf[8] = 0;
      return buf;
    };

    // Frame 1: outside safe zone, tier 0, full HP
    renderer.syncEntities(makeBuf(40, 0, 0, 1.0), 77n, null, { stateFlags: 0 });
    expect(renderer.floatingSprites.length).toBe(0);

    // Frame 2: enter safe zone (DOCKED), shininess tier increases (+ORE), HP drops (-20%)
    renderer.syncEntities(makeBuf(5, 0, 0, 0.8), 77n, null, { stateFlags: 200 << 16 });
    expect(renderer.floatingSprites.length).toBe(3);
  });

  it("uses EffectComposer when available and falls back to renderer.render otherwise", () => {
    const mockWebGL = { render: vi.fn(), dispose: vi.fn() };
    const mockComposer = { render: vi.fn(), setSize: vi.fn(), dispose: vi.fn() };
    renderer.renderer = mockWebGL;
    renderer.composer = mockComposer;

    renderer.render();
    expect(mockComposer.render).toHaveBeenCalledTimes(1);

    renderer.composer = null;
    renderer.render();
    expect(mockWebGL.render).toHaveBeenCalledWith(renderer.scene, renderer.camera);
  });
});
