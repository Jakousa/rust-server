/**
 * Zero-dependency WebAudio procedural synthesizer for OpenSpec MMO.
 * Provides thruster hum, mining beam + crystalline ore chime, PvP laser + hull hit,
 * docking lock, coin/barter clink, and subtle village ambience.
 *
 * Safely no-ops when `AudioContext` is unavailable (e.g., headless/Vitest environments).
 */

const DEFAULT_VOLUME = 0.65;

function clamp01(value) {
  const num = Number(value);
  if (!Number.isFinite(num)) return 0;
  return Math.max(0, Math.min(1, num));
}

function getAudioContextCtor() {
  if (typeof globalThis === "undefined") return null;
  return globalThis.AudioContext || globalThis.webkitAudioContext || null;
}

function isEditableTarget(target) {
  if (!target) return false;
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    Boolean(target.isContentEditable)
  );
}

export class SoundscapeEngine {
  /**
   * @param {object} [options]
   * @param {number} [options.volume=0.65] Initial master volume (0..1)
   * @param {boolean} [options.muted=false] Initial mute state
   * @param {boolean} [options.bindKeyboard=true] Bind `M` key mute toggle on `window`
   * @param {Function} [options.audioContextFactory] Optional custom AudioContext factory (for testing)
   */
  constructor(options = {}) {
    this.volume = clamp01(options.volume ?? DEFAULT_VOLUME);
    this.muted = Boolean(options.muted ?? false);
    this.bindKeyboard = options.bindKeyboard !== false;
    this._audioContextFactory = options.audioContextFactory || null;

    this.ctx = null;
    this.masterGain = null;
    this._noiseBuffer = null;

    // Continuous thruster hum state
    this._thrusterNodes = null;
    this._thrusterLevel = 0;

    // Continuous village ambience state
    this._ambienceNodes = null;
    this._ambienceTimer = null;
    this._ambienceActive = false;

    this._listeners = new Set();

    if (this.bindKeyboard && typeof window !== "undefined" && typeof window.addEventListener === "function") {
      this._onKeyDown = (e) => {
        if (!e || e.repeat) return;
        if (e.ctrlKey || e.metaKey || e.altKey) return;
        if (isEditableTarget(e.target)) return;
        if (e.key === "m" || e.key === "M") {
          this.toggleMute();
        }
      };
      window.addEventListener("keydown", this._onKeyDown);

      this._onFirstGesture = () => {
        this._ensureContext();
        if (this.ctx && this.ctx.state === "suspended" && typeof this.ctx.resume === "function") {
          this.ctx.resume().catch(() => {});
        }
      };
      window.addEventListener("pointerdown", this._onFirstGesture, { passive: true });
    }
  }

  /**
   * Returns whether WebAudio `AudioContext` is supported in the current environment.
   */
  isSupported() {
    return Boolean(this._audioContextFactory || getAudioContextCtor());
  }

  /**
   * Lazily creates and wires the `AudioContext` and `masterGain`.
   * Returns `null` safely in headless environments without `AudioContext`.
   */
  _ensureContext() {
    if (this.ctx) {
      if (this.ctx.state === "suspended" && typeof this.ctx.resume === "function") {
        this.ctx.resume().catch(() => {});
      }
      return this.ctx;
    }

    let ctx = null;
    try {
      if (this._audioContextFactory) {
        ctx = this._audioContextFactory();
      } else {
        const Ctor = getAudioContextCtor();
        if (Ctor) {
          ctx = new Ctor();
        }
      }
    } catch {
      return null;
    }

    if (!ctx) return null;

    this.ctx = ctx;
    this.masterGain = ctx.createGain();
    this.masterGain.gain.value = this.muted ? 0 : this.volume;
    this.masterGain.connect(ctx.destination);
    return this.ctx;
  }

  _syncMasterGain() {
    if (!this.masterGain || !this.ctx) return;
    const target = this.muted ? 0 : this.volume;
    const now = this.ctx.currentTime || 0;
    if (typeof this.masterGain.gain.setTargetAtTime === "function") {
      this.masterGain.gain.setTargetAtTime(target, now, 0.02);
    } else {
      this.masterGain.gain.value = target;
    }
  }

  _notifyChange() {
    const state = { muted: this.muted, volume: this.volume };
    for (const cb of this._listeners) {
      try {
        cb(state);
      } catch {
        // Ignore subscriber errors
      }
    }
  }

  onChange(callback) {
    if (typeof callback !== "function") return () => {};
    this._listeners.add(callback);
    return () => this._listeners.delete(callback);
  }

  isMuted() {
    return this.muted;
  }

  setMuted(muted) {
    const next = Boolean(muted);
    if (this.muted === next) return this.muted;
    this.muted = next;
    this._syncMasterGain();
    this._notifyChange();
    return this.muted;
  }

