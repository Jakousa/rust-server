<script setup>
import { computed, onMounted, ref } from 'vue'
import { withBase } from 'vitepress'
import bundledBenchmarks from '../../../public/benchmarks/latest.json'

const data = ref(bundledBenchmarks)
const selectedScenarioId = ref(bundledBenchmarks.tick_latency.scenarios[0].id)
const copiedId = ref('')
const jsonFetchStatus = ref('bundled')

onMounted(async () => {
  try {
    const res = await fetch(withBase('/benchmarks/latest.json'))
    if (res.ok) {
      const remote = await res.json()
      if (remote && remote.schema_version) {
        data.value = remote
        jsonFetchStatus.value = 'live'
      }
    }
  } catch {
    // Keep bundled SSR-safe snapshot if offline or static preview
  }
})

const activeScenario = computed(() => {
  return (
    data.value.tick_latency.scenarios.find((s) => s.id === selectedScenarioId.value) ||
    data.value.tick_latency.scenarios[0]
  )
})

const budgetMs = computed(() => data.value.tick_latency.budget_ms || 50.0)
const maxScaleMs = 60.0

function barPct(ms) {
  if (ms === null || ms === undefined) return 0
  return Math.min(100, Math.max(2, (ms / maxScaleMs) * 100))
}

function formatMs(ms) {
  if (ms === null || ms === undefined) return 'n/a'
  return `${ms.toFixed(2)} ms`
}

function formatRate(kbps) {
  if (kbps >= 1000) return `${(kbps / 1000).toFixed(2)} Mbps`
  return `${kbps.toFixed(1)} kbps`
}

function egressBarPct(kbps, maxKbps) {
  if (!maxKbps) return 0
  return Math.min(100, Math.max(3, (kbps / maxKbps) * 100))
}

const maxCurveKbps = computed(() => {
  const curve = data.value.egress_compression.curve
  return curve.length ? curve[curve.length - 1].uncompressed_kbps : 10880
})

const reproCommands = [
  {
    id: 'soak',
    title: 'Deterministic Multi-Node Split, Migration & Failover Suite',
    note: 'Runs JWT bot swarms against GatewayServer + multi-node TickSimulation with delta compression enabled.',
    cmd: 'cargo test -p shardspan-loadtest --test cloud_soak_validation'
  },
  {
    id: 'loadtest',
    title: 'Live k3d / Gateway Bot Swarm Loadtest',
    note: 'Spawns 1,000 synthetic bots against 127.0.0.1:8080 for 10s using hotspot movement.',
    cmd: './scripts/cluster.sh loadtest 1000 10 hotspot'
  },
  {
    id: 'chaos',
    title: 'Autonomous Orphan Failover & Resurrection Chaos Test',
    note: 'Abruptly terminates mmo-node-0 under active load and asserts <= 5s Director + Gateway recovery.',
    cmd: './scripts/chaos.sh'
  },
  {
    id: 'export',
    title: 'Validate & Normalize CI Benchmark JSON Artifact',
    note: 'Verifies schema v1.0.0 invariants and canonical formatting of site/public/benchmarks/latest.json.',
    cmd: 'python3 scripts/export-benchmarks-json.py --check'
  }
]

async function copyCommand(item) {
  try {
    await navigator.clipboard.writeText(item.cmd)
    copiedId.value = item.id
    setTimeout(() => {
      if (copiedId.value === item.id) copiedId.value = ''
    }, 1800)
  } catch {
    copiedId.value = ''
  }
}
</script>

