/**
 * HUD Telemetry & User Interface Controller.
 */
export class UIController {
  constructor() {
    this.statusDot = document.getElementById("status-dot");
    this.statusText = document.getElementById("status-text");
    this.transportBadge = document.getElementById("transport-badge");
    this.hudToast = document.getElementById("hud-toast");
    this._toastTimer = null;
    this._lastTransportMode = null;
    this.gatewayUrlInput = document.getElementById("gateway-url");
    this.certHashInput = document.getElementById("cert-hash");
    this.btnConnect = document.getElementById("btn-connect");
    this.btnDisconnect = document.getElementById("btn-disconnect");
    this.connectionError = document.getElementById("connection-error");

    this.valPing = document.getElementById("val-ping");
    this.valTick = document.getElementById("val-tick");
    this.valBaseline = document.getElementById("val-baseline");
    this.valEntities = document.getElementById("val-entities");
    this.valPackets = document.getElementById("val-packets");
    this.valBandwidth = document.getElementById("val-bandwidth");
    this.valPos = document.getElementById("val-pos");
    this.fpsCounter = document.getElementById("fps-counter");

    this.togglePartitions = document.getElementById("toggle-partitions");
    this.toggleAoi = document.getElementById("toggle-aoi");
    this.toggleWireframe = document.getElementById("toggle-wireframe");

    // Showcase Mode & Engine X-Ray [Tab] Drawer
    this.btnToggleXray = document.getElementById("btn-toggle-xray");
    this.xrayDrawer = document.getElementById("xray-drawer");
    this.xrayProtocolBadge = document.getElementById("xray-protocol-badge");
    this.valNodeId = document.getElementById("val-node-id");
    this.xrayMigrationIndicator = document.getElementById("xray-migration-indicator");
    this.xrayDeltaSavings = document.getElementById("xray-delta-savings");
    this.xrayDeltaBar = document.getElementById("xray-delta-bar");
    this.isXrayOpen = false;
    this._sandboxActive = false;
    this._lastConnectionState = "disconnected";
    this._migrationTimer = null;
    this._onToggleXrayCallback = null;
    this._onTabKey = null;

    // Spectator / Free-Cam [F] Toggle
    this.btnToggleFreecam = document.getElementById("btn-toggle-freecam");
    this.freecamPillLabel = document.getElementById("freecam-pill-label");
    this.isFreeCamActive = false;
    this._onToggleFreeCamCallback = null;
    this._onFreeCamKey = null;

    // Village Guided Walkthrough & Multi-Tab Actions
    this.villageWalkthroughPanel = document.getElementById("village-walkthrough-panel");
    this.walkthroughProgress = document.getElementById("walkthrough-progress");
    this.btnToggleWalkthrough = document.getElementById("btn-toggle-walkthrough");
    this.walkthroughBody = document.getElementById("walkthrough-body");
    this.walkthroughStepMove = document.getElementById("walkthrough-step-move");
    this.walkthroughStepBarter = document.getElementById("walkthrough-step-barter");
    this.walkthroughStepTrade = document.getElementById("walkthrough-step-trade");
    this.btnOpenSecondTab = document.getElementById("btn-open-second-tab");
    this.btnCopySessionLink = document.getElementById("btn-copy-session-link");
    this._walkthroughCollapsed = false;
    this._walkthroughSteps = { move: false, barter: false, trade: false };

    // Game Mode Switcher & Controls Hint
    this.gameMode = "village";
    this.btnModeVillage = document.getElementById("btn-mode-village");
    this.btnModeAsteroid = document.getElementById("btn-mode-asteroid");
    this.villageHud = document.getElementById("village-hud");
    this.asteroidHud = document.getElementById("asteroid-hud");
    this.controlsHintTitle = document.getElementById("controls-hint-title");
    this.controlsHintGrid = document.getElementById("controls-hint-grid");
    this.controlsHintSubtext = document.getElementById("controls-hint-subtext");

    // Village HUD & Modals
    this.valGold = document.getElementById("val-gold");
    this.valWeight = document.getElementById("val-weight");
    this.inventoryGrid = document.getElementById("inventory-grid");
    this.villageChatPanel = document.getElementById("village-chat-panel");
    this.villageChatMessages = document.getElementById("village-chat-messages");
    this.villageChatForm = document.getElementById("village-chat-form");
    this.villageChatInput = document.getElementById("village-chat-input");
    this.btnVillageChatSend = document.getElementById("btn-village-chat-send");

    // Asteroid Miners HUD
    this.asteroidSafeZoneBadge = document.getElementById("asteroid-safe-zone-badge");
    this.asteroidHullText = document.getElementById("asteroid-hull-text");
    this.asteroidHullBar = document.getElementById("asteroid-hull-bar");
    this.asteroidShininessText = document.getElementById("asteroid-shininess-text");
    this.asteroidShininessBar = document.getElementById("asteroid-shininess-bar");
    this.asteroidKdStats = document.getElementById("asteroid-kd-stats");
    this.asteroidNavSummary = document.getElementById("asteroid-nav-summary");
    this.missionStepApproach = document.getElementById("mission-step-approach");
    this.missionStepMine = document.getElementById("mission-step-mine");
    this.missionStepBank = document.getElementById("mission-step-bank");
    this.asteroidAimTarget = document.getElementById("asteroid-aim-target");
    this.btnFlyAsteroid = document.getElementById("btn-fly-asteroid");
    this.btnFlyStation = document.getElementById("btn-fly-station");
    this.btnBrakeShip = document.getElementById("btn-brake-ship");
    this.btnMineAsteroid = document.getElementById("btn-mine-asteroid");
    this.btnBankLoot = document.getElementById("btn-bank-loot");
    this.btnToggleDevtools = document.getElementById("btn-toggle-devtools");
    this.devtoolsDrawer = document.getElementById("devtools-drawer");
    this.btnCloseDevtools = document.getElementById("btn-close-devtools");
    this.devtoolsStats = document.getElementById("devtools-stats");
    this.asteroidUnbankedValue = document.getElementById("asteroid-unbanked-value");
    this.asteroidCargoWeight = document.getElementById("asteroid-cargo-weight");
    this.asteroidCargoGrid = document.getElementById("asteroid-cargo-grid");
    this.asteroidVaultCredits = document.getElementById("asteroid-vault-credits");
    this.asteroidVaultItems = document.getElementById("asteroid-vault-items");
    this.asteroidTargetPanel = document.getElementById("asteroid-target-panel");
    this.asteroidTargetName = document.getElementById("asteroid-target-name");
    this.asteroidTargetShininess = document.getElementById("asteroid-target-shininess");
    this.asteroidTargetDistance = document.getElementById("asteroid-target-distance");
    this.asteroidTargetHull = document.getElementById("asteroid-target-hull");
    this.btnFireLaser = document.getElementById("btn-fire-laser");
    this.btnTradePilot = document.getElementById("btn-trade-pilot");

    this.targetPanel = document.getElementById("target-panel");
    this.targetName = document.getElementById("target-name");
    this.targetType = document.getElementById("target-type");
    this.targetDistance = document.getElementById("target-distance");
    this.btnInteract = document.getElementById("btn-interact");

    this.npcBarterModal = document.getElementById("npc-barter-modal");
    this.npcAvatar = document.getElementById("npc-avatar");
    this.npcName = document.getElementById("npc-name");
    this.npcRole = document.getElementById("npc-role");
    this.npcGreeting = document.getElementById("npc-greeting");
    this.barterRecipesList = document.getElementById("barter-recipes-list");
    this.btnCloseBarter = document.getElementById("btn-close-barter");

    this.playerTradeModal = document.getElementById("player-trade-modal");
    this.tradeSessionId = document.getElementById("trade-session-id");
    this.tradeMyCol = document.getElementById("trade-my-col");
    this.tradePartnerCol = document.getElementById("trade-partner-col");
    this.tradeMyLockBadge = document.getElementById("trade-my-lock-badge");
    this.tradePartnerLockBadge = document.getElementById("trade-partner-lock-badge");
    this.tradeOfferCurrencyLabel = document.getElementById("trade-offer-currency-label");
    this.tradeOfferCurrencyIcon = document.getElementById("trade-offer-currency-icon");
    this.tradePartnerCurrencyLabel = document.getElementById("trade-partner-currency-label");
    this.tradePartnerCurrencyIcon = document.getElementById("trade-partner-currency-icon");
    this.tradeOfferGold = document.getElementById("trade-offer-gold");
    this.tradeMyItems = document.getElementById("trade-my-items");
    this.tradePartnerGold = document.getElementById("trade-partner-gold");
    this.tradePartnerItems = document.getElementById("trade-partner-items");
    this.tradeStatusMsg = document.getElementById("trade-status-msg");
    this.btnTradeOffer = document.getElementById("btn-trade-offer");
    this.btnTradeAccept = document.getElementById("btn-trade-accept");
    this.btnTradeCancel = document.getElementById("btn-trade-cancel");
    this.btnCloseTrade = document.getElementById("btn-close-trade");

    this._lastInventorySlots = [];
    this._selectedTradeItems = new Map();
    this._activeTradeSessionId = null;
    this._onTradeCancelCallback = null;
    this._onEscapeKey = null;
    this._onBarterBackdropClick = null;

    this.frameCount = 0;
    this.lastFpsUpdate = performance.now();

    this._renderEmptyPlaceholderGrid(this.inventoryGrid);
    this._renderEmptyPlaceholderGrid(this.asteroidCargoGrid);
    this._syncWalkthroughUi();
    if (typeof window !== "undefined" && window.innerWidth > 0 && window.innerWidth <= 900) {
      this.setWalkthroughCollapsed(true);
    }
  }