  toggleMute() {
    return this.setMuted(!this.muted);
  }

  getVolume() {
    return this.volume;
  }

  setVolume(volume) {
    const next = clamp01(volume);
    if (this.volume === next) return this.volume;
    this.volume = next;
    this._syncMasterGain();
    this._notifyChange();
    return this.volume;
  }

  _getNoiseBuffer(ctx) {
    if (this._noiseBuffer) return this._noiseBuffer;
    const sampleRate = ctx.sampleRate || 44100;
    const length = Math.floor(sampleRate * 1.5);
    const buffer = ctx.createBuffer(1, length, sampleRate);
    const data = buffer.getChannelData(0);
    let lastOut = 0;
    for (let i = 0; i < length; i++) {
      const white = Math.random() * 2 - 1;
      // Slight pink-ish smoothing for warmer ambience/thrusters
      data[i] = (lastOut + 0.04 * white) / 1.04;
      lastOut = data[i];
      data[i] *= 2.5;
    }
    this._noiseBuffer = buffer;
    return buffer;
  }

  /**
   * Updates the continuous 6DoF thruster hum based on normalized thrust level (0..1).
   */
  setThrusterLevel(level = 0) {
    const clamped = clamp01(level);
    this._thrusterLevel = clamped;
    if (this.muted || clamped <= 0.01) {
      if (this._thrusterNodes && this.ctx) {
        const now = this.ctx.currentTime || 0;
        this._thrusterNodes.gain.gain.setTargetAtTime(0, now, 0.08);
      }
      return;
    }

    const ctx = this._ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime || 0;

    if (!this._thrusterNodes) {
      const osc = ctx.createOscillator();
      osc.type = "sawtooth";
      osc.frequency.value = 58;

      const subOsc = ctx.createOscillator();
      subOsc.type = "triangle";
      subOsc.frequency.value = 34;

      const filter = ctx.createBiquadFilter();
      filter.type = "lowpass";
      filter.frequency.value = 180;
      filter.Q.value = 1.8;

      const gain = ctx.createGain();
      gain.gain.value = 0;

      osc.connect(filter);
      subOsc.connect(filter);
      filter.connect(gain);
      gain.connect(this.masterGain);

      osc.start(now);
      subOsc.start(now);
      this._thrusterNodes = { osc, subOsc, filter, gain };
    }

    const targetGain = 0.04 + clamped * 0.11;
    const targetFreq = 54 + clamped * 44;
    const targetCutoff = 160 + clamped * 260;

    this._thrusterNodes.gain.gain.setTargetAtTime(targetGain, now, 0.06);
    this._thrusterNodes.osc.frequency.setTargetAtTime(targetFreq, now, 0.06);
    this._thrusterNodes.filter.frequency.setTargetAtTime(targetCutoff, now, 0.06);
  }

  /**
   * Plays a modulated mining laser hum/pulse.
   */
  playMiningBeam(durationSec = 0.24) {
    if (this.muted) return false;
    const ctx = this._ensureContext();
    if (!ctx) return false;

    const now = ctx.currentTime || 0;
    const dur = Math.max(0.08, Math.min(1.0, Number(durationSec) || 0.24));

    const carrier = ctx.createOscillator();
    carrier.type = "sawtooth";
    carrier.frequency.setValueAtTime(220, now);
    carrier.frequency.exponentialRampToValueAtTime(165, now + dur);

    const mod = ctx.createOscillator();
    mod.type = "sine";
    mod.frequency.value = 28;
    const modGain = ctx.createGain();
    modGain.gain.value = 42;
    mod.connect(modGain);
    modGain.connect(carrier.frequency);

    const filter = ctx.createBiquadFilter();
    filter.type = "bandpass";
    filter.frequency.value = 520;
    filter.Q.value = 2.4;

    const env = ctx.createGain();
    env.gain.setValueAtTime(0.001, now);
    env.gain.linearRampToValueAtTime(0.16, now + 0.025);
    env.gain.exponentialRampToValueAtTime(0.001, now + dur);

    carrier.connect(filter);
    filter.connect(env);
    env.connect(this.masterGain);

    carrier.start(now);
    mod.start(now);
    carrier.stop(now + dur + 0.02);
    mod.stop(now + dur + 0.02);
    return true;
  }

