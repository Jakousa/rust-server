import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import {
  createMockElement,
  installMockDocument,
  installMockWindow,
} from "./helpers/mock_dom.js";
import {
  detectTouchInput,
  computeThumbstickVector,
  TouchControlsOverlay,
} from "../touch_controls.js";
import { getAdaptivePixelRatio, isMobileViewport } from "../renderer.js";

function createTouchContainerMock() {
  const container = createMockElement("", "touch-controls-overlay", "div");
  const base = createMockElement("", "touch-thumbstick-base", "div");
  base.getBoundingClientRect = () => ({ left: 20, top: 700, width: 100, height: 100 });
  const knob = createMockElement("", "touch-thumbstick-knob", "div");
  const btnInteract = createMockElement("", "btn-touch-interact", "button");
  const btnJump = createMockElement("", "btn-touch-jump", "button");
  const btnXray = createMockElement("", "btn-touch-xray", "button");

  const bySelector = {
    "#touch-thumbstick-base": base,
    "#touch-thumbstick-knob": knob,
    "#btn-touch-interact": btnInteract,
    "#btn-touch-jump": btnJump,
    "#btn-touch-xray": btnXray,
  };

  container.querySelector = (sel) => bySelector[sel] || null;
  return { container, base, knob, btnInteract, btnJump, btnXray };
}