<template>
  <div class="bd-root">
    <!-- Metadata & Artifact Banner -->
    <div class="bd-meta-bar">
      <div class="bd-meta-items">
        <span class="bd-pill">Schema v{{ data.schema_version }}</span>
        <span class="bd-meta-text">
          Target: <code>{{ data.cluster_metadata.target_host }}</code>
        </span>
        <span class="bd-meta-text">
          Image: <code>{{ data.cluster_metadata.image }}</code>
        </span>
        <span class="bd-meta-text">
          Tick Budget: <strong>{{ data.cluster_metadata.tick_rate_hz }} Hz ({{ budgetMs }} ms)</strong>
        </span>
      </div>
      <a
        class="bd-json-link"
        :href="withBase('/benchmarks/latest.json')"
        target="_blank"
        rel="noopener"
      >
        latest.json ({{ jsonFetchStatus }}) ↗
      </a>
    </div>

    <!-- Top KPI Cards -->
    <div class="bd-kpi-grid">
      <div class="bd-kpi-card">
        <div class="bd-kpi-val">87,824/s</div>
        <div class="bd-kpi-label">Peak Measured Recv Pkts/s</div>
        <div class="bd-kpi-sub">120-bot swarm · 47.50 Mbps · 0 conn/auth errors</div>
      </div>
      <div class="bd-kpi-card">
        <div class="bd-kpi-val">2.11 ms</div>
        <div class="bd-kpi-label">Node-0 p99 Tick (65 Bots)</div>
        <div class="bd-kpi-sub">Node-1 p99: 8.57 ms · vs. 50.0 ms 20 Hz budget</div>
      </div>
      <div class="bd-kpi-card">
        <div class="bd-kpi-val">{{ data.egress_compression.reduction_pct }}%</div>
        <div class="bd-kpi-label">Delta-Compression Egress Savings</div>
        <div class="bd-kpi-sub">0x4D4D LEB128 + bit-packed EntityDeltaBatch (0x0009)</div>
      </div>
      <div class="bd-kpi-card">
        <div class="bd-kpi-val">{{ data.chaos_failover.measured_recovery_s }}s</div>
        <div class="bd-kpi-label">Autonomous Orphan Failover</div>
        <div class="bd-kpi-sub">scripts/chaos.sh · SLA &le; {{ data.chaos_failover.max_threshold_s }}s · 0 blackholes</div>
      </div>
    </div>

    <!-- Section 1: shardspan-loadtest Swarm Benchmarks -->
    <section class="bd-panel">
      <div class="bd-panel-head">
        <div>
          <span class="bd-eyebrow">1. Live Cloud k3s Loadtest · TCP :8080</span>
          <h3>shardspan-loadtest Swarm Throughput &amp; RTT Percentiles</h3>
        </div>
        <span class="bd-tag">{{ data.cluster_metadata.movement_profile }}</span>
      </div>

      <div class="bd-table-wrap">
        <table class="bd-table">
          <thead>
            <tr>
              <th>Swarm</th>
              <th>Duration</th>
              <th>Sent (pkts/s)</th>
              <th>Recv (pkts/s)</th>
              <th>Recv Bandwidth</th>
              <th>RTT p50</th>
              <th>RTT p95</th>
              <th>RTT p99</th>
              <th>Conn / Auth Err</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="s in data.loadtest_swarms" :key="s.bots">
              <td><strong>{{ s.bots }} bots</strong></td>
              <td>{{ s.duration_s.toFixed(2) }} s</td>
              <td>{{ s.sent_pkts.toLocaleString() }} ({{ s.sent_pkts_per_s }}/s)</td>
              <td>{{ s.recv_pkts.toLocaleString() }} ({{ s.recv_pkts_per_s.toLocaleString() }}/s)</td>
              <td>{{ formatRate(s.recv_bandwidth_kbps) }}</td>
              <td>{{ s.rtt_ms.p50.toFixed(2) }} ms</td>
              <td>{{ s.rtt_ms.p95.toFixed(2) }} ms</td>
              <td>{{ s.rtt_ms.p99.toFixed(2) }} ms</td>
              <td class="bd-ok">{{ s.conn_errors }} / {{ s.auth_errors }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>

    <!-- Section 2: Tick Latency vs 50ms Budget -->
    <section class="bd-panel">
      <div class="bd-panel-head">
        <div>
          <span class="bd-eyebrow">2. Deterministic 20 Hz Simulation Frame Budget</span>
          <h3>Tick Latency Percentiles vs. {{ budgetMs }} ms Budget</h3>
        </div>
        <div class="bd-tabs" role="tablist" aria-label="Tick latency scenarios">
          <button
            v-for="sc in data.tick_latency.scenarios"
            :key="sc.id"
            type="button"
            class="bd-tab-btn"
            :class="{ active: selectedScenarioId === sc.id }"
            @click="selectedScenarioId = sc.id"
          >
            {{ sc.label }}
          </button>
        </div>
      </div>

      <p v-if="activeScenario.note" class="bd-note">
        <strong>Telemetry Finding:</strong> {{ activeScenario.note }}
      </p>

      <div class="bd-latency-grid">
        <div v-for="n in activeScenario.nodes" :key="n.node" class="bd-node-card">
          <div class="bd-node-header">
            <strong>{{ n.node }}</strong>
            <span class="bd-status-badge" :class="n.within_budget ? 'pass' : 'warn'">
              {{ n.within_budget ? 'Within 50 ms Budget' : 'Exceeds 50 ms Budget' }}
            </span>
          </div>

          <div class="bd-bar-list">
            <div v-if="n.p50_ms !== null" class="bd-bar-row">
              <span class="bd-bar-lbl">p50</span>
              <div class="bd-bar-track">
                <div class="bd-budget-line" :style="{ left: `${(budgetMs / maxScaleMs) * 100}%` }" />
                <div class="bd-bar-fill ok" :style="{ width: `${barPct(n.p50_ms)}%` }" />
              </div>
              <span class="bd-bar-val">{{ formatMs(n.p50_ms) }}</span>
            </div>

            <div v-if="n.p95_ms !== null" class="bd-bar-row">
              <span class="bd-bar-lbl">p95</span>
              <div class="bd-bar-track">
                <div class="bd-budget-line" :style="{ left: `${(budgetMs / maxScaleMs) * 100}%` }" />
                <div class="bd-bar-fill ok" :style="{ width: `${barPct(n.p95_ms)}%` }" />
              </div>
              <span class="bd-bar-val">{{ formatMs(n.p95_ms) }}</span>
            </div>

            <div class="bd-bar-row">
              <span class="bd-bar-lbl">p99</span>
              <div class="bd-bar-track">
                <div class="bd-budget-line" :style="{ left: `${(budgetMs / maxScaleMs) * 100}%` }" />
                <div
                  class="bd-bar-fill"
                  :class="n.p99_ms > budgetMs ? 'over' : 'ok'"
                  :style="{ width: `${barPct(n.p99_ms)}%` }"
                />
              </div>
              <span class="bd-bar-val">{{ formatMs(n.p99_ms) }}</span>
            </div>

            <div class="bd-bar-row">
              <span class="bd-bar-lbl">max</span>
              <div class="bd-bar-track">
                <div class="bd-budget-line" :style="{ left: `${(budgetMs / maxScaleMs) * 100}%` }" />
                <div
                  class="bd-bar-fill"
                  :class="n.max_ms > budgetMs ? 'over' : 'accent'"
                  :style="{ width: `${barPct(n.max_ms)}%` }"
                />
              </div>
              <span class="bd-bar-val">{{ formatMs(n.max_ms) }}</span>
            </div>
          </div>
        </div>
      </div>
      <div class="bd-legend">
        <span>Dashed vertical line = <strong>50.0 ms</strong> (20 Hz simulation tick budget)</span>
      </div>
    </section>

    <!-- Section 3: Delta-Compression Egress Curve -->
    <section class="bd-panel">
      <div class="bd-panel-head">
        <div>
          <span class="bd-eyebrow">3. 0x4D4D Wire Protocol Egress Curve</span>
          <h3>{{ data.egress_compression.reduction_pct }}% Delta-Compression Bandwidth Savings (20 Hz)</h3>
        </div>
        <span class="bd-tag">EntityState 0x0005 vs. EntityDeltaBatch 0x0009</span>
      </div>
      <p class="bd-subcopy">{{ data.egress_compression.protocol_note }}</p>

      <div class="bd-curve-list">
        <div v-for="pt in data.egress_compression.curve" :key="pt.entities_in_aoi" class="bd-curve-row">
          <div class="bd-curve-label">
            <strong>{{ pt.entities_in_aoi }} entities</strong>
            <span class="bd-curve-pct">-{{ pt.effective_reduction_pct.toFixed(2) }}%</span>
          </div>
          <div class="bd-curve-bars">
            <div class="bd-curve-bar-wrap">
              <div
                class="bd-curve-bar raw"
                :style="{ width: `${egressBarPct(pt.uncompressed_kbps, maxCurveKbps)}%` }"
              />
              <span class="bd-curve-num">Raw: {{ formatRate(pt.uncompressed_kbps) }}</span>
            </div>
            <div class="bd-curve-bar-wrap">
              <div
                class="bd-curve-bar delta"
                :style="{ width: `${egressBarPct(pt.compressed_kbps, maxCurveKbps)}%` }"
              />
              <span class="bd-curve-num">Delta: {{ formatRate(pt.compressed_kbps) }}</span>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- Section 4: 2PC Live Migration & Chaos Failover -->
    <div class="bd-two-col">
      <section class="bd-panel">
        <div class="bd-panel-head">
          <div>
            <span class="bd-eyebrow">4. 2PC Migration &amp; Persistence</span>
            <h3>Cross-Node Handover &amp; Flush Latency</h3>
          </div>
        </div>
        <div class="bd-stat-list">
          <div class="bd-stat-row">
            <span>Octree Topology Epochs</span>
            <strong>{{ data.migration_and_persistence.topology_epochs }}</strong>
          </div>
          <div class="bd-stat-row">
            <span>Batch Migrations (Node 1 &harr; Node 0)</span>
            <strong>
              {{ data.migration_and_persistence.batch_migrations_node1_to_node0 }} &rarr; /
              {{ data.migration_and_persistence.batch_migrations_node0_to_node1 }} &larr;
            </strong>
          </div>
          <div class="bd-stat-row">
            <span>Gateway Route Updates (Batch / Total)</span>
            <strong>
              {{ data.migration_and_persistence.gateway_batch_route_updates_total }} /
              {{ data.migration_and_persistence.gateway_route_updates_total }}
            </strong>
          </div>
          <div class="bd-stat-row">
            <span>Write-Behind Flush p50 (Node 0 / Node 1)</span>
            <strong>
              {{ data.migration_and_persistence.write_behind_flush_ms.node_0_p50 }} ms /
              {{ data.migration_and_persistence.write_behind_flush_ms.node_1_p50 }} ms
            </strong>
          </div>
          <div class="bd-stat-row">
            <span>Write-Behind Flush p99 (Node 0 / Node 1)</span>
            <strong>
              {{ data.migration_and_persistence.write_behind_flush_ms.node_0_p99 }} ms /
              {{ data.migration_and_persistence.write_behind_flush_ms.node_1_p99 }} ms
            </strong>
          </div>
          <div class="bd-stat-row">
            <span>Post-Run Dirty Snapshot Queue</span>
            <strong class="bd-ok">{{ data.migration_and_persistence.write_behind_flush_ms.post_run_dirty_queue }}</strong>
          </div>
          <div class="bd-stat-row">
            <span>cloud_soak_validation Suite</span>
            <strong class="bd-ok">
              {{ data.migration_and_persistence.soak_suite.passed }} passed;
              {{ data.migration_and_persistence.soak_suite.failed }} failed
              ({{ data.migration_and_persistence.soak_suite.duration_s }}s)
            </strong>
          </div>
        </div>
      </section>

      <section class="bd-panel">
        <div class="bd-panel-head">
          <div>
            <span class="bd-eyebrow">5. {{ data.chaos_failover.script }}</span>
            <h3>{{ data.chaos_failover.measured_recovery_s }}s Autonomous Failover Timeline</h3>
          </div>
        </div>
        <ol class="bd-timeline">
          <li v-for="step in data.chaos_failover.timeline" :key="step.t_s" class="bd-tl-item">
            <div class="bd-tl-time">t = {{ step.t_s.toFixed(1) }}s</div>
            <div class="bd-tl-body">
              <div class="bd-tl-title">
                <strong>{{ step.phase }}</strong>
                <span class="bd-tl-actor">{{ step.actor }}</span>
              </div>
              <p class="bd-tl-detail">{{ step.detail }}</p>
            </div>
          </li>
        </ol>
      </section>
    </div>

    <!-- Section 6: Cloud Cost per 1,000 CCU -->
    <section class="bd-panel">
      <div class="bd-panel-head">
        <div>
          <span class="bd-eyebrow">6. Infrastructure Economics</span>
          <h3>Cloud Sizing &amp; Cost per 1,000 CCU Breakdown</h3>
        </div>
        <span class="bd-pill">
          ${{ data.cloud_cost_model.per_1000_ccu_estimate.monthly_usd_min }}&ndash;${{
            data.cloud_cost_model.per_1000_ccu_estimate.monthly_usd_max
          }} / mo (1,000 CCU)
        </span>
      </div>

      <div class="bd-table-wrap">
        <table class="bd-table">
          <thead>
            <tr>
              <th>Tier</th>
              <th>CCU Range</th>
              <th>Compute</th>
              <th>Storage</th>
              <th>Example Instance</th>
              <th>Est. Monthly Cost</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="tier in data.cloud_cost_model.tiers" :key="tier.tier">
              <td><strong>{{ tier.tier }}</strong></td>
              <td>{{ tier.ccu_range }}</td>
              <td>{{ tier.vcpu }} vCPU / {{ tier.ram_gb }} GB</td>
              <td>{{ tier.storage_gb }} GB NVMe</td>
              <td>{{ tier.example_instance }}</td>
              <td>${{ tier.monthly_usd_min }}&ndash;${{ tier.monthly_usd_max }} / mo</td>
            </tr>
          </tbody>
        </table>
      </div>

      <div class="bd-cost-callout">
        <div>
          <strong>1,000 CCU Reference Topology:</strong>
          {{ data.cloud_cost_model.per_1000_ccu_estimate.recommended_topology }}
          &mdash;
          <strong>
            ${{ data.cloud_cost_model.per_1000_ccu_estimate.cost_per_ccu_usd_min.toFixed(3) }}&ndash;${{
              data.cloud_cost_model.per_1000_ccu_estimate.cost_per_ccu_usd_max.toFixed(3)
            }} per CCU / month
          </strong>.
        </div>
        <span class="bd-subcopy">{{ data.cloud_cost_model.per_1000_ccu_estimate.methodology }}</span>
      </div>
    </section>

    <!-- Section 7: Copy-Paste Reproduction -->
    <section class="bd-panel">
      <div class="bd-panel-head">
        <div>
          <span class="bd-eyebrow">7. Reproducibility</span>
          <h3>Single-Command Benchmark &amp; Chaos Verification</h3>
        </div>
      </div>
      <div class="bd-repro-grid">
        <div v-for="item in reproCommands" :key="item.id" class="bd-repro-card">
          <div class="bd-repro-top">
            <strong>{{ item.title }}</strong>
            <button type="button" class="bd-copy-btn" @click="copyCommand(item)">
              {{ copiedId === item.id ? 'Copied!' : 'Copy' }}
            </button>
          </div>
          <p class="bd-repro-note">{{ item.note }}</p>
          <pre class="bd-cmd"><code>{{ item.cmd }}</code></pre>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.bd-root {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
  margin-top: 1.25rem;
}

.bd-meta-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem;
  padding: 0.75rem 1rem;
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  border-radius: 10px;
  font-size: 0.86rem;
}

