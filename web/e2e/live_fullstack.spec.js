import { test, expect } from "@playwright/test";

const LIVE_ENABLED =
  process.env.E2E_LIVE_STACK === "1" && Boolean(process.env.E2E_BASE_URL);

const OPCODE_INTERACTION = 0x0003;
const VILLAGE_MODULE_ID = 0x0002;
const INTERACTION_TYPE_TRADE = 4;
const SUB_OPCODE_INSPECT = 1;
const SUB_OPCODE_PLAYER_TRADE_START = 3;

async function sendVillageInteractionFrame(
  page,
  { sourceGuid, targetGuid = 0, subOpcode, body = {} }
) {
  await page.evaluate(
    async ({
      sourceGuid,
      targetGuid,
      opcodeInteraction,
      moduleId,
      subOpcode,
      interactionType,
      bodyJson,
    }) => {
      const actionId = ((moduleId << 16) | (subOpcode & 0xffff)) >>> 0;
      const payload = new TextEncoder().encode(bodyJson);
      const totalPayloadSize = 25 + payload.byteLength;
      const frame = new Uint8Array(8 + totalPayloadSize);
      const view = new DataView(frame.buffer);
      frame[0] = 0x4d;
      frame[1] = 0x4d;
      view.setUint16(2, opcodeInteraction, true);
      view.setUint32(4, totalPayloadSize, true);
      view.setBigUint64(8, BigInt(sourceGuid), true);
      view.setBigUint64(16, BigInt(targetGuid), true);
      frame[24] = interactionType;
      view.setUint32(25, actionId, true);
      view.setUint32(29, payload.byteLength, true);
      frame.set(payload, 33);

      const ws = window.__liveWs;
      if (ws && ws.readyState === WebSocket.OPEN) {
        ws.send(frame);
        return;
      }
      const wt = window.__liveWt;
      if (wt) {
        const bi = await wt.createBidirectionalStream();
        const writer = bi.writable.getWriter();
        await writer.write(frame);
        await writer.close();
        return;
      }
      throw new Error("Neither live WebSocket nor WebTransport is active on page");
    },
    {
      sourceGuid,
      targetGuid,
      opcodeInteraction: OPCODE_INTERACTION,
      moduleId: VILLAGE_MODULE_ID,
      subOpcode,
      interactionType: INTERACTION_TYPE_TRADE,
      bodyJson: JSON.stringify(body),
    }
  );
}

function isExpectedWebTransportFallbackError(msg) {
  const text = msg.text() || "";
  const locUrl = msg.location()?.url || "";
  const combined = `${locUrl} ${text}`;
  return (
    /:(4433|4434)\b/.test(combined) &&
    /ERR_TUNNEL_CONNECTION_FAILED|ERR_QUIC_PROTOCOL_ERROR|WebTransport/i.test(
      combined
    )
  );
}

function attachErrorCollectors(page) {
  const pageErrors = [];
  const unexpectedConsoleErrors = [];
  let resolveAuthGuid = null;
  const authGuidPromise = new Promise((resolve) => {
    resolveAuthGuid = resolve;
  });

  page.on("pageerror", (err) => pageErrors.push(err.message));
  page.on("console", (msg) => {
    const text = msg.text() || "";
    const authMatch = text.match(/Authenticated as Player Guid (\d+)/);
    if (authMatch && resolveAuthGuid) {
      resolveAuthGuid(authMatch[1]);
      resolveAuthGuid = null;
    }
    if (msg.type() === "error" && !isExpectedWebTransportFallbackError(msg)) {
      const entry = `${text}${
        msg.location()?.url ? ` (${msg.location().url})` : ""
      }`;
      unexpectedConsoleErrors.push(entry);
    }
  });

  return { pageErrors, unexpectedConsoleErrors, authGuidPromise };
}

async function installLiveTransportSpy(page) {
  await page.addInitScript(() => {
    const NativeWebSocket = window.WebSocket;
    window.WebSocket = class LiveSpyWebSocket extends NativeWebSocket {
      constructor(url, protocols) {
        super(url, protocols);
        window.__liveWs = this;
      }
    };

    if (typeof window.WebTransport === "function") {
      const NativeWebTransport = window.WebTransport;
      window.WebTransport = class LiveSpyWebTransport extends NativeWebTransport {
        constructor(url, options) {
          super(url, options);
          window.__liveWt = this;
        }
      };
    }
  });
}

