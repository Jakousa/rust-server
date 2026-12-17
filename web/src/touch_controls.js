/**
 * Detects whether the current environment supports or requests touch controls.
 * Checks `?touch=1`, `(pointer: coarse)`, `'ontouchstart' in window`, and `navigator.maxTouchPoints > 0`.
 */
export function detectTouchInput(
  win = typeof window !== "undefined" ? window : null,
  nav = typeof navigator !== "undefined" ? navigator : null
) {
  if (!win) return false;

  try {
    const search = win.location?.search || "";
    if (search) {
      const params = new URLSearchParams(search);
      const touchParam = params.get("touch");
      if (touchParam === "1" || touchParam === "true") return true;
      if (touchParam === "0" || touchParam === "false") return false;
    }
  } catch {
    // Ignore malformed query strings
  }

  if (typeof win.matchMedia === "function" && win.matchMedia("(pointer: coarse)")?.matches) {
    return true;
  }
  if ("ontouchstart" in win) {
    return true;
  }
  if ((nav?.maxTouchPoints ?? 0) > 0) {
    return true;
  }
  return false;
}

/**
 * Computes normalized movement vector `{ x, y, knobX, knobY, magnitude }` from thumbstick pointer delta.
 * `x` is in [-1, 1] (positive = right), `y` is in [-1, 1] (positive = up/forward, i.e. negative screen dy).
 */
export function computeThumbstickVector(dx, dy, maxRadius = 44, deadzone = 0.12) {
  const safeRadius = Number.isFinite(maxRadius) && maxRadius > 0 ? maxRadius : 44;
  const safeDeadzone = Number.isFinite(deadzone) && deadzone >= 0 && deadzone < 1 ? deadzone : 0.12;
  const rawDx = Number.isFinite(dx) ? dx : 0;
  const rawDy = Number.isFinite(dy) ? dy : 0;

  const dist = Math.hypot(rawDx, rawDy);
  if (dist <= 1e-6) {
    return { x: 0, y: 0, knobX: 0, knobY: 0, magnitude: 0 };
  }

  const clampedDist = Math.min(dist, safeRadius);
  const invDist = 1 / dist;
  const knobX = rawDx * invDist * clampedDist;
  const knobY = rawDy * invDist * clampedDist;
  const normMag = clampedDist / safeRadius;

  if (normMag < safeDeadzone) {
    return { x: 0, y: 0, knobX, knobY, magnitude: 0 };
  }

  const rescaledMag = (normMag - safeDeadzone) / (1 - safeDeadzone);
  const dirX = rawDx * invDist;
  const dirY = rawDy * invDist;

  return {
    x: Math.max(-1, Math.min(1, dirX * rescaledMag)),
    y: Math.max(-1, Math.min(1, -dirY * rescaledMag)),
    knobX,
    knobY,
    magnitude: Math.min(1, rescaledMag),
  };
}

/**
 * Virtual thumbstick and action button overlay for touch/mobile devices.
 */
export class TouchControlsOverlay {
  /**
   * @param {HTMLElement | null} containerElement
   * @param {object} [options]
   */
  constructor(containerElement, options = {}) {
    this.container = containerElement || null;
    this.maxRadius = options.maxRadius ?? 44;
    this.deadzone = options.deadzone ?? 0.12;
    this.enabled =
      typeof options.enabled === "boolean"
        ? options.enabled
        : detectTouchInput(options.window, options.navigator);

    this.onMove = options.onMove ?? null;
    this.onInteract = options.onInteract ?? null;
    this.onJumpBoost = options.onJumpBoost ?? null;
    this.onToggleXray = options.onToggleXray ?? null;
    this.onAction = options.onAction ?? null;

    this.moveVector = { x: 0, y: 0 };
    this.jumpBoostActive = false;
    this.gameMode = options.gameMode ?? "village";

    this._activePointerId = null;
    this._center = { x: 0, y: 0 };
    this._jumpHandledByPointer = false;

    this.thumbstickBase = null;
    this.thumbstickKnob = null;
    this.btnInteract = null;
    this.btnJump = null;
    this.btnXray = null;

    this._onPointerMoveBound = (e) => this._handlePointerMove(e);
    this._onPointerUpBound = (e) => this._handlePointerEnd(e);
    this._onTouchMoveBound = (e) => this._handleTouchMove(e);
    this._onTouchEndBound = (e) => this._handleTouchEnd(e);

    if (this.container) {
      this._render();
      this._bindEvents();
      this.setEnabled(this.enabled);
      this.setGameMode(this.gameMode);
    } else if (typeof document !== "undefined" && document.body?.dataset) {
      document.body.dataset.touch = this.enabled ? "true" : "false";
    }
  }