.bd-meta-items {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.9rem;
}

.bd-pill {
  display: inline-block;
  padding: 0.2rem 0.6rem;
  border-radius: 999px;
  font-size: 0.76rem;
  font-weight: 700;
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.bd-json-link {
  font-weight: 600;
  font-size: 0.84rem;
  color: var(--vp-c-brand-1);
  text-decoration: none;
}

.bd-kpi-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
  gap: 1rem;
}

.bd-kpi-card {
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  border-radius: 12px;
  padding: 1.15rem 1.25rem;
}

.bd-kpi-val {
  font-size: 1.85rem;
  font-weight: 800;
  line-height: 1.1;
  color: var(--vp-c-brand-1);
  font-variant-numeric: tabular-nums;
}

.bd-kpi-label {
  font-weight: 600;
  font-size: 0.95rem;
  margin-top: 0.4rem;
  color: var(--vp-c-text-1);
}

.bd-kpi-sub {
  font-size: 0.8rem;
  color: var(--vp-c-text-2);
  margin-top: 0.25rem;
}

.bd-panel {
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  border-radius: 12px;
  padding: 1.35rem;
}

.bd-panel-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 0.75rem;
  margin-bottom: 1rem;
}

.bd-panel-head h3 {
  margin: 0.15rem 0 0;
  font-size: 1.15rem;
}

