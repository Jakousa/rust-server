<script setup>
import { computed, onMounted, onUnmounted, ref } from 'vue'

const PHASES = [
  {
    id: 0,
    short: '1. 20 Hz Sim (Node A)',
    title: 'Steady State — 20 Hz Authority on Node A',
    description:
      'Entity 0x0042 moves inside Node A’s 3D Octree partition (x < 0m). Edge Gateway routes 0x0001 Movement packets via its lock-free DashMap. Because the entity is near the partition boundary, Node B receives 10 Hz Boundary Ghost snapshots.',
    authority: 'Node A',
    gatewayRoute: 'Node A',
    ghostState: '10 Hz Sync -> Node B',
    leaseActive: false,
    entityX: 165,
    ghostActive: true,
    ghostNode: 'B',
    packetFlow: 'client-to-a',
    grpcFlow: 'ghost-a-to-b',
    routeSwapping: false
  },
  {
    id: 1,
    short: '2. Boundary +1.0m',
    title: 'Hysteresis Margin Crossed (x = +1.05m)',
    description:
      'Entity crosses x = 0m plus the 1.0m hysteresis margin into Node B’s Octree domain. Hysteresis prevents ping-pong migration oscillations along partition seams. Node A’s MigrationCoordinator initiates 2-Phase Live Migration.',
    authority: 'Node A',
    gatewayRoute: 'Node A',
    ghostState: '10 Hz Ghost Ready',
    leaseActive: false,
    entityX: 256,
    ghostActive: true,
    ghostNode: 'B',
    packetFlow: 'client-to-a',
    grpcFlow: 'ghost-a-to-b',
    routeSwapping: false
  },
  {
    id: 2,
    short: '3. Freeze Lease & Phase 1',
    title: 'Phase 1 — Input Freeze Lease & gRPC MigrateEntity',
    description:
      'Node A acquires a Migration Lease, buffering incoming client inputs instead of dropping them. Packed ECS ComponentStore state is sent via gRPC MigrateEntity to Node B, promoting the 10 Hz Boundary Ghost into a full authoritative entity.',
    authority: 'Frozen (Lease)',
    gatewayRoute: 'Node A (Buffered)',
    ghostState: 'Promoted to ECS',
    leaseActive: true,
    entityX: 266,
    ghostActive: false,
    ghostNode: 'B',
    packetFlow: 'client-buffered',
    grpcFlow: 'migrate-a-to-b',
    routeSwapping: false
  },
  {
    id: 3,
    short: '4. Atomic Route Swap',
    title: 'Phase 2 — MigrationAck & Atomic Gateway Invalidation',
    description:
      'Node B acknowledges ingestion (MigrationAck). Node A invokes UpdateRoute(SessionID, Node B) on the Edge Gateway, atomically swapping the DashMap routing entry and invalidating the stale Node A route with zero client disconnect.',
    authority: 'Node B (Pending)',
    gatewayRoute: 'Atomic Swap -> Node B',
    ghostState: 'Authoritative on B',
    leaseActive: true,
    entityX: 274,
    ghostActive: false,
    ghostNode: 'A',
    packetFlow: 'route-swap',
    grpcFlow: 'ack-b-to-a',
    routeSwapping: true
  },
  {
    id: 4,
    short: '5. Tombstone & Release',
    title: 'Tombstone Donor & Release Migration Lease',
    description:
      'Node A synchronizes the session route cache, tombstones and removes the entity from Node A’s Octree, and drops the Migration Lease. Buffered inputs drain on Node B with zero entity duplication.',
    authority: 'Node B',
    gatewayRoute: 'Node B',
    ghostState: '10 Hz Sync -> Node A',
    leaseActive: false,
    entityX: 290,
    ghostActive: true,
    ghostNode: 'A',
    packetFlow: 'client-to-b',
    grpcFlow: 'ghost-b-to-a',
    routeSwapping: false
  },
  {
    id: 5,
    short: '6. 20 Hz Sim (Node B)',
    title: 'Steady State — Seamless 20 Hz Authority on Node B',
    description:
      'Client continues streaming 0x0001 Movement packets seamlessly. Edge Gateway forwards directly to Node B’s 20 Hz loop, while Node A maintains a 10 Hz Boundary Ghost until the entity moves deeper into Node B’s partition.',
    authority: 'Node B',
    gatewayRoute: 'Node B',
    ghostState: '10 Hz Sync -> Node A',
    leaseActive: false,
    entityX: 332,
    ghostActive: true,
    ghostNode: 'A',
    packetFlow: 'client-to-b',
    grpcFlow: 'ghost-b-to-a',
    routeSwapping: false
  }
]

