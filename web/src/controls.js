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
