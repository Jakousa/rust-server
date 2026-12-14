<script setup>
import { computed, ref } from 'vue'

const TICK_RATES = [10, 20, 30, 60]
const ENTITY_PRESETS = [10, 100, 500, 1000]

// 0x4D4D framing (8B) + EntityState 0x0005 fixed payload (60B) = 68B per entity
const UNCOMPRESSED_ENTITY_BYTES = 68
// Amortized EntityDeltaState (0x0009) under dense cluster baseline acks: 88.05% reduction
const DELTA_COMPRESSION_SAVINGS = 0.8805
const COMPRESSED_ENTITY_BYTES = UNCOMPRESSED_ENTITY_BYTES * (1 - DELTA_COMPRESSION_SAVINGS)
const BATCH_HEADER_BYTES = 8

const entityCount = ref(500)
const tickRateHz = ref(20)

const uncompressedBytesPerTick = computed(() => entityCount.value * UNCOMPRESSED_ENTITY_BYTES)
const compressedBytesPerTick = computed(() =>
  Math.round(BATCH_HEADER_BYTES + entityCount.value * COMPRESSED_ENTITY_BYTES)
)

const uncompressedKbps = computed(() => (uncompressedBytesPerTick.value * tickRateHz.value * 8) / 1000)
const compressedKbps = computed(() => (compressedBytesPerTick.value * tickRateHz.value * 8) / 1000)
const savedKbps = computed(() => Math.max(0, uncompressedKbps.value - compressedKbps.value))

const effectiveSavingsPct = computed(() => {
  if (uncompressedBytesPerTick.value === 0) return '0.00'
  return (((uncompressedBytesPerTick.value - compressedBytesPerTick.value) / uncompressedBytesPerTick.value) * 100).toFixed(2)
})

const compressedWidthPct = computed(() => {
  if (uncompressedKbps.value === 0) return 0
  return Math.max(4, Math.min(100, (compressedKbps.value / uncompressedKbps.value) * 100))
})

function formatRate(kbps) {
  if (kbps >= 1000) {
    return `${(kbps / 1000).toFixed(2)} Mbps`
  }
  return `${kbps.toFixed(1)} kbps`
}

function formatBytes(bytes) {
  if (bytes >= 1024) {
    return `${(bytes / 1024).toFixed(2)} KiB`
  }
  return `${bytes} B`
}
</script>