const currentStep = ref(0)
const isPlaying = ref(false)
const tickCounter = ref(1042)
let timerId = null

const phase = computed(() => PHASES[currentStep.value])

function nextStep() {
  currentStep.value = (currentStep.value + 1) % PHASES.length
  tickCounter.value += 1
}

function selectStep(idx) {
  currentStep.value = idx
  tickCounter.value += 1
}

function togglePlay() {
  if (isPlaying.value) {
    stopTimer()
  } else {
    isPlaying.value = true
    timerId = setInterval(() => {
      nextStep()
    }, 1900)
  }
}

function stopTimer() {
  isPlaying.value = false
  if (timerId !== null) {
    clearInterval(timerId)
    timerId = null
  }
}

function reset() {
  stopTimer()
  currentStep.value = 0
  tickCounter.value = 1042
}

onMounted(() => {
  // Keep initial state paused for deterministic SSR/hydration, user can Play or Step immediately
})

onUnmounted(() => {
  stopTimer()
})
</script>

<template>
  <div class="mv-card" role="region" aria-label="Interactive 20 Hz Tick and 2-Phase Live Entity Migration Explorer">
    <div class="mv-header">
      <div>
        <span class="mv-eyebrow">Interactive Protocol Explorer · 20 Hz / 50ms Tick</span>
        <h3 class="mv-title">2-Phase Live Entity Migration &amp; Octree Authority</h3>
      </div>
      <div class="mv-controls">
        <button type="button" class="mv-btn mv-btn-primary" @click="togglePlay">
          {{ isPlaying ? 'Pause' : 'Play' }}
        </button>
        <button type="button" class="mv-btn" @click="nextStep">Step</button>
        <button type="button" class="mv-btn" @click="reset">Reset</button>
      </div>
    </div>

    <div class="mv-stepper" role="tablist" aria-label="Migration phases">
      <button
        v-for="item in PHASES"
        :key="item.id"
        type="button"
        role="tab"
        :aria-selected="currentStep === item.id"
        class="mv-step-pill"
        :class="{ active: currentStep === item.id, completed: currentStep > item.id }"
        @click="selectStep(item.id)"
      >
        {{ item.short }}
      </button>
    </div>

    <div class="mv-stage">
      <svg
        class="mv-svg"
        viewBox="0 0 680 280"
        role="img"
        aria-label="Diagram of Client, Edge Gateway, Node A Octree Partition, and Node B Octree Partition"
      >
        <defs>
          <marker id="mv-arrow-brand" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
            <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--vp-c-brand-1)" />
          </marker>
          <marker id="mv-arrow-muted" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
            <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--vp-c-text-3)" />
          </marker>
          <marker id="mv-arrow-teal" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
            <path d="M 0 1 L 10 5 L 0 9 z" fill="#10b981" />
          </marker>
        </defs>

        <!-- Top row: Client + Edge Gateway -->
        <rect x="24" y="18" width="136" height="58" rx="10" class="mv-box" />
        <text x="92" y="42" text-anchor="middle" class="mv-svg-title">Client Session</text>
        <text x="92" y="60" text-anchor="middle" class="mv-svg-sub">0x0001 Movement (20 Hz)</text>

        <rect
          x="248"
          y="16"
          width="196"
          height="62"
          rx="10"
          class="mv-box"
          :class="{ 'mv-box-highlight': phase.routeSwapping }"
        />
        <text x="346" y="38" text-anchor="middle" class="mv-svg-title">Edge Gateway (DashMap)</text>
        <text x="346" y="56" text-anchor="middle" class="mv-svg-mono">
          Route: {{ phase.gatewayRoute }}
        </text>

        <!-- Client -> Gateway link -->
        <line
          x1="160"
          y1="47"
          x2="244"
          y2="47"
          class="mv-link-active"
          marker-end="url(#mv-arrow-brand)"
        />

        <!-- Gateway -> Node A link -->
        <path
          d="M 300 78 L 175 114"
          :class="phase.packetFlow === 'client-to-a' || phase.packetFlow === 'client-buffered' ? 'mv-link-active' : 'mv-link-idle'"
          :marker-end="phase.packetFlow === 'client-to-a' || phase.packetFlow === 'client-buffered' ? 'url(#mv-arrow-brand)' : 'url(#mv-arrow-muted)'"
        />

        <!-- Gateway -> Node B link -->
        <path
          d="M 392 78 L 505 114"
          :class="phase.packetFlow === 'client-to-b' || phase.packetFlow === 'route-swap' ? 'mv-link-teal' : 'mv-link-idle'"
          :marker-end="phase.packetFlow === 'client-to-b' || phase.packetFlow === 'route-swap' ? 'url(#mv-arrow-teal)' : 'url(#mv-arrow-muted)'"
        />

        <!-- Octree Partition A -->
        <rect
          x="32"
          y="116"
          width="210"
          height="142"
          rx="12"
          class="mv-partition"
          :class="{ 'mv-partition-active': phase.authority === 'Node A' }"
        />
        <!-- 3D Octree inner wireframe hint -->
        <rect x="48" y="148" width="178" height="92" rx="6" class="mv-octree-wire" />
        <line x1="137" y1="148" x2="137" y2="240" class="mv-octree-wire" />
        <line x1="48" y1="194" x2="226" y2="194" class="mv-octree-wire" />
        <text x="48" y="137" class="mv-svg-title">Node A · Octree [-128, 0)</text>

        <!-- Octree Partition B -->
        <rect
          x="242"
          y="116"
          width="406"
          height="142"
          rx="12"
          class="mv-partition mv-partition-b"
          :class="{ 'mv-partition-active-b': phase.authority.startsWith('Node B') }"
        />
        <rect x="262" y="148" width="370" height="92" rx="6" class="mv-octree-wire" />
        <line x1="447" y1="148" x2="447" y2="240" class="mv-octree-wire" />
        <line x1="262" y1="194" x2="632" y2="194" class="mv-octree-wire" />
        <text x="272" y="137" class="mv-svg-title">Node B · Octree [0, +128]</text>

        <!-- Partition Seam (x = 0) & Hysteresis Margin (+1.0m) -->
        <line x1="242" y1="112" x2="242" y2="264" class="mv-seam" />
        <line x1="262" y1="112" x2="262" y2="264" class="mv-hysteresis" />
        <text x="242" y="106" text-anchor="middle" class="mv-svg-micro">x=0m | +1.0m</text>

        <!-- Boundary Ghost (10 Hz) -->
        <g v-if="phase.ghostActive">
          <circle
            :cx="phase.ghostNode === 'B' ? 285 : 210"
            cy="194"
            r="13"
            class="mv-ghost-circle"
          />
          <text
            :x="phase.ghostNode === 'B' ? 285 : 210"
            y="220"
            text-anchor="middle"
            class="mv-svg-micro"
          >
            10 Hz Ghost
          </text>
        </g>

        <!-- Authoritative Entity -->
        <g class="mv-entity-group" :style="{ transform: `translateX(${phase.entityX}px)` }">
          <circle
            cx="0"
            cy="194"
            r="15"
            class="mv-entity-circle"
            :class="{
              'mv-entity-frozen': phase.leaseActive,
              'mv-entity-b': phase.authority.startsWith('Node B') && !phase.leaseActive
            }"
          />
          <text x="0" y="198" text-anchor="middle" class="mv-entity-id">0x42</text>
          <text v-if="phase.leaseActive" x="0" y="172" text-anchor="middle" class="mv-lease-tag">
            LEASE LOCK
          </text>
        </g>

        <!-- Cross-Node gRPC Flow Badge -->
        <rect x="462" y="18" width="194" height="58" rx="10" class="mv-box" />
        <text x="559" y="40" text-anchor="middle" class="mv-svg-title">Cluster gRPC Channel</text>
        <text x="559" y="58" text-anchor="middle" class="mv-svg-mono">
          {{
            phase.grpcFlow === 'migrate-a-to-b'
              ? 'MigrateEntity(ECS)'
              : phase.grpcFlow === 'ack-b-to-a'
                ? 'MigrationAck(OK)'
                : phase.grpcFlow === 'ghost-b-to-a'
                  ? 'GhostSync 10 Hz (B->A)'
                  : 'GhostSync 10 Hz (A->B)'
          }}
        </text>
      </svg>
    </div>

    <div class="mv-details">
      <div class="mv-phase-copy">
        <div class="mv-phase-badge">
          Tick #{{ tickCounter }} · 50ms Budget · Step {{ currentStep + 1 }}/{{ PHASES.length }}
        </div>
        <h4>{{ phase.title }}</h4>
        <p>{{ phase.description }}</p>
      </div>

      <div class="mv-telemetry">
        <div class="mv-stat">
          <span class="mv-stat-label">Authoritative Node</span>
          <span class="mv-stat-val">{{ phase.authority }}</span>
        </div>
        <div class="mv-stat">
          <span class="mv-stat-label">Gateway DashMap</span>
          <span class="mv-stat-val">{{ phase.gatewayRoute }}</span>
        </div>
        <div class="mv-stat">
          <span class="mv-stat-label">Boundary Ghost</span>
          <span class="mv-stat-val">{{ phase.ghostState }}</span>
        </div>
        <div class="mv-stat">
          <span class="mv-stat-label">Input Freeze Lease</span>
          <span class="mv-stat-val">{{ phase.leaseActive ? 'Active (Buffering)' : 'Released' }}</span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mv-card {
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  border-radius: 14px;
  padding: 1.5rem;
  margin: 1.5rem 0;
}