.bd-eyebrow {
  display: inline-block;
  font-size: 0.74rem;
  font-weight: 700;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--vp-c-brand-1);
}

.bd-tag {
  font-size: 0.78rem;
  padding: 0.25rem 0.6rem;
  border-radius: 6px;
  background: var(--vp-c-bg-alt);
  border: 1px solid var(--vp-c-divider);
  color: var(--vp-c-text-2);
}

.bd-table-wrap {
  overflow-x: auto;
}

.bd-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 0.86rem;
  font-variant-numeric: tabular-nums;
}

.bd-table th,
.bd-table td {
  text-align: left;
  padding: 0.55rem 0.65rem;
  border-bottom: 1px solid var(--vp-c-divider);
}

.bd-table th {
  color: var(--vp-c-text-2);
  font-weight: 600;
  font-size: 0.78rem;
  text-transform: uppercase;
  letter-spacing: 0.03em;
}

.bd-ok {
  color: #16a34a;
  font-weight: 600;
}

.bd-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 0.5rem;
}

.bd-tab-btn {
  padding: 0.35rem 0.75rem;
  border-radius: 8px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg);
  color: var(--vp-c-text-2);
  font-size: 0.82rem;
  font-weight: 600;
  cursor: pointer;
}

.bd-tab-btn.active {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.bd-note {
  margin: 0 0 1rem;
  padding: 0.65rem 0.9rem;
  border-left: 3px solid var(--vp-c-brand-1);
  background: var(--vp-c-bg-alt);
  border-radius: 6px;
  font-size: 0.86rem;
}

.bd-latency-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
  gap: 1rem;
}

