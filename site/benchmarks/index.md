---
layout: doc
aside: false
title: Scale, Bandwidth & Chaos Failover Benchmarks
description: Reproducible shardspan-loadtest throughput, 20 Hz tick latency percentiles, 88.05% delta-compression egress savings, 2PC migration latency, 3.5s orphan failover, and cloud cost per 1,000 CCU.
---

# Scale, Bandwidth &amp; Chaos Failover Benchmarks

Reproducible telemetry from live `k3s` cloud soak tests ([Cloud PoC Deployment](/docs/cloud-deployment)) and automated Kubernetes chaos injection (`scripts/chaos.sh`). Data is loaded from the versioned CI artifact [`/benchmarks/latest.json`](/benchmarks/latest.json) and validated by `scripts/export-benchmarks-json.py`.

<BenchmarkDashboard />
