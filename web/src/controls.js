const KEY_BINDINGS = {
  w: "w",
  a: "a",
  s: "s",
  d: "d",
  arrowup: "arrowUp",
  arrowdown: "arrowDown",
  arrowleft: "arrowLeft",
  arrowright: "arrowRight",
};

const CODE_BINDINGS = {
  ArrowUp: "arrowUp",
  ArrowDown: "arrowDown",
  ArrowLeft: "arrowLeft",
  ArrowRight: "arrowRight",
  Space: "space",
};

/**
 * Keyboard and pointer controls for player character.
 */
export class PlayerControls {
  constructor() {
    this.keys = {
      w: false,
      a: false,
      s: false,
      d: false,
      arrowUp: false,
      arrowDown: false,
      arrowLeft: false,
      arrowRight: false,
      space: false,
    };

    this.position = { x: 0.0, y: 0.0, z: 5.0 };
    this.yaw = 0.0;
    this.speed = 7.5; // units/sec (comfortable headroom below server 10.0 m/s cap)
    this.turnSpeed = 2.5; // rad/sec
    this.sequence = 1;
    this.onCastCallback = null;

    if (typeof window !== "undefined") {
      this.initListeners();
    }
  }

  setKeyState(e, pressed) {
    const tag = typeof e?.target?.tagName === "string" ? e.target.tagName.toUpperCase() : "";
    if (
      pressed &&
      (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || e?.target?.isContentEditable)
    ) {
      return;
    }
    const key = typeof e?.key === "string" ? e.key.toLowerCase() : "";
    const bound = KEY_BINDINGS[key] || CODE_BINDINGS[e?.code];
    if (bound) {
      this.keys[bound] = pressed;
    }
    if (pressed && e?.code === "Space" && this.onCastCallback) {
      this.onCastCallback();
    }
  }

  initListeners() {
    window.addEventListener("keydown", (e) => {
      this.setKeyState(e, true);
    });

    window.addEventListener("keyup", (e) => {
      this.setKeyState(e, false);
    });
  }

  onCast(callback) {
    this.onCastCallback = callback;
  }

  clearKeys() {
    for (const k of Object.keys(this.keys)) {
      this.keys[k] = false;
    }
  }

  /**
   * Advances player position based on active keys and delta time.
   */
  update(dt) {
    // Yaw rotation with A/D and ArrowLeft/ArrowRight (E is reserved for Interact/Barter)
    if (this.keys.a || this.keys.arrowLeft) this.yaw += this.turnSpeed * dt;
    if (this.keys.d || this.keys.arrowRight) this.yaw -= this.turnSpeed * dt;

    // Movement relative to facing direction (matches Three.js rotation.y = yaw with +Z nose)
    let moveForward = 0.0;

    if (this.keys.w || this.keys.arrowUp) moveForward += 1.0;
    if (this.keys.s || this.keys.arrowDown) moveForward -= 1.0;

    if (moveForward !== 0.0) {
      const cos = Math.cos(this.yaw);
      const sin = Math.sin(this.yaw);

      // Forward vector: (+sin, +cos) in XZ plane matches group.rotation.y = yaw with nose at +Z
      this.position.x += sin * moveForward * this.speed * dt;
      this.position.z += cos * moveForward * this.speed * dt;
    }
  }

  /**
   * Returns current kinematic snapshot for outgoing movement packet.
   */
  sample() {
    return {
      x: this.position.x,
      y: this.position.y,
      z: this.position.z,
      yaw: this.yaw,
      sequence: this.sequence++,
    };
  }

  setPosition(x, y, z) {
    this.position.x = x;
    this.position.y = y;
    this.position.z = z;
  }

  /**
   * Reconciles authoritative movement correction from server.
   */
  reconcile(sequence, x, y, z) {
    this.setPosition(x, y, z);
    if (this.sequence <= sequence) {
      this.sequence = sequence + 1;
    }
  }
}

const FREECAM_KEY_BINDINGS = {
  w: "w",
  a: "a",
  s: "s",
  d: "d",
  c: "c",
  shift: "shift",
  arrowup: "arrowUp",
  arrowdown: "arrowDown",
  arrowleft: "arrowLeft",
  arrowright: "arrowRight",
};

const FREECAM_CODE_BINDINGS = {
  ArrowUp: "arrowUp",
  ArrowDown: "arrowDown",
  ArrowLeft: "arrowLeft",
  ArrowRight: "arrowRight",
  Space: "space",
  ShiftLeft: "shift",
  ShiftRight: "shift",
};

/**
 * Spectator Free-Cam controller for observing bot swarms and cross-node
 * migrations without moving the local player avatar.
 */