  /**
   * Plays a crystalline ore harmonic chime scaled by ore tier (1=Titanium, 2=Solar Gold, 3=Void Crystal).
   */
  playOreChime(tier = 1) {
    if (this.muted) return false;
    const ctx = this._ensureContext();
    if (!ctx) return false;

    const now = ctx.currentTime || 0;
    const baseFreqs = tier >= 3 ? [880, 1318.5, 1760] : tier === 2 ? [659.25, 987.77] : [523.25, 783.99];

    baseFreqs.forEach((freq, idx) => {
      const t = now + idx * 0.045;
      const osc = ctx.createOscillator();
      osc.type = idx % 2 === 0 ? "sine" : "triangle";
      osc.frequency.setValueAtTime(freq, t);

      const env = ctx.createGain();
      env.gain.setValueAtTime(0.001, t);
      env.gain.linearRampToValueAtTime(0.14 / (idx * 0.4 + 1), t + 0.012);
      env.gain.exponentialRampToValueAtTime(0.0008, t + 0.48);

      osc.connect(env);
      env.connect(this.masterGain);
      osc.start(t);
      osc.stop(t + 0.5);
    });
    return true;
  }

  /**
   * Plays a sharp PvP plasma/laser shot sweep.
   */
  playPvpLaser() {
    if (this.muted) return false;
    const ctx = this._ensureContext();
    if (!ctx) return false;

    const now = ctx.currentTime || 0;
    const osc = ctx.createOscillator();
    osc.type = "sawtooth";
    osc.frequency.setValueAtTime(1180, now);
    osc.frequency.exponentialRampToValueAtTime(135, now + 0.19);

    const filter = ctx.createBiquadFilter();
    filter.type = "bandpass";
    filter.frequency.setValueAtTime(1400, now);
    filter.frequency.exponentialRampToValueAtTime(320, now + 0.19);
    filter.Q.value = 1.8;

    const env = ctx.createGain();
    env.gain.setValueAtTime(0.22, now);
    env.gain.exponentialRampToValueAtTime(0.001, now + 0.2);

    osc.connect(filter);
    filter.connect(env);
    env.connect(this.masterGain);

    osc.start(now);
    osc.stop(now + 0.21);
    return true;
  }

  /**
   * Plays a punchy hull/armor impact thump with metallic crunch.
   */
  playHullHit(severity = 1) {
    if (this.muted) return false;
    const ctx = this._ensureContext();
    if (!ctx) return false;

    const now = ctx.currentTime || 0;
    const scale = Math.max(0.4, Math.min(1.5, Number(severity) || 1));

    // Sub-bass impact thump
    const thump = ctx.createOscillator();
    thump.type = "sine";
    thump.frequency.setValueAtTime(125, now);
    thump.frequency.exponentialRampToValueAtTime(36, now + 0.22);

    const thumpEnv = ctx.createGain();
    thumpEnv.gain.setValueAtTime(0.32 * scale, now);
    thumpEnv.gain.exponentialRampToValueAtTime(0.001, now + 0.24);

    thump.connect(thumpEnv);
    thumpEnv.connect(this.masterGain);
    thump.start(now);
    thump.stop(now + 0.25);

    // Metallic noise burst
    const noise = ctx.createBufferSource();
    noise.buffer = this._getNoiseBuffer(ctx);
    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(1200, now);
    filter.frequency.exponentialRampToValueAtTime(240, now + 0.14);

    const noiseEnv = ctx.createGain();
    noiseEnv.gain.setValueAtTime(0.18 * scale, now);
    noiseEnv.gain.exponentialRampToValueAtTime(0.001, now + 0.15);

    noise.connect(filter);
    filter.connect(noiseEnv);
    noiseEnv.connect(this.masterGain);
    noise.start(now);
    noise.stop(now + 0.16);
    return true;
  }

  /**
   * Plays a pneumatic/magnetic orbital station docking lock confirmation.
   */
  playDockingLock() {
    if (this.muted) return false;
    const ctx = this._ensureContext();
    if (!ctx) return false;

    const now = ctx.currentTime || 0;
    // Mechanical latch clunk
    const latch = ctx.createOscillator();
    latch.type = "triangle";
    latch.frequency.setValueAtTime(160, now);
    latch.frequency.exponentialRampToValueAtTime(68, now + 0.1);
    const latchEnv = ctx.createGain();
    latchEnv.gain.setValueAtTime(0.24, now);
    latchEnv.gain.exponentialRampToValueAtTime(0.001, now + 0.11);
    latch.connect(latchEnv);
    latchEnv.connect(this.masterGain);
    latch.start(now);
    latch.stop(now + 0.12);

    // Ascending confirmation tones
    [440, 659.25].forEach((freq, idx) => {
      const t = now + 0.08 + idx * 0.09;
      const osc = ctx.createOscillator();
      osc.type = "sine";
      osc.frequency.setValueAtTime(freq, t);
      const env = ctx.createGain();
      env.gain.setValueAtTime(0.001, t);
      env.gain.linearRampToValueAtTime(0.14, t + 0.015);
      env.gain.exponentialRampToValueAtTime(0.001, t + 0.25);
      osc.connect(env);
      env.connect(this.masterGain);
      osc.start(t);
      osc.stop(t + 0.26);
    });
    return true;
  }