.mv-header {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: flex-start;
  gap: 1rem;
  margin-bottom: 1rem;
}

.mv-eyebrow {
  display: block;
  font-size: 0.75rem;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--vp-c-brand-1);
  margin-bottom: 0.25rem;
}

.mv-title {
  margin: 0 !important;
  font-size: 1.2rem;
  border: none !important;
  padding: 0 !important;
}

.mv-controls {
  display: flex;
  gap: 0.5rem;
  flex-wrap: wrap;
}

.mv-btn {
  padding: 0.4rem 0.9rem;
  border-radius: 8px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg);
  color: var(--vp-c-text-1);
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
  transition: border-color 0.15s ease, background-color 0.15s ease;
}

.mv-btn:hover {
  border-color: var(--vp-c-brand-1);
}

.mv-btn-primary {
  background: var(--vp-c-brand-1);
  border-color: var(--vp-c-brand-1);
  color: #ffffff;
}

.mv-btn-primary:hover {
  background: var(--vp-c-brand-2);
  border-color: var(--vp-c-brand-2);
}

.mv-stepper {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(120px, 1fr));
  gap: 0.45rem;
  margin-bottom: 1rem;
}

.mv-step-pill {
  padding: 0.45rem 0.55rem;
  border-radius: 8px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg);
  color: var(--vp-c-text-2);
  font-size: 0.76rem;
  font-weight: 600;
  text-align: left;
  cursor: pointer;
  transition: all 0.15s ease;
}