  _render() {
    if (!this.container) return;
    this.container.innerHTML = `
      <div class="touch-thumbstick-zone">
        <div
          id="touch-thumbstick-base"
          class="touch-thumbstick-base"
          role="application"
          aria-label="Virtual Movement Thumbstick"
        >
          <div id="touch-thumbstick-knob" class="touch-thumbstick-knob"></div>
        </div>
      </div>
      <div class="touch-action-cluster" role="group" aria-label="Touch Action Controls">
        <button id="btn-touch-interact" class="touch-action-btn touch-btn-interact" type="button">Interact</button>
        <button id="btn-touch-jump" class="touch-action-btn touch-btn-jump" type="button">Jump</button>
        <button id="btn-touch-xray" class="touch-action-btn touch-btn-xray" type="button">X-Ray</button>
      </div>
    `;

    this.thumbstickBase = this.container.querySelector("#touch-thumbstick-base");
    this.thumbstickKnob = this.container.querySelector("#touch-thumbstick-knob");
    this.btnInteract = this.container.querySelector("#btn-touch-interact");
    this.btnJump = this.container.querySelector("#btn-touch-jump");
    this.btnXray = this.container.querySelector("#btn-touch-xray");
  }

  _bindEvents() {
    if (this.thumbstickBase) {
      this.thumbstickBase.addEventListener("pointerdown", (e) => {
        e?.preventDefault?.();
        e?.stopPropagation?.();
        if (this._activePointerId !== null) return;
        this._activePointerId = e.pointerId ?? "mouse";
        if (typeof this.thumbstickBase.setPointerCapture === "function" && e.pointerId !== undefined) {
          try {
            this.thumbstickBase.setPointerCapture(e.pointerId);
          } catch {
            // Synthetic pointer events may not have active pointer capture
          }
        }
        this._captureThumbstickCenter();
        this._updateThumbstickFromClientXY(e.clientX, e.clientY);
      });

      this.thumbstickBase.addEventListener("touchstart", (e) => {
        if (this._activePointerId !== null) return;
        const touch = e.changedTouches?.[0] || e.touches?.[0];
        if (!touch) return;
        e?.preventDefault?.();
        e?.stopPropagation?.();
        this._activePointerId = `touch-${touch.identifier ?? 0}`;
        this._captureThumbstickCenter();
        this._updateThumbstickFromClientXY(touch.clientX, touch.clientY);
      }, { passive: false });
    }

    if (typeof window !== "undefined") {
      window.addEventListener("pointermove", this._onPointerMoveBound);
      window.addEventListener("pointerup", this._onPointerUpBound);
      window.addEventListener("pointercancel", this._onPointerUpBound);
      window.addEventListener("touchmove", this._onTouchMoveBound, { passive: false });
      window.addEventListener("touchend", this._onTouchEndBound);
      window.addEventListener("touchcancel", this._onTouchEndBound);
    }

    if (this.btnInteract) {
      this.btnInteract.addEventListener("pointerdown", (e) => e?.stopPropagation?.());
      this.btnInteract.addEventListener("click", (e) => {
        e?.stopPropagation?.();
        this.onInteract?.();
        this.onAction?.("interact", true);
      });
    }

    if (this.btnJump) {
      this.btnJump.addEventListener("pointerdown", (e) => {
        e?.stopPropagation?.();
        this._jumpHandledByPointer = true;
        this._setJumpBoost(true);
      });
      this.btnJump.addEventListener("pointerup", (e) => {
        e?.stopPropagation?.();
        this._setJumpBoost(false);
      });
      this.btnJump.addEventListener("pointercancel", () => {
        this._setJumpBoost(false);
      });
      this.btnJump.addEventListener("pointerleave", () => {
        if (this.jumpBoostActive) {
          this._setJumpBoost(false);
        }
      });
      this.btnJump.addEventListener("click", (e) => {
        e?.stopPropagation?.();
        if (this._jumpHandledByPointer) {
          this._jumpHandledByPointer = false;
          return;
        }
        this.onJumpBoost?.(true);
        this.onAction?.("jump_boost", true);
      });
    }

    if (this.btnXray) {
      this.btnXray.addEventListener("pointerdown", (e) => e?.stopPropagation?.());
      this.btnXray.addEventListener("click", (e) => {
        e?.stopPropagation?.();
        this.onToggleXray?.();
        this.onAction?.("xray", true);
      });
    }
  }