<template>
  <div class="bw-card" role="region" aria-label="Interactive 0x4D4D Bandwidth Compression Explorer">
    <div class="bw-header">
      <div>
        <span class="bw-eyebrow">Interactive Wire Protocol Calculator · 0x4D4D Codec</span>
        <h3 class="bw-title">LEB128 &amp; Bit-Packed Delta Compression Explorer</h3>
      </div>
      <div class="bw-savings-badge">
        <span class="bw-savings-num">88.05%</span>
        <span class="bw-savings-label">Benchmark Egress Savings</span>
      </div>
    </div>

    <div class="bw-controls">
      <div class="bw-control-group">
        <div class="bw-label-row">
          <label for="bw-entity-slider" class="bw-label">
            Nearby Entities in AoI: <strong>{{ entityCount.toLocaleString() }}</strong>
          </label>
          <div class="bw-presets">
            <button
              v-for="preset in ENTITY_PRESETS"
              :key="preset"
              type="button"
              class="bw-chip"
              :class="{ active: entityCount === preset }"
              @click="entityCount = preset"
            >
              {{ preset.toLocaleString() }}
            </button>
          </div>
        </div>
        <input
          id="bw-entity-slider"
          v-model.number="entityCount"
          type="range"
          min="10"
          max="1000"
          step="10"
          class="bw-slider"
        />
        <div class="bw-scale">
          <span>10 entities</span>
          <span>250</span>
          <span>500</span>
          <span>750</span>
          <span>1,000 entities</span>
        </div>
      </div>

      <div class="bw-control-group">
        <span class="bw-label">Simulation Tick Rate</span>
        <div class="bw-tick-pills" role="group" aria-label="Simulation tick rate">
          <button
            v-for="hz in TICK_RATES"
            :key="hz"
            type="button"
            class="bw-tick-btn"
            :class="{ active: tickRateHz === hz }"
            @click="tickRateHz = hz"
          >
            {{ hz }} Hz
            <span v-if="hz === 20" class="bw-default-tag">Default</span>
          </button>
        </div>
      </div>
    </div>

    <div class="bw-comparison">
      <div class="bw-bar-block">
        <div class="bw-bar-meta">
          <span>Uncompressed <code>EntityState</code> (<code>0x0005</code> · 68 B/entity)</span>
          <strong class="bw-mono">{{ formatRate(uncompressedKbps) }}</strong>
        </div>
        <div class="bw-track">
          <div class="bw-fill bw-fill-raw" style="width: 100%"></div>
        </div>
        <div class="bw-submeta">{{ formatBytes(uncompressedBytesPerTick) }} / tick</div>
      </div>

      <div class="bw-bar-block">
        <div class="bw-bar-meta">
          <span><code>0x4D4D</code> Bit-Packed LEB128 Delta (<code>EntityDeltaBatch</code> <code>0x0009</code>)</span>
          <strong class="bw-mono bw-brand">{{ formatRate(compressedKbps) }}</strong>
        </div>
        <div class="bw-track">
          <div class="bw-fill bw-fill-delta" :style="{ width: `${compressedWidthPct}%` }"></div>
        </div>
        <div class="bw-submeta">
          {{ formatBytes(compressedBytesPerTick) }} / tick · {{ effectiveSavingsPct }}% reduction
        </div>
      </div>
    </div>

    <div class="bw-metrics-row">
      <div class="bw-metric">
        <span class="bw-metric-label">Per-Client Egress Saved</span>
        <span class="bw-metric-val bw-brand">{{ formatRate(savedKbps) }}</span>
      </div>
      <div class="bw-metric">
        <span class="bw-metric-label">100 Concurrent Clients Saved</span>
        <span class="bw-metric-val">{{ formatRate(savedKbps * 100) }}</span>
      </div>
      <div class="bw-metric">
        <span class="bw-metric-label">Position Quantization</span>
        <span class="bw-metric-val">1/128 m (~7.8 mm)</span>
      </div>
      <div class="bw-metric">
        <span class="bw-metric-label">Angle Packing</span>
        <span class="bw-metric-val">8-bit Yaw / Pitch</span>
      </div>
    </div>

    <div class="bw-techniques">
      <span class="bw-tech-pill">LEB128 Varint IDs</span>
      <span class="bw-tech-pill">u16 Field Bitmasks</span>
      <span class="bw-tech-pill">i16 Fixed-Point Deltas</span>
      <span class="bw-tech-pill">Baseline Ack Suppression</span>
    </div>
  </div>
</template>

<style scoped>
.bw-card {
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  border-radius: 14px;
  padding: 1.5rem;
  margin: 1.5rem 0;
}

.bw-header {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: center;
  gap: 1rem;
  margin-bottom: 1.25rem;
}

.bw-eyebrow {
  display: block;
  font-size: 0.75rem;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--vp-c-brand-1);
  margin-bottom: 0.25rem;
}

.bw-title {
  margin: 0 !important;
  font-size: 1.2rem;
  border: none !important;
  padding: 0 !important;
}

.bw-savings-badge {
  display: flex;
  align-items: baseline;
  gap: 0.5rem;
  background: var(--vp-c-brand-soft);
  border: 1px solid var(--vp-c-brand-1);
  border-radius: 999px;
  padding: 0.35rem 0.9rem;
}

.bw-savings-num {
  font-size: 1.1rem;
  font-weight: 800;
  color: var(--vp-c-brand-1);
  font-variant-numeric: tabular-nums;
}