describe("Mobile & Touch Controls", () => {
  beforeEach(() => {
    installMockDocument();
    installMockWindow();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  describe("detectTouchInput", () => {
    it("detects ?touch=1 and respects ?touch=0 override", () => {
      expect(detectTouchInput({ location: { search: "?touch=1" } }, { maxTouchPoints: 0 })).toBe(true);
      expect(
        detectTouchInput(
          { location: { search: "?touch=0" }, ontouchstart: () => {} },
          { maxTouchPoints: 5 }
        )
      ).toBe(false);
    });

    it("detects coarse pointer media query, ontouchstart, and maxTouchPoints", () => {
      expect(
        detectTouchInput(
          {
            location: { search: "" },
            matchMedia: (q) => ({ matches: q === "(pointer: coarse)" }),
          },
          { maxTouchPoints: 0 }
        )
      ).toBe(true);

      expect(
        detectTouchInput({ location: { search: "" }, ontouchstart: null }, { maxTouchPoints: 0 })
      ).toBe(true);

      expect(detectTouchInput({ location: { search: "" } }, { maxTouchPoints: 2 })).toBe(true);

      expect(
        detectTouchInput(
          { location: { search: "" }, matchMedia: () => ({ matches: false }) },
          { maxTouchPoints: 0 }
        )
      ).toBe(false);
    });
  });

  describe("computeThumbstickVector", () => {
    it("returns zero vector inside deadzone and at center", () => {
      expect(computeThumbstickVector(0, 0)).toEqual({
        x: 0,
        y: 0,
        knobX: 0,
        knobY: 0,
        magnitude: 0,
      });

      const small = computeThumbstickVector(2, -2, 44, 0.12);
      expect(small.x).toBe(0);
      expect(small.y).toBe(0);
      expect(small.magnitude).toBe(0);
      expect(small.knobX).toBe(2);
      expect(small.knobY).toBe(-2);
    });

    it("maps upward drag to +y forward and rightward drag to +x", () => {
      const up = computeThumbstickVector(0, -44, 44, 0.12);
      expect(up.x).toBeCloseTo(0, 5);
      expect(up.y).toBeCloseTo(1, 5);
      expect(up.magnitude).toBeCloseTo(1, 5);

      const right = computeThumbstickVector(44, 0, 44, 0.12);
      expect(right.x).toBeCloseTo(1, 5);
      expect(right.y).toBeCloseTo(0, 5);
      expect(right.magnitude).toBeCloseTo(1, 5);
    });

    it("clamps displacement to maxRadius", () => {
      const clamped = computeThumbstickVector(120, -120, 44, 0.12);
      expect(Math.hypot(clamped.knobX, clamped.knobY)).toBeCloseTo(44, 4);
      expect(Math.hypot(clamped.x, clamped.y)).toBeLessThanOrEqual(1.0001);
      expect(clamped.x).toBeGreaterThan(0.6);
      expect(clamped.y).toBeGreaterThan(0.6);
    });
  });

  describe("TouchControlsOverlay", () => {
    it("tracks thumbstick pointer drag, resets on pointerup, and fires action callbacks", () => {
      const { container, base, knob, btnInteract, btnJump, btnXray } = createTouchContainerMock();
      const onInteract = vi.fn();
      const onJumpBoost = vi.fn();
      const onToggleXray = vi.fn();
      const onAction = vi.fn();

      const overlay = new TouchControlsOverlay(container, {
        enabled: true,
        gameMode: "village",
        onInteract,
        onJumpBoost,
        onToggleXray,
        onAction,
      });

      expect(overlay.enabled).toBe(true);
      expect(container.style.display).toBe("flex");
      expect(document.body.dataset.touch).toBe("true");

      // Center of base rect (20, 700, 100, 100) is (70, 750)
      base.dispatchEvent({
        type: "pointerdown",
        pointerId: 1,
        clientX: 70,
        clientY: 706,
        preventDefault() {},
        stopPropagation() {},
      });

      const vec = overlay.getMovementVector();
      expect(vec.x).toBeCloseTo(0, 4);
      expect(vec.y).toBeCloseTo(1, 4);
      expect(knob.style.transform).toContain("-44.0px");

      window.dispatchEvent({ type: "pointerup", pointerId: 1 });
      expect(overlay.getMovementVector()).toEqual({ x: 0, y: 0, jumpBoost: false });

      btnInteract.click();
      expect(onInteract).toHaveBeenCalledTimes(1);

      btnJump.dispatchEvent({ type: "pointerdown", stopPropagation() {} });
      expect(overlay.getMovementVector().jumpBoost).toBe(true);
      expect(onJumpBoost).toHaveBeenCalledWith(true);

      btnJump.dispatchEvent({ type: "pointerup", stopPropagation() {} });
      expect(overlay.getMovementVector().jumpBoost).toBe(false);
      expect(onJumpBoost).toHaveBeenCalledWith(false);

      btnXray.click();
      expect(onToggleXray).toHaveBeenCalledTimes(1);
      expect(onAction).toHaveBeenCalledWith("xray", true);

      overlay.setGameMode("asteroid");
      expect(btnInteract.textContent).toBe("Mine");
      expect(btnJump.textContent).toBe("Boost");

      overlay.destroy();
    });
  });

  describe("Adaptive DPR scaling", () => {
    it("caps DPR at 1.5 on mobile and 2 on desktop", () => {
      expect(getAdaptivePixelRatio(3, true)).toBe(1.5);
      expect(getAdaptivePixelRatio(2, true)).toBe(1.5);
      expect(getAdaptivePixelRatio(1, true)).toBe(1);

      expect(getAdaptivePixelRatio(3, false)).toBe(2);
      expect(getAdaptivePixelRatio(2, false)).toBe(2);
      expect(getAdaptivePixelRatio(1.25, false)).toBe(1.25);

      expect(getAdaptivePixelRatio(undefined, true)).toBe(1);
      expect(getAdaptivePixelRatio(0, false)).toBe(1);
    });

    it("detects mobile viewports by width or coarse pointer", () => {
      expect(isMobileViewport({ innerWidth: 390, matchMedia: () => ({ matches: false }) })).toBe(true);
      expect(isMobileViewport({ innerWidth: 900, matchMedia: () => ({ matches: false }) })).toBe(true);
      expect(isMobileViewport({ innerWidth: 1280, matchMedia: () => ({ matches: true }) })).toBe(true);
      expect(isMobileViewport({ innerWidth: 1280, matchMedia: () => ({ matches: false }) })).toBe(false);
    });
  });
});