export class FreeCamController {
  constructor() {
    this.enabled = false;
    this.position = { x: 0.0, y: 12.0, z: 22.0 };
    this.yaw = 0.0;
    this.pitch = -0.35;
    this.speed = 18.0;
    this.boostMultiplier = 2.0;
    this.turnSpeed = 2.0;
    this.keys = {
      w: false,
      a: false,
      s: false,
      d: false,
      c: false,
      shift: false,
      arrowUp: false,
      arrowDown: false,
      arrowLeft: false,
      arrowRight: false,
      space: false,
    };

    if (typeof window !== "undefined") {
      window.addEventListener("keydown", (e) => this.setKeyState(e, true));
      window.addEventListener("keyup", (e) => this.setKeyState(e, false));
    }
  }

  setKeyState(e, pressed) {
    if (!this.enabled) return;
    const tag = typeof e?.target?.tagName === "string" ? e.target.tagName.toUpperCase() : "";
    if (
      pressed &&
      (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || e?.target?.isContentEditable)
    ) {
      return;
    }
    const key = typeof e?.key === "string" ? e.key.toLowerCase() : "";
    const bound = FREECAM_KEY_BINDINGS[key] || FREECAM_CODE_BINDINGS[e?.code];
    if (bound) {
      this.keys[bound] = pressed;
    }
  }

  clearKeys() {
    for (const k of Object.keys(this.keys)) {
      this.keys[k] = false;
    }
  }

  activate(originPos = { x: 0, y: 0, z: 0 }, currentCameraPos = null) {
    this.enabled = true;
    this.clearKeys();
    const ox = Number(originPos?.x) || 0;
    const oy = Number(originPos?.y) || 0;
    const oz = Number(originPos?.z) || 0;

    if (
      currentCameraPos &&
      Number.isFinite(currentCameraPos.x) &&
      Number.isFinite(currentCameraPos.y) &&
      Number.isFinite(currentCameraPos.z)
    ) {
      this.position = {
        x: currentCameraPos.x,
        y: Math.max(2.0, currentCameraPos.y),
        z: currentCameraPos.z,
      };
    } else {
      this.position = { x: ox, y: oy + 10.0, z: oz + 16.0 };
    }

    const dx = ox - this.position.x;
    const dy = oy + 1.5 - this.position.y;
    const dz = oz - this.position.z;
    const horiz = Math.hypot(dx, dz) || 1.0;
    this.yaw = Math.atan2(-dx, -dz);
    this.pitch = Math.max(-1.45, Math.min(1.45, Math.atan2(dy, horiz)));
  }

  deactivate() {
    this.enabled = false;
    this.clearKeys();
  }

  applyMouseDrag(dx, dy) {
    if (!this.enabled) return;
    this.yaw -= dx * 0.005;
    this.pitch = Math.max(-1.45, Math.min(1.45, this.pitch - dy * 0.005));
  }

  getForwardVector() {
    const cosPitch = Math.cos(this.pitch);
    return {
      x: -Math.sin(this.yaw) * cosPitch,
      y: Math.sin(this.pitch),
      z: -Math.cos(this.yaw) * cosPitch,
    };
  }

  update(dt) {
    if (!this.enabled) return;
    if (this.keys.arrowLeft) this.yaw += this.turnSpeed * dt;
    if (this.keys.arrowRight) this.yaw -= this.turnSpeed * dt;

    const moveSpeed = this.speed * (this.keys.shift ? this.boostMultiplier : 1.0);
    let forwardInput = 0.0;
    let strafeInput = 0.0;
    let verticalInput = 0.0;

    if (this.keys.w || this.keys.arrowUp) forwardInput += 1.0;
    if (this.keys.s || this.keys.arrowDown) forwardInput -= 1.0;
    if (this.keys.d) strafeInput += 1.0;
    if (this.keys.a) strafeInput -= 1.0;
    if (this.keys.space) verticalInput += 1.0;
    if (this.keys.c) verticalInput -= 1.0;

    if (forwardInput !== 0.0) {
      const fwd = this.getForwardVector();
      this.position.x += fwd.x * forwardInput * moveSpeed * dt;
      this.position.y += fwd.y * forwardInput * moveSpeed * dt;
      this.position.z += fwd.z * forwardInput * moveSpeed * dt;
    }

    if (strafeInput !== 0.0) {
      const rightX = Math.cos(this.yaw);
      const rightZ = -Math.sin(this.yaw);
      this.position.x += rightX * strafeInput * moveSpeed * dt;
      this.position.z += rightZ * strafeInput * moveSpeed * dt;
    }

    if (verticalInput !== 0.0) {
      this.position.y += verticalInput * moveSpeed * dt;
    }

    this.position.y = Math.max(1.0, this.position.y);
  }

  applyToCamera(camera) {
    if (!this.enabled || !camera) return;
    camera.position.set(this.position.x, this.position.y, this.position.z);
    const fwd = this.getForwardVector();
    camera.lookAt(
      this.position.x + fwd.x * 10.0,
      this.position.y + fwd.y * 10.0,
      this.position.z + fwd.z * 10.0
    );
  }
}