.bd-node-card {
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 10px;
  padding: 1rem;
}

.bd-node-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 0.75rem;
}

.bd-status-badge {
  font-size: 0.74rem;
  font-weight: 700;
  padding: 0.15rem 0.5rem;
  border-radius: 999px;
}

.bd-status-badge.pass {
  background: rgba(22, 163, 74, 0.14);
  color: #16a34a;
}

.bd-status-badge.warn {
  background: rgba(220, 38, 38, 0.14);
  color: #ef4444;
}

.bd-bar-list {
  display: flex;
  flex-direction: column;
  gap: 0.55rem;
}

.bd-bar-row {
  display: grid;
  grid-template-columns: 36px 1fr 72px;
  align-items: center;
  gap: 0.6rem;
  font-size: 0.82rem;
}

.bd-bar-lbl {
  color: var(--vp-c-text-2);
  font-weight: 600;
}

.bd-bar-track {
  position: relative;
  height: 12px;
  background: var(--vp-c-bg-alt);
  border-radius: 6px;
  overflow: hidden;
}

.bd-budget-line {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 2px;
  border-left: 2px dashed var(--vp-c-text-3);
  z-index: 2;
}

.bd-bar-fill {
  height: 100%;
  border-radius: 6px;
}

.bd-bar-fill.ok {
  background: #16a34a;
}