.mv-step-pill.active {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.mv-step-pill.completed {
  border-color: rgba(16, 185, 129, 0.45);
  color: var(--vp-c-text-1);
}

.mv-stage {
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 10px;
  padding: 0.75rem;
  overflow: hidden;
}

.mv-svg {
  width: 100%;
  height: auto;
  display: block;
}

.mv-box {
  fill: var(--vp-c-bg-soft);
  stroke: var(--vp-c-divider);
  stroke-width: 1.5;
}

.mv-box-highlight {
  stroke: var(--vp-c-brand-1);
  stroke-width: 2;
}

.mv-partition {
  fill: var(--vp-c-bg-soft);
  stroke: var(--vp-c-divider);
  stroke-width: 1.5;
}

.mv-partition-active {
  stroke: var(--vp-c-brand-1);
  stroke-width: 2;
}

.mv-partition-active-b {
  stroke: #10b981;
  stroke-width: 2;
}

.mv-octree-wire {
  fill: none;
  stroke: var(--vp-c-divider);
  stroke-width: 1;
  stroke-dasharray: 3 3;
}

.mv-seam {
  stroke: var(--vp-c-text-2);
  stroke-width: 1.5;
}

.mv-hysteresis {
  stroke: #f59e0b;
  stroke-width: 1.5;
  stroke-dasharray: 4 3;
}

.mv-link-active {
  fill: none;
  stroke: var(--vp-c-brand-1);
  stroke-width: 2.2;
}

.mv-link-teal {
  fill: none;
  stroke: #10b981;
  stroke-width: 2.2;
}

.mv-link-idle {
  fill: none;
  stroke: var(--vp-c-divider);
  stroke-width: 1.5;
  stroke-dasharray: 4 4;
}

.mv-entity-group {
  transition: transform 0.55s cubic-bezier(0.22, 1, 0.36, 1);
}

.mv-entity-circle {
  fill: var(--vp-c-brand-1);
  stroke: #ffffff;
  stroke-width: 2;
}

.mv-entity-frozen {
  fill: #f59e0b;
  stroke-dasharray: 3 2;
}

.mv-entity-b {
  fill: #10b981;
}

.mv-entity-id {
  fill: #ffffff;
  font-size: 9px;
  font-weight: 700;
  font-family: var(--vp-font-family-mono);
}

.mv-ghost-circle {
  fill: none;
  stroke: var(--vp-c-text-2);
  stroke-width: 1.8;
  stroke-dasharray: 3 3;
}

.mv-lease-tag {
  fill: #f59e0b;
  font-size: 9px;
  font-weight: 700;
  font-family: var(--vp-font-family-mono);
}

.mv-svg-title {
  fill: var(--vp-c-text-1);
  font-size: 11px;
  font-weight: 700;
}

.mv-svg-sub {
  fill: var(--vp-c-text-2);
  font-size: 9.5px;
}

.mv-svg-mono {
  fill: var(--vp-c-brand-1);
  font-size: 10px;
  font-weight: 600;
  font-family: var(--vp-font-family-mono);
}

.mv-svg-micro {
  fill: var(--vp-c-text-2);
  font-size: 9px;
  font-family: var(--vp-font-family-mono);
}

.mv-details {
  display: grid;
  grid-template-columns: 1.4fr 1fr;
  gap: 1.25rem;
  margin-top: 1rem;
  align-items: start;
}

@media (max-width: 768px) {
  .mv-details {
    grid-template-columns: 1fr;
  }
}

.mv-phase-badge {
  display: inline-block;
  font-size: 0.75rem;
  font-family: var(--vp-font-family-mono);
  font-weight: 600;
  color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  padding: 0.2rem 0.55rem;
  border-radius: 6px;
  margin-bottom: 0.5rem;
}

.mv-phase-copy h4 {
  margin: 0 0 0.35rem;
  font-size: 1rem;
}

.mv-phase-copy p {
  margin: 0;
  font-size: 0.9rem;
  color: var(--vp-c-text-2);
  line-height: 1.55;
}

.mv-telemetry {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0.65rem;
}

.mv-stat {
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 8px;
  padding: 0.6rem 0.75rem;
  display: flex;
  flex-direction: column;
  gap: 0.2rem;
}

.mv-stat-label {
  font-size: 0.72rem;
  color: var(--vp-c-text-2);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.mv-stat-val {
  font-size: 0.85rem;
  font-weight: 700;
  font-family: var(--vp-font-family-mono);
  color: var(--vp-c-text-1);
}
</style>