.bw-savings-label {
  font-size: 0.78rem;
  font-weight: 600;
  color: var(--vp-c-text-1);
}

.bw-controls {
  display: grid;
  grid-template-columns: 1.4fr 1fr;
  gap: 1.25rem;
  margin-bottom: 1.25rem;
}

@media (max-width: 768px) {
  .bw-controls {
    grid-template-columns: 1fr;
  }
}

.bw-control-group {
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 10px;
  padding: 0.9rem 1rem;
}

.bw-label-row {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: center;
  gap: 0.5rem;
  margin-bottom: 0.65rem;
}

.bw-label {
  font-size: 0.88rem;
  color: var(--vp-c-text-2);
}

.bw-label strong {
  color: var(--vp-c-text-1);
  font-variant-numeric: tabular-nums;
}

.bw-presets {
  display: flex;
  gap: 0.35rem;
}

.bw-chip {
  padding: 0.15rem 0.5rem;
  font-size: 0.75rem;
  font-weight: 600;
  border-radius: 6px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg-soft);
  color: var(--vp-c-text-2);
  cursor: pointer;
}

.bw-chip.active {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.bw-slider {
  width: 100%;
  accent-color: var(--vp-c-brand-1);
  cursor: pointer;
}

.bw-scale {
  display: flex;
  justify-content: space-between;
  font-size: 0.72rem;
  color: var(--vp-c-text-2);
  margin-top: 0.25rem;
}

.bw-tick-pills {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 0.45rem;
  margin-top: 0.55rem;
}

.bw-tick-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 0.35rem;
  padding: 0.45rem 0.6rem;
  border-radius: 8px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg-soft);
  color: var(--vp-c-text-1);
  font-size: 0.82rem;
  font-weight: 600;
  cursor: pointer;
}

.bw-tick-btn.active {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.bw-default-tag {
  font-size: 0.68rem;
  padding: 0.08rem 0.35rem;
  border-radius: 4px;
  background: var(--vp-c-brand-1);
  color: #ffffff;
}

.bw-comparison {
  display: flex;
  flex-direction: column;
  gap: 0.9rem;
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 10px;
  padding: 1rem;
  margin-bottom: 1rem;
}

.bw-bar-meta {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: 0.75rem;
  font-size: 0.86rem;
  margin-bottom: 0.4rem;
}

.bw-mono {
  font-family: var(--vp-font-family-mono);
  font-variant-numeric: tabular-nums;
}

.bw-brand {
  color: var(--vp-c-brand-1);
}

.bw-track {
  width: 100%;
  height: 14px;
  border-radius: 999px;
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  overflow: hidden;
}

.bw-fill {
  height: 100%;
  border-radius: 999px;
  transition: width 0.25s ease;
}

.bw-fill-raw {
  background: var(--vp-c-text-3);
}

.bw-fill-delta {
  background: linear-gradient(90deg, var(--vp-c-brand-1), #10b981);
}

.bw-submeta {
  font-size: 0.75rem;
  color: var(--vp-c-text-2);
  font-family: var(--vp-font-family-mono);
  margin-top: 0.25rem;
}

.bw-metrics-row {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 0.65rem;
  margin-bottom: 0.9rem;
}

.bw-metric {
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 8px;
  padding: 0.65rem 0.8rem;
  display: flex;
  flex-direction: column;
  gap: 0.2rem;
}

.bw-metric-label {
  font-size: 0.72rem;
  color: var(--vp-c-text-2);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.bw-metric-val {
  font-size: 0.92rem;
  font-weight: 700;
  font-family: var(--vp-font-family-mono);
}

.bw-techniques {
  display: flex;
  flex-wrap: wrap;
  gap: 0.45rem;
}

.bw-tech-pill {
  font-size: 0.74rem;
  font-family: var(--vp-font-family-mono);
  padding: 0.2rem 0.55rem;
  border-radius: 999px;
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  color: var(--vp-c-text-2);
}
</style>