  _setJumpBoost(active) {
    const next = Boolean(active);
    this.jumpBoostActive = next;
    if (this.btnJump?.classList) {
      this.btnJump.classList.toggle("active", next);
    }
    this.onJumpBoost?.(next);
    this.onAction?.("jump_boost", next);
  }

  _captureThumbstickCenter() {
    if (!this.thumbstickBase || typeof this.thumbstickBase.getBoundingClientRect !== "function") {
      this._center = { x: 0, y: 0 };
      return;
    }
    const rect = this.thumbstickBase.getBoundingClientRect();
    this._center = {
      x: rect.left + rect.width / 2,
      y: rect.top + rect.height / 2,
    };
  }

  _handlePointerMove(e) {
    const pointerId = e.pointerId ?? "mouse";
    if (this._activePointerId !== pointerId) return;
    this._updateThumbstickFromClientXY(e.clientX, e.clientY);
  }

  _handlePointerEnd(e) {
    const pointerId = e.pointerId ?? "mouse";
    if (this._activePointerId !== pointerId) return;
    this.resetThumbstick();
  }

  _handleTouchMove(e) {
    if (typeof this._activePointerId !== "string" || !this._activePointerId.startsWith("touch-")) {
      return;
    }
    const targetId = Number(this._activePointerId.slice(6));
    const touchList = e.changedTouches || e.touches || [];
    for (const touch of touchList) {
      if ((touch.identifier ?? 0) === targetId) {
        e?.preventDefault?.();
        this._updateThumbstickFromClientXY(touch.clientX, touch.clientY);
        break;
      }
    }
  }

  _handleTouchEnd(e) {
    if (typeof this._activePointerId !== "string" || !this._activePointerId.startsWith("touch-")) {
      return;
    }
    const targetId = Number(this._activePointerId.slice(6));
    const touchList = e.changedTouches || [];
    for (const touch of touchList) {
      if ((touch.identifier ?? 0) === targetId) {
        this.resetThumbstick();
        break;
      }
    }
  }

  _updateThumbstickFromClientXY(clientX, clientY) {
    const dx = (Number(clientX) || 0) - this._center.x;
    const dy = (Number(clientY) || 0) - this._center.y;
    const vec = computeThumbstickVector(dx, dy, this.maxRadius, this.deadzone);
    this.moveVector = { x: vec.x, y: vec.y };

    if (this.thumbstickKnob) {
      this.thumbstickKnob.style.transform = `translate(${vec.knobX.toFixed(1)}px, ${vec.knobY.toFixed(1)}px)`;
    }
    if (this.thumbstickBase?.classList) {
      this.thumbstickBase.classList.toggle("active", vec.magnitude > 0);
    }
    this.onMove?.({ ...this.moveVector });
  }

  resetThumbstick() {
    this._activePointerId = null;
    this.moveVector = { x: 0, y: 0 };
    if (this.thumbstickKnob) {
      this.thumbstickKnob.style.transform = "translate(0px, 0px)";
    }
    if (this.thumbstickBase?.classList) {
      this.thumbstickBase.classList.remove("active");
    }
    this.onMove?.({ x: 0, y: 0 });
  }

  setEnabled(enabled) {
    this.enabled = Boolean(enabled);
    if (this.container) {
      this.container.style.display = this.enabled ? "flex" : "none";
      this.container.setAttribute?.("aria-hidden", this.enabled ? "false" : "true");
    }
    if (typeof document !== "undefined" && document.body?.dataset) {
      document.body.dataset.touch = this.enabled ? "true" : "false";
    }
    if (!this.enabled) {
      this.resetThumbstick();
      this.jumpBoostActive = false;
    }
  }

  setGameMode(mode) {
    this.gameMode = mode === "asteroid" ? "asteroid" : "village";
    if (this.btnInteract) {
      this.btnInteract.textContent = this.gameMode === "asteroid" ? "Mine" : "Interact";
    }
    if (this.btnJump) {
      this.btnJump.textContent = this.gameMode === "asteroid" ? "Boost" : "Jump";
    }
  }

  getMovementVector() {
    return {
      x: this.moveVector.x,
      y: this.moveVector.y,
      jumpBoost: this.jumpBoostActive,
    };
  }

  destroy() {
    if (typeof window !== "undefined") {
      window.removeEventListener("pointermove", this._onPointerMoveBound);
      window.removeEventListener("pointerup", this._onPointerUpBound);
      window.removeEventListener("pointercancel", this._onPointerUpBound);
      window.removeEventListener("touchmove", this._onTouchMoveBound);
      window.removeEventListener("touchend", this._onTouchEndBound);
      window.removeEventListener("touchcancel", this._onTouchEndBound);
    }
  }
}