  initEvents({
    onConnect,
    onDisconnect,
    onTogglePartitions,
    onToggleAoi,
    onToggleWireframe,
    onInteract,
    onTradeOffer,
    onTradeAccept,
    onTradeCancel,
    onGameModeChange,
    onMineAsteroid,
    onFireLaser,
    onBankLoot,
    onTradePilot,
    onFlyToAsteroid,
    onFlyToStation,
    onBrakeShip,
    onToggleDevTools,
    onToggleXray,
    onToggleFreeCam,
    onOpenSecondTab,
    onCopySessionLink,
  }) {
    this._onToggleXrayCallback = onToggleXray || null;
    this._onToggleFreeCamCallback = onToggleFreeCam || null;

    this.btnToggleXray?.addEventListener("click", () => {
      this.toggleXray();
    });

    this.btnToggleFreecam?.addEventListener("click", () => {
      if (this._onToggleFreeCamCallback) this._onToggleFreeCamCallback();
    });

    this.btnToggleWalkthrough?.addEventListener("click", () => {
      this.toggleWalkthroughCollapsed();
    });

    this.btnOpenSecondTab?.addEventListener("click", () => {
      if (onOpenSecondTab) onOpenSecondTab();
    });

    this.btnCopySessionLink?.addEventListener("click", () => {
      if (onCopySessionLink) onCopySessionLink();
    });
    this.btnModeVillage?.addEventListener("click", () => {
      if (onGameModeChange) onGameModeChange("village");
    });

    this.btnModeAsteroid?.addEventListener("click", () => {
      if (onGameModeChange) onGameModeChange("asteroid");
    });

    this.btnMineAsteroid?.addEventListener("click", () => {
      if (onMineAsteroid) onMineAsteroid();
    });

    this.btnBankLoot?.addEventListener("click", () => {
      if (onBankLoot) onBankLoot();
    });

    this.btnFlyAsteroid?.addEventListener("click", () => {
      if (onFlyToAsteroid) onFlyToAsteroid();
    });

    this.btnFlyStation?.addEventListener("click", () => {
      if (onFlyToStation) onFlyToStation();
    });

    this.btnBrakeShip?.addEventListener("click", () => {
      if (onBrakeShip) onBrakeShip();
    });

    this.btnToggleDevtools?.addEventListener("click", () => {
      if (onToggleDevTools) onToggleDevTools();
    });

    this.btnCloseDevtools?.addEventListener("click", () => {
      if (onToggleDevTools) onToggleDevTools(false);
    });

    this.btnFireLaser?.addEventListener("click", () => {
      if (onFireLaser) onFireLaser();
    });

    this.btnTradePilot?.addEventListener("click", () => {
      if (onTradePilot) onTradePilot();
    });

    this.btnConnect?.addEventListener("click", () => {
      const url = this.gatewayUrlInput.value;
      const certHash = this.certHashInput.value;
      if (onConnect) onConnect(url, certHash);
    });

    this.btnDisconnect?.addEventListener("click", () => {
      if (onDisconnect) onDisconnect();
    });

    this.togglePartitions?.addEventListener("change", (e) => {
      if (onTogglePartitions) onTogglePartitions(e.target.checked);
    });

    this.toggleAoi?.addEventListener("change", (e) => {
      if (onToggleAoi) onToggleAoi(e.target.checked);
    });

    this.toggleWireframe?.addEventListener("change", (e) => {
      if (onToggleWireframe) onToggleWireframe(e.target.checked);
    });

    this.btnInteract?.addEventListener("click", () => {
      if (onInteract) onInteract();
    });

    this._onTradeCancelCallback = onTradeCancel || null;

    this.btnCloseBarter?.addEventListener("click", () => {
      this.hideNpcBarter();
    });

    if (
      this.npcBarterModal &&
      typeof this.npcBarterModal.addEventListener === "function"
    ) {
      if (
        this._onBarterBackdropClick &&
        typeof this.npcBarterModal.removeEventListener === "function"
      ) {
        this.npcBarterModal.removeEventListener("click", this._onBarterBackdropClick);
      }
      this._onBarterBackdropClick = (e) => {
        if (e && e.target === this.npcBarterModal) {
          this.hideNpcBarter();
        }
      };
      this.npcBarterModal.addEventListener("click", this._onBarterBackdropClick);
    }

    this.btnCloseTrade?.addEventListener("click", () => {
      this.hidePlayerTrade();
      if (onTradeCancel) onTradeCancel();
    });

    this.btnTradeCancel?.addEventListener("click", () => {
      this.hidePlayerTrade();
      if (onTradeCancel) onTradeCancel();
    });

    this.btnTradeOffer?.addEventListener("click", () => {
      const rawGold = Number(this.tradeOfferGold?.value || 0);
      const gold = Number.isFinite(rawGold) && rawGold > 0 ? Math.floor(rawGold) : 0;
      const items = Array.from(this._selectedTradeItems.values());
      if (onTradeOffer) onTradeOffer(gold, items);
    });

    this.btnTradeAccept?.addEventListener("click", () => {
      if (onTradeAccept) onTradeAccept();
    });

    if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
      if (this._onEscapeKey && typeof window.removeEventListener === "function") {
        window.removeEventListener("keydown", this._onEscapeKey);
      }
      this._onEscapeKey = (e) => {
        if (!e || e.key !== "Escape") return;
        let handled = false;
        if (this._isModalVisible(this.npcBarterModal)) {
          this.hideNpcBarter();
          handled = true;
        }
        if (this._isModalVisible(this.playerTradeModal)) {
          this.hidePlayerTrade();
          if (this._onTradeCancelCallback) this._onTradeCancelCallback();
          handled = true;
        }
        if (handled && typeof e.preventDefault === "function") {
          e.preventDefault();
        }
      };
      window.addEventListener("keydown", this._onEscapeKey);

      if (this._onTabKey && typeof window.removeEventListener === "function") {
        window.removeEventListener("keydown", this._onTabKey);
      }
      this._onTabKey = (e) => {
        if (!e || e.key !== "Tab" || e.altKey || e.ctrlKey || e.metaKey) return;
        const tag = e.target?.tagName?.toLowerCase?.() || "";
        if (
          tag === "input" ||
          tag === "textarea" ||
          tag === "select" ||
          e.target?.isContentEditable
        ) {
          return;
        }
        if (typeof e.preventDefault === "function") {
          e.preventDefault();
        }
        this.toggleXray();
      };
      window.addEventListener("keydown", this._onTabKey);

      if (this._onFreeCamKey && typeof window.removeEventListener === "function") {
        window.removeEventListener("keydown", this._onFreeCamKey);
      }
      this._onFreeCamKey = (e) => {
        if (!e || typeof e.key !== "string" || e.key.toLowerCase() !== "f") return;
        if (e.altKey || e.ctrlKey || e.metaKey || e.repeat) return;
        const tag = e.target?.tagName?.toLowerCase?.() || "";
        if (
          tag === "input" ||
          tag === "textarea" ||
          tag === "select" ||
          e.target?.isContentEditable
        ) {
          return;
        }
        if (typeof e.preventDefault === "function") {
          e.preventDefault();
        }
        if (this._onToggleFreeCamCallback) {
          this._onToggleFreeCamCallback();
        }
      };
      window.addEventListener("keydown", this._onFreeCamKey);
    }
  }

  /**
   * Updates Spectator / Free-Cam pill state.
   */
  setFreeCamActive(active) {
    const next = Boolean(active);
    this.isFreeCamActive = next;
    if (this.btnToggleFreecam) {
      this._setElementClass(this.btnToggleFreecam, "active", next);
      this.btnToggleFreecam.setAttribute?.("aria-pressed", next ? "true" : "false");
    }
    if (this.freecamPillLabel) {
      this.freecamPillLabel.textContent = next ? "Free-Cam: ON" : "Free-Cam";
    }
  }

  /**
   * Collapses or expands the Village Walkthrough onboarding checklist.
   */
  setWalkthroughCollapsed(collapsed) {
    const next = Boolean(collapsed);
    this._walkthroughCollapsed = next;
    if (this.walkthroughBody) {
      this.walkthroughBody.style.display = next ? "none" : "flex";
    }
    if (this.btnToggleWalkthrough) {
      this.btnToggleWalkthrough.setAttribute?.("aria-expanded", next ? "false" : "true");
      this.btnToggleWalkthrough.textContent = next ? "+" : "\u2212";
      this.btnToggleWalkthrough.title = next ? "Expand Walkthrough" : "Collapse Walkthrough";
    }
    return next;
  }

  toggleWalkthroughCollapsed(forceCollapsed = null) {
    const next = forceCollapsed === null ? !this._walkthroughCollapsed : Boolean(forceCollapsed);
    return this.setWalkthroughCollapsed(next);
  }

  /**
   * Marks a Village Walkthrough step complete and updates progress/active state.
   */
  setWalkthroughStep(stepKey, completed = true) {
    if (!Object.prototype.hasOwnProperty.call(this._walkthroughSteps, stepKey)) return;
    this._walkthroughSteps[stepKey] = Boolean(completed);
    this._syncWalkthroughUi();
  }

  resetWalkthrough() {
    this._walkthroughSteps = { move: false, barter: false, trade: false };
    this._syncWalkthroughUi();
  }

  _syncWalkthroughUi() {
    const order = [
      ["move", this.walkthroughStepMove],
      ["barter", this.walkthroughStepBarter],
      ["trade", this.walkthroughStepTrade],
    ];
    let doneCount = 0;
    let foundActive = false;

    for (const [key, el] of order) {
      const isDone = Boolean(this._walkthroughSteps[key]);
      if (isDone) doneCount++;
      const isActive = !isDone && !foundActive;
      if (isActive) foundActive = true;

      if (el) {
        this._setElementClass(el, "done", isDone);
        this._setElementClass(el, "active", isActive);
        const checkEl = el.querySelector?.(".walkthrough-check");
        if (checkEl) {
          checkEl.textContent = isDone ? "\u2611" : "\u2610";
        }
      }
    }

    if (this.walkthroughProgress) {
      this.walkthroughProgress.textContent = `${doneCount}/3`;
    }
  }

  /**
   * Opens or closes the Engine X-Ray [Tab] diagnostic drawer.
   */
  setXrayOpen(open) {
    const next = Boolean(open);
    this.isXrayOpen = next;

    if (this.xrayDrawer) {
      this.xrayDrawer.style.display = next ? "flex" : "none";
      this.xrayDrawer.setAttribute?.("aria-hidden", next ? "false" : "true");
    }
    if (this.btnToggleXray) {
      this._setElementClass(this.btnToggleXray, "active", next);
      this.btnToggleXray.setAttribute?.("aria-expanded", next ? "true" : "false");
    }
    if (typeof document !== "undefined" && document.body?.dataset) {
      document.body.dataset.xray = next ? "true" : "false";
    }
    if (this._onToggleXrayCallback) {
      this._onToggleXrayCallback(next);
    }
  }

  /**
   * Toggles the Engine X-Ray [Tab] diagnostic drawer.
   */
  toggleXray(forceOpen = null) {
    const next = forceOpen === null ? !this.isXrayOpen : Boolean(forceOpen);
    this.setXrayOpen(next);
    return next;
  }

  /**
   * Updates sandbox override state for the X-Ray transport protocol badge.
   */
  setSandboxStatus(enabled) {
    this._sandboxActive = Boolean(enabled);
    this._syncXrayProtocolBadge();
  }

  _syncXrayProtocolBadge(stateOverride = null) {
    if (!this.xrayProtocolBadge) return;
    const state = stateOverride || this._lastConnectionState || "disconnected";
    if (this._sandboxActive) {
      this.xrayProtocolBadge.textContent = "Sandbox";
      this.xrayProtocolBadge.className = "transport-badge sandbox";
      return;
    }
    if (state === "disconnected") {
      this.xrayProtocolBadge.textContent = "Offline";
      this.xrayProtocolBadge.className = "transport-badge offline";
    } else if (this._lastTransportMode === "webtransport") {
      this.xrayProtocolBadge.textContent = "HTTP/3";
      this.xrayProtocolBadge.className = "transport-badge webtransport";
    } else if (this._lastTransportMode === "websocket") {
      this.xrayProtocolBadge.textContent = "WSS";
      this.xrayProtocolBadge.className = "transport-badge websocket";
    } else if (state === "connecting") {
      this.xrayProtocolBadge.textContent = "Negotiating";
      this.xrayProtocolBadge.className = "transport-badge connecting";
    } else {
      this.xrayProtocolBadge.textContent = "Online";
      this.xrayProtocolBadge.className = "transport-badge online";
    }
  }

  /**
   * Flashes the Engine X-Ray migration indicator when an entity crosses a spatial partition boundary.
   */
  flashEntityMigration(fromNode, toNode) {
    if (!this.xrayMigrationIndicator) return;
    if (this._migrationTimer !== null) {
      clearTimeout(this._migrationTimer);
      this._migrationTimer = null;
    }
    const label = fromNode && toNode ? `${fromNode} \u2192 ${toNode}` : "Migrating";
    this.xrayMigrationIndicator.textContent = label;
    this.xrayMigrationIndicator.className = "xray-migration-badge flashing";
    this._migrationTimer = setTimeout(() => {
      this._migrationTimer = null;
      if (this.xrayMigrationIndicator) {
        this.xrayMigrationIndicator.textContent = "Stable";
        this.xrayMigrationIndicator.className = "xray-migration-badge idle";
      }
    }, 1200);
  }

  /**
   * Updates Engine X-Ray active node ID, migration flash, and delta-compression savings gauge.
   */
  updateXrayTelemetry({ nodeId, deltaSavingsPct = 0, rawBytes = 0, migratedFrom = null, migratedTo = null } = {}) {
    if (this.valNodeId && nodeId) {
      this.valNodeId.textContent = nodeId;
    }
    if (migratedFrom && migratedTo && migratedFrom !== migratedTo) {
      this.flashEntityMigration(migratedFrom, migratedTo);
    }
    if (this.xrayDeltaSavings || this.xrayDeltaBar) {
      const hasTraffic = Number(rawBytes) > 0;
      const clamped = hasTraffic ? Math.max(0, Math.min(99.9, Number(deltaSavingsPct) || 0)) : 0;
      if (this.xrayDeltaSavings) {
        this.xrayDeltaSavings.textContent = hasTraffic ? `${Math.round(clamped)}% saved` : "0% (Idle)";
      }
      if (this.xrayDeltaBar) {
        this.xrayDeltaBar.style.width = `${clamped.toFixed(1)}%`;
      }
    }
  }

  /**
   * Switches active HUD layout, mode selector buttons, and controls hints between
   * Game A (`village`) and Game B (`asteroid`).
   */
  setGameMode(mode) {
    const normalized = mode === "asteroid" ? "asteroid" : "village";
    this.gameMode = normalized;

    this._setElementClass(this.btnModeVillage, "active", normalized === "village");
    this._setElementClass(this.btnModeAsteroid, "active", normalized === "asteroid");

    if (this.villageHud) {
      this.villageHud.style.display = normalized === "village" ? "flex" : "none";
    }
    if (this.asteroidHud) {
      this.asteroidHud.style.display = normalized === "asteroid" ? "flex" : "none";
    }
    if (normalized === "asteroid") {
      this.hideNpcBarter();
      this.hideTarget();
    } else {
      this.hideAsteroidTarget();
    }

    if (this.tradeOfferCurrencyLabel) {
      this.tradeOfferCurrencyLabel.textContent =
        normalized === "asteroid" ? "Offer Credits:" : "Offer Gold:";
    }
    if (this.tradePartnerCurrencyLabel) {
      this.tradePartnerCurrencyLabel.textContent =
        normalized === "asteroid" ? "Credits:" : "Gold:";
    }
    const currencyGlyph = normalized === "asteroid" ? "\u25c8" : "\ud83e\ude99";
    if (this.tradeOfferCurrencyIcon) {
      this.tradeOfferCurrencyIcon.textContent = currencyGlyph;
    }
    if (this.tradePartnerCurrencyIcon) {
      this.tradePartnerCurrencyIcon.textContent = currencyGlyph;
    }

    if (this.controlsHintTitle) {
      this.controlsHintTitle.textContent =
        normalized === "asteroid"
          ? "6DoF Flight & Laser Controls"
          : "Village & Barter Controls";
    }

    if (this.controlsHintSubtext) {
      this.controlsHintSubtext.textContent =
        normalized === "asteroid"
          ? "Click an asteroid block to excavate ore, dock within 15m of Orbital Station (0,0,0) to bank loot, or engage rival ships within 45m."
          : "Approach a Villager or Traveler (<=5m) and press E to barter or trade.";
    }

    if (this.controlsHintGrid && typeof document.createElement === "function") {
      const hints =
        normalized === "asteroid"
          ? [
              ["WASD", "Thrust & Strafe"],
              ["Space / Shift", "Ascend / Descend"],
              ["Q/E / Arrows", "Yaw & Pitch"],
              ["Click / J / X", "Mine / Brake"],
            ]
          : [
              ["WASD / Arrows", "Move & Turn"],
              ["Drag / Wheel", "Orbit & Zoom"],
              ["E", "Talk / Barter / Trade"],
              ["Space", "Action / Cast"],
              ["Enter", "Chat (/shout)"],
            ];
      this._clearChildren(this.controlsHintGrid);
      for (const [keysText, labelText] of hints) {
        const item = document.createElement("div");
        item.className = "hint-item";
        const keysSpan = document.createElement("span");
        keysSpan.className = "hint-keys";
        const kbd = document.createElement("kbd");
        kbd.textContent = keysText;
        keysSpan.appendChild(kbd);
        item.appendChild(keysSpan);
        const labelNode = document.createElement("span");
        labelNode.textContent = labelText;
        item.appendChild(labelNode);
        this.controlsHintGrid.appendChild(item);
      }
    }

    if (typeof document !== "undefined") {
      if (document.body && document.body.dataset) {
        document.body.dataset.gameMode = normalized;
      }
      if (typeof document.title === "string") {
        document.title =
          normalized === "asteroid"
            ? "OpenSpec MMO - Game B: 6DoF Asteroid Miners"
            : "OpenSpec MMO - Game A: Village RPG";
      }
    }
  }

  _clearChildren(el) {
    if (!el) return;
    if (typeof el.replaceChildren === "function") {
      el.replaceChildren();
    } else {
      el.innerHTML = "";
    }
  }

  _setElementClass(el, token, enabled) {
    if (!el) return;
    if (el.classList && typeof el.classList.add === "function" && typeof el.classList.remove === "function") {
      if (enabled) el.classList.add(token);
      else el.classList.remove(token);
      return;
    }
    const classes = (el.className || "").split(/\s+/).filter(Boolean);
    const idx = classes.indexOf(token);
    if (enabled && idx === -1) classes.push(token);
    else if (!enabled && idx !== -1) classes.splice(idx, 1);
    el.className = classes.join(" ");
  }

  _isModalVisible(modalEl) {
    return Boolean(modalEl && modalEl.style && modalEl.style.display && modalEl.style.display !== "none");
  }

  _getItemCategory(item) {
    const name = String(item?.name || "").toLowerCase();
    const id = Number(item?.item_id || 0);

    if (
      name.includes("gold") ||
      name.includes("coin") ||
      name.includes("solar") ||
      name.includes("charter") ||
      name.includes("seal") ||
      id === 3001
    ) {
      return { key: "gold", className: "cat-gold", badge: "GOLD", label: "Precious" };
    }

    if (
      name.includes("void") ||
      name.includes("crystal") ||
      name.includes("potion") ||
      name.includes("elixir") ||
      name.includes("arcane") ||
      name.includes("gem")
    ) {
      return { key: "arcane", className: "cat-arcane", badge: "ARC", label: "Crystal / Alchemy" };
    }

    if (
      name.includes("titanium") ||
      name.includes("steel") ||
      name.includes("iron") ||
      name.includes("pickaxe") ||
      name.includes("sword") ||
      name.includes("alloy") ||
      name.includes("metal")
    ) {
      return { key: "metal", className: "cat-cyan", badge: "ORE", label: "Metal / Gear" };
    }

    if (
      name.includes("herb") ||
      name.includes("wood") ||
      name.includes("timber") ||
      name.includes("leaf") ||
      name.includes("flora") ||
      name.includes("remedy")
    ) {
      return { key: "nature", className: "cat-emerald", badge: "HERB", label: "Botanical / Supply" };
    }

    return { key: "default", className: "cat-default", badge: "ITEM", label: "Cargo / Item" };
  }

  _getNpcRoleMeta(role, name) {
    const raw = `${role || ""} ${name || ""}`.toLowerCase();
    if (raw.includes("blacksmith") || raw.includes("smith") || raw.includes("forge")) {
      return { className: "role-blacksmith", glyph: "\u2692" };
    }
    if (raw.includes("herbal") || raw.includes("alchem") || raw.includes("botan")) {
      return { className: "role-herbalist", glyph: "\ud83c\udf3f" };
    }
    if (raw.includes("elder") || raw.includes("mayor") || raw.includes("council")) {
      return { className: "role-elder", glyph: "\ud83d\udcdc" };
    }
    return { className: "role-merchant", glyph: "\u2696" };
  }

  _renderEmptyPlaceholderGrid(gridEl, count = 8) {
    if (!gridEl || typeof document === "undefined" || typeof document.createElement !== "function") {
      return;
    }
    this._clearChildren(gridEl);
    for (let i = 0; i < count; i++) {
      const slotEl = document.createElement("div");
      slotEl.className = "inventory-slot empty placeholder-slot";
      gridEl.appendChild(slotEl);
    }
  }

  _renderInventorySlots(gridEl, slots) {
    if (!gridEl || !Array.isArray(slots)) return;
    if (typeof document === "undefined" || typeof document.createElement !== "function") return;
    if (slots.length === 0) {
      this._renderEmptyPlaceholderGrid(gridEl);
      return;
    }
    this._clearChildren(gridEl);
    slots.forEach((slot) => {
      const slotEl = document.createElement("div");
      if (slot) {
        const category = this._getItemCategory(slot);
        slotEl.className = `inventory-slot occupied ${category.className}`;
        if (slotEl.dataset) {
          slotEl.dataset.category = category.key;
          slotEl.dataset.badge = category.badge;
        }
        const qty = slot.quantity || 1;
        const totalWeight = ((slot.unit_weight || 0) * qty).toFixed(1);
        const itemName = slot.name || "Item #" + slot.item_id;
        slotEl.title = `${itemName} (${category.label}) — Qty ${qty}, ${totalWeight} kg`;

        const nameSpan = document.createElement("span");
        nameSpan.className = "slot-item-name";
        nameSpan.textContent = itemName;

        const qtySpan = document.createElement("span");
        qtySpan.className = "slot-item-qty";
        qtySpan.textContent = `x${qty}`;

        const weightSpan = document.createElement("span");
        weightSpan.className = "slot-item-weight";
        weightSpan.textContent = `${totalWeight}kg`;

        slotEl.appendChild(nameSpan);
        slotEl.appendChild(qtySpan);
        slotEl.appendChild(weightSpan);
      } else {
        slotEl.className = "inventory-slot empty";
      }
      gridEl.appendChild(slotEl);
    });
  }

  updateInventory(inv, currentWeight = null) {
    if (!inv) return;
    if (Array.isArray(inv.slots)) {
      this._lastInventorySlots = inv.slots;
    }
    if (this.valGold && inv.currency !== undefined) {
      this.valGold.textContent = inv.currency;
    }
    if (this.valWeight) {
      const curVal = currentWeight != null ? currentWeight : (inv.current_weight || 0);
      const cur = Number(curVal).toFixed(1);
      const max = (inv.max_weight || 100.0).toFixed(1);
      this.valWeight.textContent = `${cur} / ${max} kg`;
    }
    this._renderInventorySlots(this.inventoryGrid, inv.slots);
  }

  /**
   * Updates the Game B safe-zone docking badge and Dock & Bank button availability.
   */
  setSafeZoneStatus(inSafeZone) {
    const safe = Boolean(inSafeZone);
    if (this.asteroidSafeZoneBadge) {
      this.asteroidSafeZoneBadge.textContent = safe ? "DOCKED SAFE ZONE" : "PVP OPEN SPACE";
      this.asteroidSafeZoneBadge.className = `safe-zone-badge ${safe ? "safe" : "danger"}`;
    }
    if (this.btnBankLoot) {
      this.btnBankLoot.disabled = !safe;
    }
  }

  /**
   * Updates the Game B Asteroid Miners HUD from an authoritative `AsteroidSectorStateResponse`.
   */
  updateAsteroidState(state) {
    if (!state) return;

    const hullHp = Number(state.hull_hp ?? 100);
    const maxHullHp = Math.max(1, Number(state.max_hull_hp ?? 100));
    const hullPct = Math.max(0, Math.min(100, (hullHp / maxHullHp) * 100));

    if (this.asteroidHullText) {
      this.asteroidHullText.textContent = `${Math.round(hullHp)} / ${Math.round(maxHullHp)} HP`;
    }
    if (this.asteroidHullBar) {
      this.asteroidHullBar.style.width = `${hullPct.toFixed(1)}%`;
      this._setElementClass(this.asteroidHullBar, "low", hullPct < 35);
    }

    const tier = Math.max(0, Math.min(255, Number(state.shininess_tier ?? 0)));
    const riskLabel =
      tier >= 180
        ? "Void Beacon"
        : tier >= 60
        ? "Golden Target"
        : tier > 0
        ? "Glinting"
        : "Stealth";
    const tierPct = Math.round((tier / 255) * 100);

    if (this.asteroidShininessText) {
      this.asteroidShininessText.textContent = `Tier ${tier} / 255 (${riskLabel})`;
    }
    if (this.asteroidShininessBar) {
      this.asteroidShininessBar.style.width = `${tierPct}%`;
    }

    if (state.in_safe_zone !== undefined) {
      this.setSafeZoneStatus(state.in_safe_zone);
    }

    const unbankedVal = Number(state.unbanked_cargo_value ?? 0);
    if (this.asteroidUnbankedValue) {
      this.asteroidUnbankedValue.textContent = String(unbankedVal);
    }

    const inv = state.inventory;
    if (inv) {
      if (Array.isArray(inv.slots)) {
        this._lastInventorySlots = inv.slots;
      }
      if (this.asteroidCargoWeight) {
        const curVal = state.current_weight != null ? state.current_weight : (inv.current_weight || 0);
        const maxVal = state.max_weight != null ? state.max_weight : (inv.max_weight || 150.0);
        this.asteroidCargoWeight.textContent = `${Number(curVal).toFixed(1)} / ${Number(maxVal).toFixed(1)} kg`;
      }
      this._renderInventorySlots(this.asteroidCargoGrid, inv.slots);
    }

    const vault = state.station_vault;
    if (vault) {
      if (this.asteroidVaultCredits) {
        this.asteroidVaultCredits.textContent = String(vault.banked_credits ?? 0);
      }
      if (this.asteroidKdStats) {
        this.asteroidKdStats.textContent = `Kills: ${vault.kills ?? 0} | Deaths: ${vault.deaths ?? 0}`;
      }
      if (this.asteroidVaultItems) {
        this._clearChildren(this.asteroidVaultItems);
        const bankedItems = Array.isArray(vault.banked_items) ? vault.banked_items : [];
        if (bankedItems.length === 0) {
          const emptyLabel = document.createElement("span");
          emptyLabel.className = "stat-label";
          emptyLabel.textContent = "No banked ore stored yet.";
          this.asteroidVaultItems.appendChild(emptyLabel);
        } else {
          for (const item of bankedItems) {
            const chip = document.createElement("span");
            const category = this._getItemCategory(item);
            chip.className = `vault-item-chip ${category.className}`;
            chip.textContent = `${item.quantity}x ${item.name}`;
            this.asteroidVaultItems.appendChild(chip);
          }
        }
      }
    }
  }

  /**
   * Updates the Game B mission checklist, navigation distance readout, and aimed voxel indicator.
   */
  updateAsteroidGuidance({
    distToStation = 0,
    nearestAsteroidDist = null,
    aimedHit = null,
    aimedMaterial = null,
    cargoValue = 0,
    bankedCredits = 0,
  } = {}) {
    if (this.asteroidNavSummary) {
      const beltTxt =
        nearestAsteroidDist != null && Number.isFinite(nearestAsteroidDist)
          ? `${nearestAsteroidDist.toFixed(1)}m`
          : "--";
      this.asteroidNavSummary.textContent = `Belt: ${beltTxt} | Dock: ${Number(distToStation).toFixed(1)}m`;
    }

    if (this.asteroidAimTarget) {
      if (aimedHit && aimedMaterial) {
        const valText = aimedMaterial.unitValue > 0 ? `${aimedMaterial.unitValue} cr` : "Crust";
        this.asteroidAimTarget.textContent = `Aim: ${aimedMaterial.name} (${valText}) ${aimedHit.distance.toFixed(1)}m [Click/J]`;
      } else if (nearestAsteroidDist != null && nearestAsteroidDist > 18.0) {
        this.asteroidAimTarget.textContent = `Fly closer (<=18m) or click Fly Asteroid`;
      } else {
        this.asteroidAimTarget.textContent = `Aim or click an asteroid block (<=18m) to mine`;
      }
    }

    const approached = nearestAsteroidDist != null && nearestAsteroidDist <= 18.0;
    const hasCargo = cargoValue > 0;
    const hasBanked = bankedCredits > 0;

    this._setElementClass(this.missionStepApproach, "done", approached || hasCargo);
    this._setElementClass(this.missionStepApproach, "active", !approached && !hasCargo);
    this._setElementClass(this.missionStepMine, "done", hasCargo || hasBanked);
    this._setElementClass(this.missionStepMine, "active", approached && !hasCargo);
    this._setElementClass(this.missionStepBank, "done", hasBanked);
    this._setElementClass(this.missionStepBank, "active", hasCargo);
  }

  showAsteroidTarget(target, inSafeZone = false) {
    if (!this.asteroidTargetPanel || !target) return;
    this.asteroidTargetPanel.style.display = "block";
    const tier = (Number(target.stateFlags || 0) >>> 16) & 0xff;
    const isNpc = target.type === 2;
    if (this.asteroidTargetName) {
      this.asteroidTargetName.textContent = isNpc ? `Rogue Drone #${target.id}` : `Pilot #${target.id}`;
    }
    if (this.asteroidTargetShininess) {
      this.asteroidTargetShininess.textContent = `Tier ${tier}`;
    }
    if (this.asteroidTargetDistance) {
      this.asteroidTargetDistance.textContent = `${Number(target.distance ?? 0).toFixed(1)} m`;
    }
    if (this.asteroidTargetHull) {
      this.asteroidTargetHull.textContent = `${Math.round((target.hpPct ?? 1.0) * 100)}%`;
    }
    if (this.btnFireLaser) {
      this.btnFireLaser.disabled = Boolean(inSafeZone);
    }
    if (this.btnTradePilot) {
      this.btnTradePilot.disabled = isNpc;
      this.btnTradePilot.style.display = isNpc ? "none" : "";
    }
  }

  hideAsteroidTarget() {
    if (this.asteroidTargetPanel) {
      this.asteroidTargetPanel.style.display = "none";
    }
  }

  showTarget(name, type, distance) {
    if (!this.targetPanel) return;
    this.targetPanel.style.display = "block";
    if (this.targetName) this.targetName.textContent = name;
    if (this.targetType) this.targetType.textContent = type;
    if (this.targetDistance) this.targetDistance.textContent = `${distance.toFixed(1)} m`;
  }

  hideTarget() {
    if (this.targetPanel) {
      this.targetPanel.style.display = "none";
    }
  }

  showNpcBarter(merchant, onBarterClick) {
    if (!this.npcBarterModal) return;
    const merchantInfo = merchant || {};
    const npcName = merchantInfo.name || "Villager";
    const npcRole = merchantInfo.role || "Merchant";
    const roleMeta = this._getNpcRoleMeta(npcRole, npcName);

    if (this.npcName) this.npcName.textContent = npcName;
    if (this.npcRole) {
      this.npcRole.textContent = npcRole;
      this.npcRole.className = `npc-role-tag ${roleMeta.className}`;
    }
    if (this.npcAvatar) {
      this.npcAvatar.textContent = roleMeta.glyph;
      this.npcAvatar.className = `npc-avatar ${roleMeta.className}`;
    }
    if (this.npcGreeting) this.npcGreeting.textContent = merchantInfo.greeting || "Greetings traveler.";

    if (this.barterRecipesList && typeof document !== "undefined" && typeof document.createElement === "function") {
      this._clearChildren(this.barterRecipesList);
      const recipes = Array.isArray(merchantInfo.recipes) ? merchantInfo.recipes : [];

      if (recipes.length === 0) {
        const emptyEl = document.createElement("div");
        emptyEl.className = "barter-empty-state";
        emptyEl.textContent = "No trades available from this merchant right now.";
        this.barterRecipesList.appendChild(emptyEl);
      } else {
        recipes.forEach((r) => {
          this.barterRecipesList.appendChild(this._createBarterRecipeCard(r, onBarterClick));
        });
      }
    }

    this.npcBarterModal.style.display = "flex";
  }

  _createBarterRecipeCard(recipe, onBarterClick) {
    const card = document.createElement("div");
    card.className = "barter-recipe-card";

    const reqs = [];
    if (recipe.required_items) {
      recipe.required_items.forEach((it) => reqs.push(`${it.quantity}x ${it.name}`));
    }
    if (recipe.required_currency > 0) {
      reqs.push(`${recipe.required_currency} Gold`);
    }

    const rewards = [];
    if (recipe.reward_items) {
      recipe.reward_items.forEach((it) => rewards.push(`${it.quantity}x ${it.name}`));
    }
    if (recipe.reward_currency > 0) {
      rewards.push(`${recipe.reward_currency} Gold`);
    }

    const mainDiv = document.createElement("div");
    mainDiv.className = "recipe-main";

    if (typeof recipe.title === "string" && recipe.title.trim().length > 0) {
      const titleDiv = document.createElement("div");
      titleDiv.className = "recipe-title";
      titleDiv.textContent = recipe.title.trim();
      mainDiv.appendChild(titleDiv);
    }

    const exchangeDiv = document.createElement("div");
    exchangeDiv.className = "recipe-exchange";

    const giveSide = document.createElement("div");
    giveSide.className = "recipe-side recipe-give-side";
    const giveTag = document.createElement("span");
    giveTag.className = "recipe-pill-label give-label";
    giveTag.textContent = "Give";
    const reqsSpan = document.createElement("span");
    reqsSpan.className = "recipe-reqs";
    reqsSpan.textContent = reqs.join(" + ") || "Free";
    giveSide.appendChild(giveTag);
    giveSide.appendChild(reqsSpan);

    const arrowSpan = document.createElement("span");
    arrowSpan.className = "barter-arrow";
    arrowSpan.textContent = "\u2192";

    const receiveSide = document.createElement("div");
    receiveSide.className = "recipe-side recipe-receive-side";
    const receiveTag = document.createElement("span");
    receiveTag.className = "recipe-pill-label receive-label";
    receiveTag.textContent = "Receive";
    const rewardsSpan = document.createElement("span");
    rewardsSpan.className = "recipe-rewards";
    rewardsSpan.textContent = rewards.join(" + ") || "None";
    receiveSide.appendChild(receiveTag);
    receiveSide.appendChild(rewardsSpan);

    exchangeDiv.appendChild(giveSide);
    exchangeDiv.appendChild(arrowSpan);
    exchangeDiv.appendChild(receiveSide);
    mainDiv.appendChild(exchangeDiv);

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "barter-action-btn";
    if (typeof btn.setAttribute === "function") {
      btn.setAttribute("data-recipe-id", String(recipe.recipe_id));
    }
    btn.textContent = "Barter";
    btn.addEventListener("click", () => {
      if (onBarterClick) onBarterClick(recipe.recipe_id);
    });

    card.appendChild(mainDiv);
    card.appendChild(btn);
    return card;
  }

  hideNpcBarter() {
    if (this.npcBarterModal) {
      this.npcBarterModal.style.display = "none";
    }
  }

  _updateTradeLockIndicators(myLocked, myAccepted, theirLocked, theirAccepted) {
    const applyColBadge = (colEl, badgeEl, locked, accepted, defaultText) => {
      const stateClass = accepted ? "accepted" : locked ? "locked" : "unlocked";
      const label = accepted ? "Accepted" : locked ? "Locked" : defaultText;
      if (badgeEl) {
        badgeEl.textContent = label;
        badgeEl.className = `trade-lock-badge ${stateClass}`;
      }
      if (colEl) {
        this._setElementClass(colEl, "is-locked", Boolean(locked && !accepted));
        this._setElementClass(colEl, "is-accepted", Boolean(accepted));
      }
    };

    applyColBadge(this.tradeMyCol, this.tradeMyLockBadge, myLocked, myAccepted, "Editing");
    applyColBadge(
      this.tradePartnerCol,
      this.tradePartnerLockBadge,
      theirLocked,
      theirAccepted,
      "Negotiating"
    );
  }

  showPlayerTrade(tradeSession) {
    if (!this.playerTradeModal || !tradeSession) return;
    const wasOpen = this._isModalVisible(this.playerTradeModal);
    const nextSessionId = tradeSession.session_id ?? null;
    const isNewSession = nextSessionId !== this._activeTradeSessionId;

    if (isNewSession) {
      this._selectedTradeItems.clear();
      this._activeTradeSessionId = nextSessionId;
    }

    if ((!wasOpen || isNewSession) && this.tradeOfferGold) {
      this.tradeOfferGold.value = String(tradeSession.my_offer?.currency ?? 0);
    }

    if (this.tradeSessionId) {
      this.tradeSessionId.textContent = tradeSession.session_id || "Active";
    }
    if (this.tradePartnerGold) {
      const partnerGold = tradeSession.their_offer?.currency ?? tradeSession.partner_currency ?? 0;
      this.tradePartnerGold.textContent = partnerGold;
    }

    if (this.tradeMyItems && typeof document.createElement === "function") {
      this._clearChildren(this.tradeMyItems);
      const offeredItems = Array.isArray(tradeSession.my_offer?.items) ? tradeSession.my_offer.items : [];
      const invItems = (this._lastInventorySlots || []).filter(Boolean);

      if (invItems.length > 0) {
        for (const item of invItems) {
          const category = this._getItemCategory(item);
          const isSelected = this._selectedTradeItems.has(item.item_id);
          const row = document.createElement("div");
          row.className = `trade-item-chip ${category.className}${isSelected ? " selected" : ""}`;
          const label = document.createElement("span");
          label.className = "trade-item-label";
          label.textContent = `${item.quantity || 1}x ${item.name || "Item #" + item.item_id}`;
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = `trade-item-toggle ${isSelected ? "selected" : ""}`;
          btn.textContent = isSelected ? "Offered" : "+ Offer";
          btn.addEventListener("click", () => {
            if (this._selectedTradeItems.has(item.item_id)) {
              this._selectedTradeItems.delete(item.item_id);
              btn.textContent = "+ Offer";
              this._setElementClass(btn, "selected", false);
              this._setElementClass(row, "selected", false);
            } else {
              this._selectedTradeItems.set(item.item_id, {
                item_id: item.item_id,
                name: item.name,
                quantity: item.quantity || 1,
                unit_weight: item.unit_weight || 0,
              });
              btn.textContent = "Offered";
              this._setElementClass(btn, "selected", true);
              this._setElementClass(row, "selected", true);
            }
          });
          row.appendChild(label);
          row.appendChild(btn);
          this.tradeMyItems.appendChild(row);
        }
      } else if (offeredItems.length > 0) {
        for (const item of offeredItems) {
          const category = this._getItemCategory(item);
          const row = document.createElement("div");
          row.className = `trade-item-chip ${category.className}`;
          row.textContent = `${item.quantity || 1}x ${item.name || "Item #" + item.item_id}`;
          this.tradeMyItems.appendChild(row);
        }
      } else {
        const emptyHint = document.createElement("div");
        emptyHint.className = "trade-empty-hint";
        emptyHint.textContent = "No items in bag — offer currency above.";
        this.tradeMyItems.appendChild(emptyHint);
      }
    }

    if (this.tradePartnerItems && typeof document.createElement === "function") {
      this._clearChildren(this.tradePartnerItems);
      const partnerItems = Array.isArray(tradeSession.their_offer?.items)
        ? tradeSession.their_offer.items
        : [];
      if (partnerItems.length > 0) {
        for (const item of partnerItems) {
          const category = this._getItemCategory(item);
          const row = document.createElement("div");
          row.className = `trade-item-chip ${category.className}`;
          row.textContent = `${item.quantity || 1}x ${item.name || "Item #" + item.item_id}`;
          this.tradePartnerItems.appendChild(row);
        }
      } else {
        const emptyHint = document.createElement("div");
        emptyHint.className = "trade-empty-hint";
        emptyHint.textContent = "No items offered by partner yet.";
        this.tradePartnerItems.appendChild(emptyHint);
      }
    }

    this._updateTradeLockIndicators(
      tradeSession.my_locked,
      tradeSession.my_accepted,
      tradeSession.their_locked,
      tradeSession.their_accepted
    );

    if (this.tradeStatusMsg) {
      let status = tradeSession.status;
      if (!status) {
        if (tradeSession.completed) {
          status = "Trade completed";
        } else if (tradeSession.my_accepted && tradeSession.their_accepted) {
          status = "Both accepted";
        } else if (tradeSession.my_locked && tradeSession.their_locked) {
          status = "Both locked";
        } else if (tradeSession.their_locked) {
          status = "Partner locked";
        } else {
          status = "Trade active";
        }
      }
      const statusVariant = tradeSession.completed
        ? "status-completed"
        : tradeSession.my_accepted && tradeSession.their_accepted
        ? "status-accepted"
        : tradeSession.my_locked || tradeSession.their_locked
        ? "status-locked"
        : "status-active";
      this.tradeStatusMsg.textContent = status;
      this.tradeStatusMsg.className = `trade-status-msg ${statusVariant}`;
    }
    this.playerTradeModal.style.display = "flex";
  }

  hidePlayerTrade() {
    this._selectedTradeItems.clear();
    this._activeTradeSessionId = null;
    if (this.tradeOfferGold) {
      this.tradeOfferGold.value = "0";
    }
    this._updateTradeLockIndicators(false, false, false, false);
    if (this.tradeStatusMsg) {
      this.tradeStatusMsg.className = "trade-status-msg";
    }
    if (this.playerTradeModal) {
      this.playerTradeModal.style.display = "none";
    }
  }

  setConnectionState(state, text = "", errorMessage = "", transportMode = "") {
    const normalizedState =
      state === "connected" || state === "connecting" || state === "disconnected"
        ? state
        : "disconnected";
    this._lastConnectionState = normalizedState;

    const defaultStatusLabel =
      normalizedState === "connected"
        ? "Connected"
        : normalizedState === "connecting"
        ? "Connecting..."
        : "Disconnected";
    const resolvedStatusText =
      typeof text === "string" && text.trim().length > 0 ? text.trim() : defaultStatusLabel;

    if (this.statusDot) {
      this.statusDot.className = `status-indicator ${normalizedState}`;
      this.statusDot.title = resolvedStatusText;
    }

    if (this.statusText) {
      this.statusText.textContent = resolvedStatusText;
      this.statusText.className = `status-badge ${normalizedState}`;
    }

    const normalizedMode =
      typeof transportMode === "string" ? transportMode.trim().toLowerCase() : "";

    if (
      normalizedMode === "webtransport" ||
      normalizedMode === "http3" ||
      normalizedMode === "http/3"
    ) {
      this._lastTransportMode = "webtransport";
    } else if (
      normalizedMode === "websocket" ||
      normalizedMode === "ws" ||
      normalizedMode === "wss"
    ) {
      this._lastTransportMode = "websocket";
    } else if (normalizedState !== "connected") {
      this._lastTransportMode = null;
    }

    if (this.transportBadge) {
      if (normalizedState === "disconnected") {
        this._lastTransportMode = null;
        this.transportBadge.textContent = "Offline";
        this.transportBadge.className = "transport-badge offline";
      } else if (this._lastTransportMode === "webtransport") {
        this.transportBadge.textContent = "HTTP/3";
        this.transportBadge.className = "transport-badge webtransport";
      } else if (this._lastTransportMode === "websocket") {
        this.transportBadge.textContent = "WebSocket";
        this.transportBadge.className = "transport-badge websocket";
      } else if (normalizedState === "connecting") {
        this.transportBadge.textContent = "Negotiating";
        this.transportBadge.className = "transport-badge connecting";
      } else {
        this.transportBadge.textContent = "Online";
        this.transportBadge.className = "transport-badge online";
      }
    }

    this._syncXrayProtocolBadge(normalizedState);

    if (normalizedState === "connected") {
      if (this.btnConnect) this.btnConnect.disabled = true;
      if (this.btnDisconnect) this.btnDisconnect.disabled = false;
    } else if (normalizedState === "disconnected") {
      if (this.btnConnect) this.btnConnect.disabled = false;
      if (this.btnDisconnect) this.btnDisconnect.disabled = true;
    } else if (normalizedState === "connecting") {
      if (this.btnConnect) this.btnConnect.disabled = true;
      if (this.btnDisconnect) this.btnDisconnect.disabled = false;
    }

    if (this.connectionError) {
      const normalizedError = typeof errorMessage === "string" ? errorMessage.trim() : "";
      if (
        normalizedState !== "connected" &&
        normalizedState !== "connecting" &&
        normalizedError.length > 0
      ) {
        this.connectionError.textContent = normalizedError;
        this._setElementHidden(this.connectionError, false);
      } else {
        this.connectionError.textContent = "";
        this._setElementHidden(this.connectionError, true);
      }
    }
  }

  /**
   * Displays a timed, non-intrusive toast notification in #hud-toast.
   */
  showToast(message, variant = "info", durationMs = 3000) {
    if (!this.hudToast) return;

    if (this._toastTimer !== null) {
      clearTimeout(this._toastTimer);
      this._toastTimer = null;
    }

    const text = typeof message === "string" ? message.trim() : String(message ?? "").trim();
    if (!text) {
      this._setElementHidden(this.hudToast, true);
      return;
    }

    const allowedVariants = new Set(["info", "success", "warning", "error"]);
    const normalizedVariant =
      typeof variant === "string" ? variant.trim().toLowerCase() : "info";
    const safeVariant = allowedVariants.has(normalizedVariant) ? normalizedVariant : "info";

    this.hudToast.textContent = text;
    this.hudToast.className = `hud-toast toast-${safeVariant}`;
    this._setElementHidden(this.hudToast, false);

    if (typeof durationMs === "number" && Number.isFinite(durationMs) && durationMs > 0) {
      this._toastTimer = setTimeout(() => {
        this._toastTimer = null;
        this.hideToast();
      }, durationMs);
    }
  }

  /**
   * Hides the #hud-toast notification banner and clears any pending dismiss timer.
   */
  hideToast() {
    if (this._toastTimer !== null) {
      clearTimeout(this._toastTimer);
      this._toastTimer = null;
    }
    if (this.hudToast) {
      this._setElementHidden(this.hudToast, true);
    }
  }

  _setElementHidden(el, hidden) {
    if (el.classList) {
      if (hidden) {
        el.classList.add("hidden");
      } else {
        el.classList.remove("hidden");
      }
      return;
    }
    const classes = (el.className || "").split(/\s+/).filter(Boolean);
    const hasHidden = classes.includes("hidden");
    if (hidden && !hasHidden) {
      classes.push("hidden");
    } else if (!hidden && hasHidden) {
      const idx = classes.indexOf("hidden");
      if (idx !== -1) classes.splice(idx, 1);
    }
    el.className = classes.join(" ");
  }

  /**
   * Binds Village chat form submission, focus/blur callbacks, and Escape-to-blur.
   */
  bindVillageChat(onSend, onFocusChange) {
    this.villageChatForm?.addEventListener?.("submit", (e) => {
      e?.preventDefault?.();
      const text = (this.villageChatInput?.value || "").trim();
      if (text && onSend) {
        onSend(text);
      }
      if (this.villageChatInput) {
        this.villageChatInput.value = "";
        this.villageChatInput.blur?.();
      }
    });

    this.villageChatInput?.addEventListener?.("focus", () => {
      onFocusChange?.(true);
    });

    this.villageChatInput?.addEventListener?.("blur", () => {
      onFocusChange?.(false);
    });

    this.villageChatInput?.addEventListener?.("keydown", (e) => {
      if (e?.key === "Escape") {
        e.preventDefault?.();
        e.stopPropagation?.();
        this.villageChatInput?.blur?.();
      }
    });
  }

  focusVillageChat() {
    this.villageChatInput?.focus?.();
  }

  isVillageChatFocused() {
    return Boolean(
      this.villageChatInput &&
      typeof document !== "undefined" &&
      document.activeElement === this.villageChatInput
    );
  }

  /**
   * Appends a chat message safely using textContent, capped at 80 entries.
   */
  appendVillageChatMessage({ sender_guid, sender_name, channel, text }, localPlayerGuid) {
    if (!this.villageChatMessages || typeof document?.createElement !== "function") return;

    const row = document.createElement("div");
    row.className = "chat-msg";

    const isShout = channel === "shout";
    const badge = document.createElement("span");
    badge.className = isShout ? "chat-badge-shout" : "chat-badge-proximity";
    badge.textContent = isShout ? "[SHOUT]" : "[NEARBY]";
    row.appendChild(badge);

    let isLocal = false;
    if (sender_guid != null && localPlayerGuid != null) {
      try {
        isLocal = BigInt(sender_guid) === BigInt(localPlayerGuid);
      } catch {
        isLocal = String(sender_guid) === String(localPlayerGuid);
      }
    }
    const baseName = sender_name || "Traveler";
    const displaySender = isLocal ? (sender_name ? `You (${sender_name})` : "You") : baseName;

    const senderEl = document.createElement("span");
    senderEl.className = "chat-sender";
    senderEl.textContent = `${displaySender}:`;
    row.appendChild(senderEl);

    const textEl = document.createElement("span");
    textEl.className = "chat-text";
    textEl.textContent = String(text ?? "");
    row.appendChild(textEl);

    this.villageChatMessages.appendChild(row);

    while (this.villageChatMessages.children.length > 80) {
      if (
        typeof this.villageChatMessages.removeChild === "function" &&
        this.villageChatMessages.firstElementChild
      ) {
        this.villageChatMessages.removeChild(this.villageChatMessages.firstElementChild);
      } else {
        this.villageChatMessages.children.shift();
      }
    }

    this.villageChatMessages.scrollTop = this.villageChatMessages.scrollHeight || 0;
  }

  updateTelemetry(telemetryJson, pingMs, bandwidthKb, pos) {
    let tele = {};
    try {
      if (typeof telemetryJson === "string") {
        tele = JSON.parse(telemetryJson);
      } else {
        tele = telemetryJson || {};
      }
    } catch (_) {}

    if (this.valTick && tele.latest_server_tick !== undefined) {
      this.valTick.textContent = tele.latest_server_tick;
    }
    if (this.valBaseline && tele.latest_baseline_tick !== undefined) {
      this.valBaseline.textContent = tele.latest_baseline_tick;
    }
    if (this.valEntities && tele.entity_count !== undefined) {
      this.valEntities.textContent = tele.entity_count;
    }
    if (this.valPackets && tele.received_packets !== undefined) {
      this.valPackets.textContent = tele.received_packets;
    }
    if (this.valPing) {
      this.valPing.textContent = pingMs > 0 ? `${Math.round(pingMs)} ms` : "-- ms";
    }
    if (this.valBandwidth) {
      this.valBandwidth.textContent = `${bandwidthKb.toFixed(1)} KB/s`;
    }
    if (this.valPos && pos) {
      this.valPos.textContent = `X: ${pos.x.toFixed(1)}, Y: ${pos.y.toFixed(1)}, Z: ${pos.z.toFixed(1)}`;
    }

    // FPS counter calculation
    this.frameCount++;
    const now = performance.now();
    if (now - this.lastFpsUpdate >= 1000) {
      const fps = Math.round((this.frameCount * 1000) / (now - this.lastFpsUpdate));
      if (this.fpsCounter) {
        this.fpsCounter.textContent = `${fps} FPS`;
      }
      this.frameCount = 0;
      this.lastFpsUpdate = now;
    }
  }
}
