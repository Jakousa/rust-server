import { describe, it, expect, vi } from "vitest";
import { DevToolsController } from "../dev_tools.js";
import { ClientWorldBridge } from "../main.js";

describe("DevToolsController Village RPG Offline Sandbox", () => {
  it("seeds patrolling NPCs (including Blacksmith Ilmari) and simulated Traveler peers", () => {
    const world = new ClientWorldBridge();
    const devTools = new DevToolsController({ world });

    const state = devTools.seedVillageSandbox();
    expect(devTools.sandboxEnabled).toBe(true);
    expect(devTools.villageEntities.size).toBe(5);
    expect(world.entities.size).toBe(5);

    const ilmari = world.entities.get(1000);
    expect(ilmari).toBeDefined();
    expect(ilmari.type).toBe(2);
    expect(ilmari.name).toBe("Blacksmith Ilmari");

    const peer = world.entities.get(2001);
    expect(peer).toBeDefined();
    expect(peer.type).toBe(1);
    expect(peer.name).toBe("Traveler #2001");

    expect(state.inventory.currency).toBe(120);
    expect(state.current_weight).toBeGreaterThan(0);
  });

  it("advances NPC and peer patrol positions and facing yaw on updateVillageSandbox(dt)", () => {
    const world = new ClientWorldBridge();
    const devTools = new DevToolsController({ world });
    devTools.seedVillageSandbox();

    const ilmari = world.entities.get(1000);
    const startX = ilmari.x;
    const startZ = ilmari.z;

    devTools.updateVillageSandbox(1.0);
    expect(ilmari.x).not.toBeCloseTo(startX, 4);
    expect(ilmari.z).not.toBeCloseTo(startZ, 4);
    expect(Number.isFinite(ilmari.yaw)).toBe(true);
  });

  it("supports Blacksmith Ilmari barter, simulated peer inspection, reset, and live auth cleanup", () => {
    const world = new ClientWorldBridge();
    const onToast = vi.fn();
    const devTools = new DevToolsController({ world, onToast });
    devTools.seedVillageSandbox();

    const inspectNpc = devTools.inspectVillageTarget(1000);
    expect(inspectNpc.target_merchant.name).toBe("Blacksmith Ilmari");
    expect(inspectNpc.target_merchant.recipes.length).toBeGreaterThanOrEqual(3);

    const inspectPeer = devTools.inspectVillageTarget(2001);
    expect(inspectPeer.peer_message.sender_name).toBe("Traveler #2001");

    // Forge Steel Pickaxe: requires 2x Iron Ore + 25 Gold
    const barterOk = devTools.executeVillageBarter(1000, 1);
    expect(barterOk.ok).toBe(true);
    expect(barterOk.inventory.currency).toBe(95);
    const pickaxe = barterOk.inventory.slots.find((s) => s && s.item_id === 1010);
    expect(pickaxe).toBeDefined();
    expect(pickaxe.quantity).toBe(1);

    // Exhaust Iron Ore and verify insufficient items fails cleanly
    devTools.executeVillageBarter(1000, 1); // uses remaining 2 Iron Ore
    const barterFail = devTools.executeVillageBarter(1000, 1);
    expect(barterFail.ok).toBe(false);
    expect(onToast).toHaveBeenCalled();

    // Reset restores starter currency & items
    const resetState = devTools.resetVillageSandbox();
    expect(resetState.inventory.currency).toBe(120);
    expect(resetState.inventory.slots.find((s) => s && s.item_id === 1010)).toBeUndefined();

    // Live auth clears village sandbox entities
    devTools.onLiveAuthSucceeded();
    expect(devTools.sandboxEnabled).toBe(false);
    expect(devTools.villageEntities.size).toBe(0);
    expect(world.entities.size).toBe(0);
  });
});
