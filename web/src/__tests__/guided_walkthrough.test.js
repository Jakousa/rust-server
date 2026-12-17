import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import {
  createMockElement,
  installMockDocument,
  installMockWindow,
} from "./helpers/mock_dom.js";
import { FreeCamController, PlayerControls } from "../controls.js";
import { UIController } from "../ui.js";
import {
  resolveGameMode,
  buildSecondTabUrl,
  buildShareableSessionUrl,
} from "../main.js";

describe("Guided Walkthrough, Multi-Tab URLs, and Free-Cam", () => {
  beforeEach(() => {
    installMockDocument();
    installMockWindow();
    for (const id of [
      "walkthrough-step-move",
      "walkthrough-step-barter",
      "walkthrough-step-trade",
    ]) {
      const stepEl = document.getElementById(id);
      stepEl.appendChild(createMockElement("", "walkthrough-check", "span"));
    }
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("resolveGameMode supports ?mode=village&tab=2 and ?mode=asteroid", () => {
    expect(resolveGameMode("?mode=village&tab=2", "", "/")).toBe("village");
    expect(resolveGameMode("?mode=asteroid&tab=2", "", "/")).toBe("asteroid");
    expect(resolveGameMode("?game=asteroid&mode=village", "", "/")).toBe("asteroid");
  });

  it("buildSecondTabUrl creates ?mode=village&tab=2 without leaking token", () => {
    const loc = {
      href: "https://demo.example.com/village?token=secret-tab-1&game=village",
    };
    const urlStr = buildSecondTabUrl("village", loc, "https://gw.example.com:4433");
    const parsed = new URL(urlStr);
    expect(parsed.searchParams.get("mode")).toBe("village");
    expect(parsed.searchParams.get("tab")).toBe("2");
    expect(parsed.searchParams.get("gateway")).toBe("https://gw.example.com:4433");
    expect(parsed.searchParams.has("token")).toBe(false);
    expect(parsed.searchParams.has("game")).toBe(false);
  });

  it("buildShareableSessionUrl preserves mode and gateway parameters", () => {
    const loc = {
      href: "https://demo.example.com/?tab=2&token=abc",
    };
    const urlStr = buildShareableSessionUrl(
      "asteroid",
      "https://gw.example.com:4434",
      loc
    );
    const parsed = new URL(urlStr);
    expect(parsed.searchParams.get("mode")).toBe("asteroid");
    expect(parsed.searchParams.get("gateway")).toBe("https://gw.example.com:4434");
    expect(parsed.searchParams.has("tab")).toBe(false);
    expect(parsed.searchParams.has("token")).toBe(false);
  });

  it("UIController manages collapsible 3-step Village walkthrough and action buttons", () => {
    const ui = new UIController();
    const onOpenSecondTab = vi.fn();
    const onCopySessionLink = vi.fn();
    const onToggleFreeCam = vi.fn();

    ui.initEvents({
      onOpenSecondTab,
      onCopySessionLink,
      onToggleFreeCam,
    });

    expect(ui.walkthroughProgress.textContent).toBe("0/3");
    expect(ui.walkthroughStepMove.classList.contains("active")).toBe(true);
    expect(ui.walkthroughStepBarter.classList.contains("done")).toBe(false);

    // Step 1 -> Step 2 -> Step 3 auto-check progression
    ui.setWalkthroughStep("move", true);
    expect(ui.walkthroughProgress.textContent).toBe("1/3");
    expect(ui.walkthroughStepMove.classList.contains("done")).toBe(true);
    expect(ui.walkthroughStepBarter.classList.contains("active")).toBe(true);

    ui.setWalkthroughStep("barter", true);
    expect(ui.walkthroughProgress.textContent).toBe("2/3");
    expect(ui.walkthroughStepBarter.classList.contains("done")).toBe(true);
    expect(ui.walkthroughStepTrade.classList.contains("active")).toBe(true);

    ui.setWalkthroughStep("trade", true);
    expect(ui.walkthroughProgress.textContent).toBe("3/3");
    expect(ui.walkthroughStepTrade.classList.contains("done")).toBe(true);

    // Collapse & expand walkthrough
    ui.btnToggleWalkthrough.dispatchEvent({ type: "click" });
    expect(ui.walkthroughBody.style.display).toBe("none");
    expect(ui.btnToggleWalkthrough.getAttribute("aria-expanded")).toBe("false");

    ui.btnToggleWalkthrough.dispatchEvent({ type: "click" });
    expect(ui.walkthroughBody.style.display).toBe("flex");
    expect(ui.btnToggleWalkthrough.getAttribute("aria-expanded")).toBe("true");

    // 2nd tab & copy link buttons
    ui.btnOpenSecondTab.dispatchEvent({ type: "click" });
    expect(onOpenSecondTab).toHaveBeenCalledTimes(1);

    ui.btnCopySessionLink.dispatchEvent({ type: "click" });
    expect(onCopySessionLink).toHaveBeenCalledTimes(1);

    // Free-Cam button & [F] key shortcut (ignored inside INPUT)
    ui.btnToggleFreecam.dispatchEvent({ type: "click" });
    expect(onToggleFreeCam).toHaveBeenCalledTimes(1);

    window.dispatchEvent({
      type: "keydown",
      key: "f",
      altKey: false,
      ctrlKey: false,
      metaKey: false,
      repeat: false,
      target: { tagName: "BODY" },
      preventDefault: vi.fn(),
    });
    expect(onToggleFreeCam).toHaveBeenCalledTimes(2);

    window.dispatchEvent({
      type: "keydown",
      key: "f",
      altKey: false,
      ctrlKey: false,
      metaKey: false,
      repeat: false,
      target: { tagName: "INPUT" },
      preventDefault: vi.fn(),
    });
    expect(onToggleFreeCam).toHaveBeenCalledTimes(2);

    ui.setFreeCamActive(true);
    expect(ui.btnToggleFreecam.classList.contains("active")).toBe(true);
    expect(ui.btnToggleFreecam.getAttribute("aria-pressed")).toBe("true");
    expect(ui.freecamPillLabel.textContent).toBe("Free-Cam: ON");
  });

  it("FreeCamController moves camera freely without altering PlayerControls position", () => {
    const player = new PlayerControls();
    const freeCam = new FreeCamController();
    const startPlayerPos = { ...player.position };

    freeCam.activate(player.position, { x: 0, y: 12, z: 22 });
    expect(freeCam.enabled).toBe(true);

    const startCamPos = { ...freeCam.position };
    freeCam.setKeyState({ key: "w", target: { tagName: "BODY" } }, true);
    freeCam.setKeyState({ code: "Space", key: " ", target: { tagName: "BODY" } }, true);
    freeCam.update(0.5);

    expect(freeCam.position.z).not.toBeCloseTo(startCamPos.z, 3);
    expect(freeCam.position.y).toBeGreaterThan(startCamPos.y);
    expect(player.position).toEqual(startPlayerPos);

    freeCam.applyMouseDrag(100, -50);
    expect(freeCam.yaw).not.toBe(0);

    const mockCam = {
      position: { x: 0, y: 0, z: 0, set(x, y, z) { this.x = x; this.y = y; this.z = z; } },
      lookAt: vi.fn(),
    };
    freeCam.applyToCamera(mockCam);
    expect(mockCam.position.x).toBeCloseTo(freeCam.position.x, 5);
    expect(mockCam.lookAt).toHaveBeenCalledTimes(1);

    freeCam.deactivate();
    expect(freeCam.enabled).toBe(false);
  });
});
