---
layout: home

hero:
  name: "Shardspan"
  text: "One Genre-Agnostic Rust Substrate, Any MMO Genre"
  tagline: "Server-authoritative 3D spatial partitioning, 2PC live entity migration, 88.05% delta-compression bandwidth reduction, and HTTP/3 WebTransport + WSS ingress — proven across two radically different MMO games."
  actions:
    - theme: brand
      text: Play Live Demo
      link: /#live-demo
    - theme: alt
      text: Quickstart
      link: /#quickstart
    - theme: alt
      text: Read Developer Docs
      link: /docs/

features:
  - title: Genre-Agnostic Core Substrate
    details: Core crates (shardspan-core, shardspan-node, shardspan-director, shardspan-gateway, shardspan-storage, shardspan-schema) contain zero hardcoded RPG or genre assumptions. Mechanics live in decoupled GameplayPlugin modules.
  - title: Strict 20 Hz Server Authority
    details: Fixed-step simulation loop validates kinematic boundaries, RFC 1982 sequence continuity, and server monotonic Δt to eliminate speed hacks, teleportation, and time banking.
  - title: Single shardspan-schema Rust/WASM Codec
    details: One 0x4D4D binary wire protocol compiled natively for Rust servers and to WebAssembly (shardspan-client-wasm) for Three.js browser clients — zero duplicated serialization code.
  - title: Production SQL & ACID Trading
    details: Dual-engine PostgreSQL and SQLite persistence with write-behind coalesced snapshots, 2PC container transfers, and deadlock-free ACID player-to-player trading.
---

<div id="benchmarks" class="landing-section">
  <span class="section-eyebrow">Engineering Proof Points</span>
  <h2>Built for Studio CTOs & Distributed Systems Teams</h2>
  <p class="section-lead">
    Every distributed systems bottleneck in multiplayer game backends — bandwidth explosion, cross-shard duplication, node crashes, and corporate UDP firewalls — is solved in the core substrate.
  </p>

  <div class="metrics-grid">
    <div class="metric-card">
      <div class="metric-value">88.05%</div>
      <div class="metric-label">Bandwidth Egress Reduction</div>
      <div class="metric-desc">
        LEB128 varints, sub-byte bit-packing, fixed-point quantization (1/128m resolution), and baseline acknowledgements under dense 1,000-entity clusters.
      </div>
    </div>
    <div class="metric-card">
      <div class="metric-value">3.5s</div>
      <div class="metric-label">Autonomous Orphan Failover</div>
      <div class="metric-desc">
        Cluster Director heartbeat aggregation detects dead simulation nodes and reassigns orphaned 3D octree partitions automatically.
      </div>
    </div>
    <div class="metric-card">
      <div class="metric-value">Zero-Dup</div>
      <div class="metric-label">2PC Cross-Node Live Migration</div>
      <div class="metric-desc">
        Two-Phase Migration Protocol transfers entity authority across spatial partition boundaries with input freeze leases and dynamic gateway route invalidation.
      </div>
    </div>
    <div class="metric-card">
      <div class="metric-value">H3 + :8443</div>
      <div class="metric-label">WebTransport + WSS Fallback</div>
      <div class="metric-desc">
        Browser clients connect over HTTP/3 WebTransport (:4433/udp) and automatically fall back to WebSocket/TLS (:8443/tcp) on UDP-restricted networks via one <code>shardspan-schema</code> codec.
      </div>
    </div>
  </div>
</div>

<div id="explorers" class="landing-section">
  <span class="section-eyebrow">Interactive Architecture Explorers</span>
  <h2>Inspect 2PC Migration &amp; 0x4D4D Wire Compression Live</h2>
  <p class="section-lead">
    Step through the 20 Hz simulation tick and Two-Phase Live Entity Migration across 3D Octree partitions, or model real-time egress savings under dense 1,000-entity clusters.
  </p>

  <MigrationVisualizer />
  <BandwidthExplorer />
</div>

<div id="platform" class="landing-section">
  <span class="section-eyebrow">Architecture</span>
  <h2>Generalized Primitives, Not Hardcoded Tropes</h2>
  <p class="section-lead">
    Instead of baking fantasy combat or voxel arrays into the network and storage layers, Shardspan exposes mathematical and distributed substrates that any game cartridge can compose.
  </p>

| Core Crate | Responsibility | Genre Assumptions |
| :--- | :--- | :--- |
| `shardspan-core` | Generational 64-bit GUIDs, dynamic ECS `ComponentStore`, Sparse 3D Octree, `CollisionWorld` | **Zero** |
| `shardspan-schema` | `0x4D4D` binary framing, LEB128 varints, bit-packed codecs, gRPC cluster schemas | **Zero** |
| `shardspan-node` | 20 Hz authoritative simulation loop, kinematic anti-cheat, AoI, 2PC live migration | **Zero** |
| `shardspan-director` | Global octree spatial balancing, node registration, 3.5s orphan partition failover | **Zero** |
| `shardspan-gateway` | HTTP/3 WebTransport, `:8443` WSS fallback, QUIC UDP, TCP, lock-free `DashMap` routing | **Zero** |
| `shardspan-storage` | Dual PostgreSQL/SQLite persistence, 2PC containers, ACID trade/escrow, write-behind snapshots | **Zero** |
| `shardspan-client-wasm` | Pure Rust WebAssembly leaf crate for browser delta/voxel decoding & Hermite/LERP smoothing | **Zero** |