  /**
   * Plays a bright metallic coin / barter clink.
   */
  playCoinClink() {
    if (this.muted) return false;
    const ctx = this._ensureContext();
    if (!ctx) return false;

    const now = ctx.currentTime || 0;
    [
      { freq: 1760, delay: 0 },
      { freq: 2637.02, delay: 0.048 },
    ].forEach(({ freq, delay }) => {
      const t = now + delay;
      const osc = ctx.createOscillator();
      osc.type = "sine";
      osc.frequency.setValueAtTime(freq, t);

      const env = ctx.createGain();
      env.gain.setValueAtTime(0.001, t);
      env.gain.linearRampToValueAtTime(0.16, t + 0.006);
      env.gain.exponentialRampToValueAtTime(0.0008, t + 0.24);

      osc.connect(env);
      env.connect(this.masterGain);
      osc.start(t);
      osc.stop(t + 0.25);
    });
    return true;
  }

  /**
   * Starts subtle village ambience (soft lowpass breeze + gentle pentatonic chime).
   */
  startVillageAmbience() {
    if (this._ambienceActive) return;
    this._ambienceActive = true;
    const ctx = this._ensureContext();
    if (!ctx) return;

    const now = ctx.currentTime || 0;
    const noise = ctx.createBufferSource();
    noise.buffer = this._getNoiseBuffer(ctx);
    noise.loop = true;

    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.value = 340;
    filter.Q.value = 0.7;

    const gain = ctx.createGain();
    gain.gain.setValueAtTime(0.001, now);
    gain.gain.linearRampToValueAtTime(0.032, now + 0.8);

    noise.connect(filter);
    filter.connect(gain);
    gain.connect(this.masterGain);
    noise.start(now);

    this._ambienceNodes = { noise, filter, gain };

    // Occasional gentle pentatonic breeze note
    const notes = [293.66, 329.63, 392.0, 440.0, 523.25];
    if (typeof setInterval === "function") {
      this._ambienceTimer = setInterval(() => {
        if (!this._ambienceActive || this.muted || !this.ctx || this.ctx.state !== "running") return;
        const t = this.ctx.currentTime || 0;
        const freq = notes[Math.floor(Math.random() * notes.length)];
        const osc = this.ctx.createOscillator();
        osc.type = "sine";
        osc.frequency.setValueAtTime(freq, t);

        const env = this.ctx.createGain();
        env.gain.setValueAtTime(0.0005, t);
        env.gain.linearRampToValueAtTime(0.025, t + 0.35);
        env.gain.exponentialRampToValueAtTime(0.0005, t + 1.8);

        osc.connect(env);
        env.connect(this.masterGain);
        osc.start(t);
        osc.stop(t + 1.85);
      }, 4200);
    }
  }

  stopVillageAmbience() {
    this._ambienceActive = false;
    if (this._ambienceTimer) {
      clearInterval(this._ambienceTimer);
      this._ambienceTimer = null;
    }
    if (this._ambienceNodes) {
      try {
        this._ambienceNodes.noise?.stop?.();
        this._ambienceNodes.noise?.disconnect?.();
        this._ambienceNodes.gain?.disconnect?.();
      } catch {
        // Ignore already-stopped nodes
      }
      this._ambienceNodes = null;
    }
  }

  dispose() {
    this.stopVillageAmbience();
    if (this._thrusterNodes) {
      try {
        this._thrusterNodes.osc?.stop?.();
        this._thrusterNodes.subOsc?.stop?.();
        this._thrusterNodes.gain?.disconnect?.();
      } catch {
        // Ignore already-stopped nodes
      }
      this._thrusterNodes = null;
    }
    if (typeof window !== "undefined" && typeof window.removeEventListener === "function") {
      if (this._onKeyDown) {
        window.removeEventListener("keydown", this._onKeyDown);
      }
      if (this._onFirstGesture) {
        window.removeEventListener("pointerdown", this._onFirstGesture);
      }
    }
    this._onKeyDown = null;
    this._onFirstGesture = null;
    if (this.ctx && typeof this.ctx.close === "function") {
      this.ctx.close().catch(() => {});
    }
    this.ctx = null;
    this.masterGain = null;
    this._listeners.clear();
  }
}

let sharedSoundscape = null;

/**
 * Returns the shared `SoundscapeEngine` singleton used across renderers.
 */
export function getSoundscapeEngine() {
  if (!sharedSoundscape) {
    sharedSoundscape = new SoundscapeEngine();
  }
  return sharedSoundscape;
}
