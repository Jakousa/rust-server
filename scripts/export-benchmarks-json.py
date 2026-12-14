#!/usr/bin/env python3
"""Normalize and validate CI benchmark JSON artifacts for the VitePress dashboard."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

DEFAULT_TARGET = Path("site/public/benchmarks/latest.json")
REQUIRED_TOP_LEVEL_KEYS = (
    "schema_version",
    "generated_at",
    "cluster_metadata",
    "loadtest_swarms",
    "tick_latency",
    "egress_compression",
    "migration_and_persistence",
    "chaos_failover",
    "cloud_cost_model",
)


def _require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def validate_benchmark_payload(data: Any) -> None:
    """Validate versioned benchmark JSON structure and invariants."""
    _require(isinstance(data, dict), "Root benchmark payload must be a JSON object")

    for key in REQUIRED_TOP_LEVEL_KEYS:
        _require(key in data, f"Missing required top-level key: '{key}'")

    _require(
        isinstance(data["schema_version"], str) and bool(data["schema_version"].strip()),
        "'schema_version' must be a non-empty string",
    )
    _require(
        isinstance(data["generated_at"], str) and bool(data["generated_at"].strip()),
        "'generated_at' must be a non-empty ISO-8601 timestamp string",
    )

    swarms = data["loadtest_swarms"]
    _require(isinstance(swarms, list) and len(swarms) > 0, "'loadtest_swarms' must be a non-empty list")
    for idx, swarm in enumerate(swarms):
        _require(isinstance(swarm, dict), f"loadtest_swarms[{idx}] must be an object")
        for field in ("bots", "duration_s", "sent_pkts_per_s", "recv_pkts_per_s", "recv_bandwidth_kbps", "rtt_ms"):
            _require(field in swarm, f"loadtest_swarms[{idx}] missing '{field}'")
        _require(swarm["bots"] > 0, f"loadtest_swarms[{idx}].bots must be > 0")
        _require(isinstance(swarm["rtt_ms"], dict), f"loadtest_swarms[{idx}].rtt_ms must be an object")
        for pct in ("p50", "p95", "p99", "max"):
            _require(pct in swarm["rtt_ms"], f"loadtest_swarms[{idx}].rtt_ms missing '{pct}'")

    tick = data["tick_latency"]
    _require(isinstance(tick, dict), "'tick_latency' must be an object")
    _require(
        isinstance(tick.get("budget_ms"), (int, float)) and tick["budget_ms"] > 0,
        "'tick_latency.budget_ms' must be a positive number",
    )
    scenarios = tick.get("scenarios")
    _require(isinstance(scenarios, list) and len(scenarios) > 0, "'tick_latency.scenarios' must be a non-empty list")
    for idx, scenario in enumerate(scenarios):
        _require(isinstance(scenario, dict), f"tick_latency.scenarios[{idx}] must be an object")
        nodes = scenario.get("nodes")
        _require(isinstance(nodes, list) and len(nodes) > 0, f"tick_latency.scenarios[{idx}].nodes must be non-empty")

    egress = data["egress_compression"]
    _require(isinstance(egress, dict), "'egress_compression' must be an object")
    reduction = egress.get("reduction_pct")
    _require(
        isinstance(reduction, (int, float)) and 0 <= reduction <= 100,
        "'egress_compression.reduction_pct' must be between 0 and 100",
    )
    curve = egress.get("curve")
    _require(isinstance(curve, list) and len(curve) > 0, "'egress_compression.curve' must be a non-empty list")

    chaos = data["chaos_failover"]
    _require(isinstance(chaos, dict), "'chaos_failover' must be an object")
    _require(
        isinstance(chaos.get("measured_recovery_s"), (int, float))
        and isinstance(chaos.get("max_threshold_s"), (int, float))
        and chaos["measured_recovery_s"] <= chaos["max_threshold_s"],
        "'chaos_failover.measured_recovery_s' must be <= 'max_threshold_s'",
    )
    _require(
        isinstance(chaos.get("timeline"), list) and len(chaos["timeline"]) > 0,
        "'chaos_failover.timeline' must be a non-empty list",
    )

    cost = data["cloud_cost_model"]
    _require(isinstance(cost, dict), "'cloud_cost_model' must be an object")
    _require(isinstance(cost.get("tiers"), list) and len(cost["tiers"]) > 0, "'cloud_cost_model.tiers' must be non-empty")
    _require(isinstance(cost.get("per_1000_ccu_estimate"), dict), "'cloud_cost_model.per_1000_ccu_estimate' must be an object")


def normalize_json(data: Any) -> str:
    """Return canonical formatted JSON with a trailing newline."""
    return json.dumps(data, indent=2) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate and normalize MMO benchmark JSON artifacts.")
    parser.add_argument(
        "--input",
        type=Path,
        default=DEFAULT_TARGET,
        help=f"Input benchmark JSON path (default: {DEFAULT_TARGET})",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_TARGET,
        help=f"Output benchmark JSON path (default: {DEFAULT_TARGET})",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Validate schema and canonical formatting without modifying files.",
    )
    args = parser.parse_args(argv)

    if not args.input.exists():
        print(f"Error: benchmark JSON file not found: {args.input}", file=sys.stderr)
        return 1

    raw_text = args.input.read_text(encoding="utf-8")
    try:
        payload = json.loads(raw_text)
        validate_benchmark_payload(payload)
    except (json.JSONDecodeError, ValueError) as exc:
        print(f"Benchmark validation failed for {args.input}: {exc}", file=sys.stderr)
        return 1

    canonical = normalize_json(payload)
    if args.check:
        if raw_text != canonical:
            print(
                f"Benchmark JSON {args.input} is not canonically formatted. "
                f"Run 'python3 scripts/export-benchmarks-json.py' to normalize.",
                file=sys.stderr,
            )
            return 1
        print(f"OK: {args.input} passed schema v{payload['schema_version']} validation.")
        return 0

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(canonical, encoding="utf-8")
    print(f"Exported normalized benchmark JSON (schema v{payload['schema_version']}) to {args.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