.bd-bar-fill.accent {
  background: var(--vp-c-brand-1);
}

.bd-bar-fill.over {
  background: #ef4444;
}

.bd-bar-val {
  text-align: right;
  font-variant-numeric: tabular-nums;
  font-weight: 600;
}

.bd-legend {
  margin-top: 0.75rem;
  font-size: 0.8rem;
  color: var(--vp-c-text-2);
}

.bd-subcopy {
  font-size: 0.85rem;
  color: var(--vp-c-text-2);
  margin: 0 0 0.85rem;
}

.bd-curve-list {
  display: flex;
  flex-direction: column;
  gap: 0.7rem;
}

.bd-curve-row {
  display: grid;
  grid-template-columns: 140px 1fr;
  align-items: center;
  gap: 1rem;
}

.bd-curve-label {
  display: flex;
  flex-direction: column;
  font-size: 0.84rem;
}

.bd-curve-pct {
  color: #16a34a;
  font-weight: 700;
  font-size: 0.78rem;
}

.bd-curve-bars {
  display: flex;
  flex-direction: column;
  gap: 0.25rem;
}

.bd-curve-bar-wrap {
  display: flex;
  align-items: center;
  gap: 0.5rem;
}

.bd-curve-bar {
  height: 10px;
  border-radius: 5px;
}

