import { test, expect } from "@playwright/test";

test.use({
  viewport: { width: 390, height: 844 },
  hasTouch: true,
  isMobile: true,
});

function isExpectedOfflineGatewayConsoleError(msg) {
  const text = msg.text() || "";
  const locUrl = msg.location()?.url || "";
  const combined = `${locUrl} ${text}`;
  return (
    /:(4433|4434|8443|8444|9091|9092)\b/.test(combined) ||
    /\/(village|asteroid)\/ws\b/.test(combined) ||
    /ERR_QUIC_PROTOCOL_ERROR|All transport connection attempts failed/i.test(text)
  );
}

async function assertMobileViewportBounds(page, selectors) {
  const metrics = await page.evaluate((sels) => {
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const docEl = document.documentElement;
    const clipped = [];

    for (const sel of sels) {
      const el = document.querySelector(sel);
      if (!el) continue;
      const style = window.getComputedStyle(el);
      const r = el.getBoundingClientRect();
      if (
        style.display === "none" ||
        style.visibility === "hidden" ||
        r.width <= 0 ||
        r.height <= 0
      ) {
        continue;
      }
      if (r.left < -0.5 || r.top < -0.5 || r.right > vw + 0.5 || r.bottom > vh + 0.5) {
        clipped.push({
          selector: sel,
          left: r.left,
          top: r.top,
          right: r.right,
          bottom: r.bottom,
          vw,
          vh,
        });
      }
    }

    return {
      vw,
      vh,
      scrollWidth: docEl.scrollWidth,
      scrollHeight: docEl.scrollHeight,
      clipped,
    };
  }, selectors);

  expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.vw);
  expect(metrics.scrollHeight).toBeLessThanOrEqual(metrics.vh);
  expect(metrics.clipped).toEqual([]);
}

test.describe("Mobile & Touch Responsive E2E (390x844)", () => {
  test("renders mobile layout without overflow/clipping and responds to virtual touch controls", async ({
    page,
  }) => {
    const pageErrors = [];
    const unexpectedConsoleErrors = [];

    page.on("pageerror", (err) => pageErrors.push(err.message));
    page.on("console", (msg) => {
      if (msg.type() === "error" && !isExpectedOfflineGatewayConsoleError(msg)) {
        unexpectedConsoleErrors.push(msg.text());
      }
    });

    await page.goto("/?touch=1", { waitUntil: "domcontentloaded" });

    // 1. Welcome modal fits within 390x844 with zero horizontal overflow
    const welcomeModal = page.locator("#welcome-modal");
    await expect(welcomeModal).toBeVisible();
    await assertMobileViewportBounds(page, ["#welcome-modal .welcome-window"]);

    // 2. Launch Offline Sandbox
    await page.locator("#btn-welcome-play-sandbox").click();
    await expect(welcomeModal).toBeHidden();

    // 3. Verify mobile HUD layout has zero horizontal overflow and no clipped panels
    const mobileHudSelectors = [
      "#game-mode-switcher",
      "#btn-toggle-xray",
      "#btn-toggle-freecam",
      "#village-walkthrough-panel",
      "#village-hud .inventory-panel",
      "#village-chat-panel",
      "#touch-controls-overlay",
      "#touch-thumbstick-base",
      "#btn-touch-interact",
      "#btn-touch-jump",
      "#btn-touch-xray",
    ];
    await assertMobileViewportBounds(page, mobileHudSelectors);

    // Walkthrough starts collapsed on mobile to preserve canvas space
    await expect(page.locator("#walkthrough-body")).toBeHidden();

    // 4. Verify virtual touch controls are rendered
    const touchOverlay = page.locator("#touch-controls-overlay");
    await expect(touchOverlay).toBeVisible();
    const thumbstickBase = page.locator("#touch-thumbstick-base");
    const thumbstickKnob = page.locator("#touch-thumbstick-knob");
    await expect(thumbstickBase).toBeVisible();
    await expect(page.locator("#btn-touch-interact")).toHaveText("Interact");
    await expect(page.locator("#btn-touch-jump")).toHaveText("Jump");
    await expect(page.locator("#btn-touch-xray")).toHaveText("X-Ray");

    // 5. Drag virtual thumbstick upward via pointer events and verify movement
    const box = await thumbstickBase.boundingBox();
    expect(box).not.toBeNull();
    const cx = box.x + box.width / 2;
    const cy = box.y + box.height / 2;

    await page.evaluate(
      ({ startX, startY, endX, endY }) => {
        const target = document.getElementById("touch-thumbstick-base");
        target.dispatchEvent(
          new PointerEvent("pointerdown", {
            bubbles: true,
            pointerId: 11,
            clientX: startX,
            clientY: startY,
          })
        );
        window.dispatchEvent(
          new PointerEvent("pointermove", {
            bubbles: true,
            pointerId: 11,
            clientX: endX,
            clientY: endY,
          })
        );
      },
      { startX: cx, startY: cy, endX: cx, endY: cy - 38 }
    );

    const knobTransform = await thumbstickKnob.evaluate((el) => el.style.transform);
    expect(knobTransform).toContain("translate(");
    expect(knobTransform).not.toBe("translate(0px, 0px)");

    // Let animation frames process movement so walkthrough step 1 completes
    await expect(page.locator("#walkthrough-step-move")).toHaveClass(/done/, { timeout: 5000 });

    await page.evaluate(() => {
      window.dispatchEvent(
        new PointerEvent("pointerup", {
          bubbles: true,
          pointerId: 11,
        })
      );
    });
    const resetTransform = await thumbstickKnob.evaluate((el) => el.style.transform);
    expect(resetTransform).toBe("translate(0px, 0px)");

    // 6. Tap X-Ray touch button and verify X-Ray drawer opens cleanly without overflow/clipping
    await page.locator("#btn-touch-xray").click();
    await expect(page.locator("body")).toHaveAttribute("data-xray", "true");
    await expect(page.locator("#xray-drawer")).toBeVisible();
    await assertMobileViewportBounds(page, [
      "#game-mode-switcher",
      "#xray-drawer",
      "#touch-controls-overlay",
    ]);

    await page.locator("#btn-touch-xray").click();
    await expect(page.locator("body")).toHaveAttribute("data-xray", "false");

    // 7. Switch to Asteroid mode and verify touch labels + mobile layout bounds
    await page.locator("#btn-mode-asteroid").click();
    await expect(page.locator("body")).toHaveAttribute("data-game-mode", "asteroid");
    await expect(page.locator("#btn-touch-interact")).toHaveText("Mine");
    await expect(page.locator("#btn-touch-jump")).toHaveText("Boost");
    await assertMobileViewportBounds(page, [
      "#game-mode-switcher",
      "#asteroid-hud .ship-status-panel",
      "#asteroid-hud .cargo-vault-panel",
      "#touch-controls-overlay",
    ]);

    expect(pageErrors).toEqual([]);
    expect(unexpectedConsoleErrors).toEqual([]);
  });
});