async function connectVillageTab(page, token) {
  await installLiveTransportSpy(page);
  const baseUrl = (
    process.env.E2E_BASE_URL || "http://127.0.0.1:4173"
  ).replace(/\/$/, "");
  await page.goto(`${baseUrl}/village?gateway=ws://127.0.0.1:8443&token=${encodeURIComponent(token)}`, {
    waitUntil: "domcontentloaded",
  });
  await page.click("#btn-welcome-join-live");
  await expect(page.locator("#welcome-modal")).toBeHidden();
  await expect(page.locator("#status-text")).toHaveText("Connected", {
    timeout: 15_000,
  });
  await expect(page.locator("#transport-badge")).toHaveText(
    /^(HTTP\/3|WebSocket|WSS)$/,
    {
      timeout: 10_000,
    }
  );
  await expect(page.locator("#val-gold")).toHaveText("50", {
    timeout: 10_000,
  });
}

function parsePosText(text) {
  const match = text.match(
    /X:\s*(-?\d+(?:\.\d+)?),\s*Y:\s*(-?\d+(?:\.\d+)?),\s*Z:\s*(-?\d+(?:\.\d+)?)/
  );
  if (!match) return null;
  return {
    x: Number(match[1]),
    y: Number(match[2]),
    z: Number(match[3]),
  };
}