</div>

<div id="dual-game-proof" class="landing-section">
  <span class="section-eyebrow">Dual-Game Proof</span>
  <h2>Two Radically Different MMOs. One Identical Engine.</h2>
  <p class="section-lead">
    To prove our core crates are genuinely genre-agnostic, the repository builds and deploys two completely different multiplayer games on the exact same cluster binaries and shared economy plugins (<code>InventoryPlugin</code> &amp; <code>TradePlugin</code>).
  </p>

  <div class="dual-game-grid">
    <div class="game-card">
      <span class="game-badge">shardspan-village-node · ?game=village</span>
      <h3>Medieval Village &amp; Barter RPG</h3>
      <ul>
        <li><strong>Kinematics</strong>: <code>MotionMode::DiscreteGround</code> (2D XZ movement + orbit camera)</li>
        <li><strong>Exclusive Plugins</strong>: <code>VillagePlugin</code> (<code>0x02</code>), <code>NpcMovementPlugin</code></li>
        <li><strong>Gameplay</strong>: Grounded cobblestone plaza with patrolling artisans (<em>Blacksmith Ilmari</em>, <em>Herbalist Aino</em>, <em>Elder Väinö</em>), NPC barter recipes, and atomic two-player gold/item trading.</li>
        <li><strong>Kubernetes Overlay</strong>: <code>k8s/overlays/game-village/</code></li>
      </ul>
    </div>
    <div class="game-card">
      <span class="game-badge">shardspan-asteroid-node · ?game=asteroid</span>
      <h3>6DoF Voxel Asteroid Miners</h3>
      <ul>
        <li><strong>Kinematics</strong>: <code>MotionMode::Newtonian6DoF</code> (3D XYZ zero-G thrusters)</li>
        <li><strong>Exclusive Plugins</strong>: <code>VoxelTerrainPlugin</code> (<code>0x00A0</code>), <code>CombatPlugin</code>, <code>AsteroidMiningPlugin</code> (<code>0x03</code>)</li>
        <li><strong>Gameplay</strong>: Carve destructible <code>16×16×16</code> palette voxel asteroids (Titanium, Solar Gold, Void Crystal), fight PvP laser dogfights with full-loot drops, and bank cargo at the Home Orbital Station.</li>
        <li><strong>Kubernetes Overlay</strong>: <code>k8s/overlays/game-asteroid/</code></li>
      </ul>
    </div>
  </div>
</div>

<div id="live-demo" class="landing-section">
  <span class="section-eyebrow">Play Live Demo</span>
  <h2>Launch the 3D Web Visual Inspector in 60 Seconds</h2>
  <p class="section-lead">
    Run the full distributed cluster locally — Director, multi-node simulation, Edge Gateway (WebTransport + WSS), and the Three.js + Rust/WASM browser client — with a single command.
  </p>

```bash
# Clone and boot the full distributed stack via Docker Compose
git clone https://github.com/Jakousa/shardspan.git
cd shardspan
docker compose up -d
```

  <p class="section-lead" style="margin-top: 1rem;">
    Open <strong>http://localhost:3000/?game=village</strong> for Medieval Village RPG or <strong>http://localhost:3000/?game=asteroid</strong> for 6DoF Voxel Asteroid Miners.
  </p>
</div>

<div id="quickstart" class="landing-section">
  <span class="section-eyebrow">Developer Quickstart</span>
  <h2>Native Rust Cluster &amp; Kubernetes Workflows</h2>

```bash
# Option A: Single-command native Rust cluster + Vite HMR dev server
./scripts/dev-local.sh asteroid   # or: village | both

# Option B: Provision local k3d Kubernetes cluster, loadtest 1,000 bots, and run chaos failover
./scripts/cluster.sh all
./scripts/cluster.sh loadtest 1000 10 hotspot
./scripts/cluster.sh chaos
```

  <div class="cta-banner">
    <h3>Ready to build on a genre-agnostic Rust MMO substrate?</h3>
    <p>
      Explore the crate architecture, <code>0x4D4D</code> binary wire protocol, and dual-game plugin authoring guides in the Developer Docs Portal.
    </p>
    <div class="cta-actions">
      <a class="cta-btn cta-btn-primary" href="#live-demo">Play Live Demo</a>
      <a class="cta-btn cta-btn-secondary" href="#quickstart">Quickstart</a>
      <a class="cta-btn cta-btn-secondary" href="/docs/">Read Developer Docs</a>
    </div>
  </div>
</div>