.bd-curve-bar.raw {
  background: var(--vp-c-text-3);
  opacity: 0.55;
}

.bd-curve-bar.delta {
  background: var(--vp-c-brand-1);
}

.bd-curve-num {
  font-size: 0.78rem;
  color: var(--vp-c-text-2);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.bd-two-col {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
  gap: 1.25rem;
}

.bd-stat-list {
  display: flex;
  flex-direction: column;
  gap: 0.55rem;
  font-size: 0.86rem;
}

.bd-stat-row {
  display: flex;
  justify-content: space-between;
  gap: 0.75rem;
  padding-bottom: 0.45rem;
  border-bottom: 1px solid var(--vp-c-divider);
}

.bd-timeline {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
}

.bd-tl-item {
  display: grid;
  grid-template-columns: 74px 1fr;
  gap: 0.75rem;
  align-items: start;
}

.bd-tl-time {
  font-family: var(--vp-font-family-mono);
  font-size: 0.78rem;
  font-weight: 700;
  padding: 0.2rem 0.45rem;
  border-radius: 6px;
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  text-align: center;
}

.bd-tl-title {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 0.5rem;
  font-size: 0.88rem;
}

.bd-tl-actor {
  font-size: 0.76rem;
  color: var(--vp-c-text-2);
  font-family: var(--vp-font-family-mono);
}

.bd-tl-detail {
  margin: 0.2rem 0 0;
  font-size: 0.82rem;
  color: var(--vp-c-text-2);
  line-height: 1.45;
}

.bd-cost-callout {
  margin-top: 1rem;
  padding: 0.85rem 1rem;
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 8px;
  font-size: 0.86rem;
  display: flex;
  flex-direction: column;
  gap: 0.3rem;
}

.bd-repro-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
  gap: 1rem;
}

.bd-repro-card {
  background: var(--vp-c-bg);
  border: 1px solid var(--vp-c-divider);
  border-radius: 10px;
  padding: 0.95rem 1rem;
}

.bd-repro-top {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 0.5rem;
  font-size: 0.9rem;
}

.bd-copy-btn {
  padding: 0.2rem 0.55rem;
  border-radius: 6px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg-soft);
  color: var(--vp-c-text-1);
  font-size: 0.75rem;
  font-weight: 600;
  cursor: pointer;
}

.bd-repro-note {
  margin: 0.35rem 0 0.6rem;
  font-size: 0.8rem;
  color: var(--vp-c-text-2);
}

.bd-cmd {
  margin: 0;
  padding: 0.55rem 0.7rem;
  background: var(--vp-c-bg-alt);
  border-radius: 6px;
  font-size: 0.78rem;
  overflow-x: auto;
}

@media (max-width: 640px) {
  .bd-curve-row {
    grid-template-columns: 1fr;
    gap: 0.35rem;
  }
}
</style>