test.describe("Live Full-Stack E2E (Director + Village Node + Gateway + Web)", () => {
  test.setTimeout(180_000);
  test.skip(
    !LIVE_ENABLED,
    "Live full-stack E2E is skipped unless E2E_LIVE_STACK=1 and E2E_BASE_URL are set"
  );

  test("authenticates over real WebSocket, moves to Blacksmith Ilmari, and completes authoritative NPC barter", async ({
    browser,
  }) => {
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
    });
    const page = await context.newPage();
    const { pageErrors, unexpectedConsoleErrors } = attachErrorCollectors(page);

    try {
      await connectVillageTab(page, `e2e-barter-${Date.now()}`);

      const initialPosText = await page.locator("#val-pos").textContent();
      const initialPos = parsePosText(initialPosText || "");
      expect(initialPos).not.toBeNull();

      // Verify real movement updates authoritative/client position
      await page.keyboard.down("s");
      for (let i = 0; i < 10; i++) {
        await page.waitForTimeout(150);
        const cur = parsePosText(
          (await page.locator("#val-pos").textContent()) || ""
        );
        if (cur && cur.z < initialPos.z - 0.5) break;
      }
      await page.keyboard.up("s");

      const movedPosText = await page.locator("#val-pos").textContent();
      const movedPos = parsePosText(movedPosText || "");
      expect(movedPos).not.toBeNull();
      expect(movedPos.z).toBeLessThan(initialPos.z - 0.5);

      // Closed-loop waypoint walk around the Village Well (0,0) toward Blacksmith Ilmari at (-9.0, 0.0, -6.0)
      const ilmariPos = { x: -9.0, z: -6.0 };
      const waypoints = [
        { x: -6.0, z: 1.0, tol: 2.5 },
        { x: -8.0, z: -4.5, tol: 1.8 },
      ];
      let waypointIdx = 0;
      let foundIlmari = false;
      const isCloseToIlmari = (pos) =>
        Boolean(pos) && Math.hypot(ilmariPos.x - pos.x, ilmariPos.z - pos.z) <= 4.2;
      for (let step = 0; step < 30; step++) {
        const curBefore = parsePosText(
          (await page.locator("#val-pos").textContent()) || ""
        );
        const visible = await page.locator("#target-panel").isVisible();
        if (visible && isCloseToIlmari(curBefore)) {
          const name = (await page.locator("#target-name").textContent()) || "";
          if (name.includes("Blacksmith Ilmari")) {
            foundIlmari = true;
            break;
          }
        }

        const p1 = curBefore;
        if (p1 && waypointIdx < waypoints.length - 1) {
          const wp = waypoints[waypointIdx];
          if (Math.hypot(wp.x - p1.x, wp.z - p1.z) <= wp.tol) {
            waypointIdx += 1;
          }
        }
        const target = waypoints[waypointIdx];

        // Probe heading by holding W until we move noticeably (handles low-FPS SwiftShader)
        await page.keyboard.down("w");
        let p2 = p1;
        for (let i = 0; i < 8; i++) {
          await page.waitForTimeout(200);
          p2 = parsePosText((await page.locator("#val-pos").textContent()) || "");
          if (p1 && p2 && Math.hypot(p2.x - p1.x, p2.z - p1.z) >= 0.4) break;
        }
        await page.keyboard.up("w");

        if (p1 && p2) {
          const hx = p2.x - p1.x;
          const hz = p2.z - p1.z;
          const tx = target.x - p2.x;
          const tz = target.z - p2.z;
          const dist = Math.hypot(tx, tz);
          if (Math.hypot(hx, hz) > 0.05 && dist > target.tol) {
            const angleDiff = Math.atan2(hx * tz - hz * tx, hx * tx + hz * tz);
            if (Math.abs(angleDiff) > 0.3) {
              const turnKey = angleDiff > 0 ? "d" : "a";
              const turnMs = Math.min(
                1400,
                Math.max(180, Math.round((Math.abs(angleDiff) / 2.0) * 1000))
              );
              await page.keyboard.down(turnKey);
              await page.waitForTimeout(turnMs);
              await page.keyboard.up(turnKey);
            } else {
              // Aligned with waypoint: stride smoothly toward it while checking for Ilmari
              const strideMaxMs = Math.min(5000, Math.max(800, Math.round((dist / 1.5) * 1000)));
              const strideSteps = Math.max(1, Math.ceil(strideMaxMs / 250));
              await page.keyboard.down("w");
              for (let s = 0; s < strideSteps; s++) {
                await page.waitForTimeout(250);
                const cur = parsePosText((await page.locator("#val-pos").textContent()) || "");
                if (isCloseToIlmari(cur) && (await page.locator("#target-panel").isVisible())) {
                  const name = (await page.locator("#target-name").textContent()) || "";
                  if (name.includes("Blacksmith Ilmari")) {
                    foundIlmari = true;
                    break;
                  }
                }
                if (cur && Math.hypot(target.x - cur.x, target.z - cur.z) <= target.tol) {
                  break;
                }
              }
              await page.keyboard.up("w");
              if (foundIlmari) break;
            }
          }
        }
      }

      // Allow the 20Hz simulation node to ingest the latest PlayerMovement packet
      await page.waitForTimeout(300);

      expect(foundIlmari).toBe(true);
      await expect(page.locator("#target-name")).toHaveText(
        "Blacksmith Ilmari"
      );

      // Open NPC Barter modal via real server Inspect interaction
      await page.click("#btn-interact");
      await expect(page.locator("#npc-barter-modal")).toBeVisible({
        timeout: 10_000,
      });

      // Recipe 2: Sell 1 Iron Ore -> +15 Gold (50 -> 65)
      await page.click('.barter-action-btn[data-recipe-id="2"]');
      await expect(page.locator("#val-gold")).toHaveText("65", {
        timeout: 10_000,
      });

      await page.click("#btn-close-barter");
      await expect(page.locator("#npc-barter-modal")).toBeHidden();

      expect(pageErrors).toEqual([]);
      expect(unexpectedConsoleErrors).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test("executes real two-tab authoritative player-to-player trade over live gateway", async ({
    browser,
  }) => {
    const suffix = Date.now();
    const ctx1 = await browser.newContext({
      viewport: { width: 1280, height: 800 },
    });
    const ctx2 = await browser.newContext({
      viewport: { width: 1280, height: 800 },
    });
    const page1 = await ctx1.newPage();
    const page2 = await ctx2.newPage();

    const errors1 = attachErrorCollectors(page1);
    const errors2 = attachErrorCollectors(page2);

    try {
      await Promise.all([
        connectVillageTab(page1, `e2e-trader-a-${suffix}`),
        connectVillageTab(page2, `e2e-trader-b-${suffix}`),
      ]);

      const guid1 = await errors1.authGuidPromise;
      const guid2 = await errors2.authGuidPromise;
      expect(guid1).toBeTruthy();
      expect(guid2).toBeTruthy();
      expect(guid1).not.toBe(guid2);

      // Initiate PlayerTradeStart (module 0x0002, sub-opcode 3) from Tab 1 -> Tab 2
      await sendVillageInteractionFrame(page1, {
        sourceGuid: guid1,
        targetGuid: guid2,
        subOpcode: SUB_OPCODE_PLAYER_TRADE_START,
        body: { target_guid: Number(guid2) },
      });

      // Tab 1 receives active_trade immediately; Tab 2 refreshes via Inspect
      await expect(page1.locator("#player-trade-modal")).toBeVisible({
        timeout: 10_000,
      });
      await sendVillageInteractionFrame(page2, {
        sourceGuid: guid2,
        subOpcode: SUB_OPCODE_INSPECT,
      });
      await expect(page2.locator("#player-trade-modal")).toBeVisible({
        timeout: 10_000,
      });

      // Tab 1 offers first item + 10 gold
      await page1.locator("#trade-my-items .trade-item-toggle").first().click();
      await page1.fill("#trade-offer-gold", "10");
      await page1.click("#btn-trade-offer");

      // Tab 2 refreshes via Inspect and sees Tab 1's offer update
      await sendVillageInteractionFrame(page2, {
        sourceGuid: guid2,
        subOpcode: SUB_OPCODE_INSPECT,
      });
      await expect(page2.locator("#trade-partner-gold")).toHaveText("10", {
        timeout: 10_000,
      });

      // Tab 2 offers 5 gold and Tab 1 verifies receipt before locking
      await page2.fill("#trade-offer-gold", "5");
      await page2.click("#btn-trade-offer");
      await sendVillageInteractionFrame(page1, {
        sourceGuid: guid1,
        subOpcode: SUB_OPCODE_INSPECT,
      });
      await expect(page1.locator("#trade-partner-gold")).toHaveText("5", {
        timeout: 10_000,
      });

      // Phase 1: Both tabs lock their offers (1st sub-opcode 5 click)
      await page1.click("#btn-trade-accept");
      await expect(page1.locator("#trade-my-lock-badge")).toHaveText("Locked", {
        timeout: 10_000,
      });
      await page2.click("#btn-trade-accept");
      await expect(page2.locator("#trade-my-lock-badge")).toHaveText("Locked", {
        timeout: 10_000,
      });

      // Phase 2: Both tabs accept once locked (2nd sub-opcode 5 click -> atomic swap)
      await page1.click("#btn-trade-accept");
      await expect(page1.locator("#trade-my-lock-badge")).toHaveText("Accepted", {
        timeout: 10_000,
      });
      await page2.click("#btn-trade-accept");

      await expect(page2.locator("#player-trade-modal")).toBeHidden({
        timeout: 10_000,
      });
      // Tab 1 refreshes via Inspect to observe settled inventory & closed session
      await sendVillageInteractionFrame(page1, {
        sourceGuid: guid1,
        subOpcode: SUB_OPCODE_INSPECT,
      });
      await expect(page1.locator("#player-trade-modal")).toBeHidden({
        timeout: 10_000,
      });

      // Authoritative gold settlement: Tab 1 (50 - 10 + 5 = 45), Tab 2 (50 - 5 + 10 = 55)
      await expect(page1.locator("#val-gold")).toHaveText("45", {
        timeout: 10_000,
      });
      await expect(page2.locator("#val-gold")).toHaveText("55", {
        timeout: 10_000,
      });

      expect(errors1.pageErrors).toEqual([]);
      expect(errors1.unexpectedConsoleErrors).toEqual([]);
      expect(errors2.pageErrors).toEqual([]);
      expect(errors2.unexpectedConsoleErrors).toEqual([]);
    } finally {
      await ctx1.close();
      await ctx2.close();
    }
  });
});
