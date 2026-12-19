#!/usr/bin/env python3
"""Enforce AGENTS.md architectural dependency boundaries via `cargo metadata`.

Invariants checked:
1. Zero WASM/client pollution:
   Core crates, `shardspan-gameplay`, and `shardspan-plugin-*` crates MUST NOT depend
   (directly or transitively, across normal, build, or dev dependencies) on
   `shardspan-client-wasm`, `wasm-bindgen`, `web-sys`, or `js-sys`.
2. Genre-agnostic core:
   Core crates (`shardspan-core`, `shardspan-node`, `shardspan-schema`, `shardspan-storage`,
   `shardspan-gateway`, `shardspan-director`) MUST NOT depend (directly or transitively,
   across normal or build dependencies) on `shardspan-gameplay` or `shardspan-plugin-*`.
   Dev-dependencies (e.g., `shardspan-node` integration tests) are permitted.
"""

from __future__ import annotations

import json
import subprocess
import sys
from collections import deque
from typing import Iterable

CORE_CRATES = frozenset({
    "shardspan-core",
    "shardspan-node",
    "shardspan-schema",
    "shardspan-storage",
    "shardspan-gateway",
    "shardspan-director",
})

FORBIDDEN_WASM_CRATES = frozenset({
    "shardspan-client-wasm",
    "shardspan-client-ffi",
    "wasm-bindgen",
    "web-sys",
    "js-sys",
})

FORBIDDEN_GAMEPLAY_PREFIXES = ("shardspan-gameplay", "shardspan-plugin-")


def detect_host_triple() -> str:
    """Return the active Rust host target triple for platform-filtered metadata."""
    try:
        out = subprocess.check_output(["rustc", "-vV"], text=True)
        for line in out.splitlines():
            if line.startswith("host: "):
                return line.split("host: ", 1)[1].strip()
    except (OSError, subprocess.CalledProcessError):
        pass
    return "x86_64-unknown-linux-gnu"


def load_cargo_metadata(host_triple: str) -> dict:
    """Load resolved `cargo metadata --format-version 1` filtered to host_triple."""
    cmd = [
        "cargo",
        "metadata",
        "--format-version",
        "1",
        "--filter-platform",
        host_triple,
    ]
    raw = subprocess.check_output(cmd, text=True)
    return json.loads(raw)


def is_normal_or_build_dep(dep_edge: dict) -> bool:
    """Return True if a resolved dependency edge has a normal or build kind."""
    dep_kinds = dep_edge.get("dep_kinds", [])
    if not dep_kinds:
        return True
    return any(dk.get("kind") in (None, "build") for dk in dep_kinds)


def find_forbidden_paths(
    start_ids: Iterable[str],
    nodes_by_id: dict[str, dict],
    names_by_id: dict[str, str],
    forbidden_predicate,
    normal_or_build_only: bool,
) -> list[list[str]]:
    """BFS from each start package ID to find shortest violation paths."""
    violations: list[list[str]] = []
    for start_id in sorted(start_ids, key=lambda pid: names_by_id[pid]):
        start_name = names_by_id[start_id]
        queue: deque[tuple[str, list[str]]] = deque([(start_id, [start_name])])
        visited = {start_id}
        found_targets: set[str] = set()

        while queue:
            curr_id, path = queue.popleft()
            node = nodes_by_id.get(curr_id)
            if node is None:
                continue

            for dep in node.get("deps", []):
                if normal_or_build_only and not is_normal_or_build_dep(dep):
                    continue
                dep_id = dep["pkg"]
                dep_name = names_by_id[dep_id]

                if forbidden_predicate(dep_name):
                    if dep_name not in found_targets:
                        found_targets.add(dep_name)
                        violations.append(path + [dep_name])
                    continue

                if dep_id not in visited:
                    visited.add(dep_id)
                    queue.append((dep_id, path + [dep_name]))

    return violations


def check_direct_manifest_deps(
    packages_by_name: dict[str, dict],
    wasm_checked_crates: set[str],
) -> list[str]:
    """Catch target-gated (e.g. cfg(wasm32)) direct deps declared in workspace Cargo.toml."""
    direct_violations: list[str] = []

    for crate_name in sorted(wasm_checked_crates):
        pkg = packages_by_name.get(crate_name)
        if pkg is None:
            continue
        for dep in pkg.get("dependencies", []):
            dep_name = dep["name"]
            if dep_name in FORBIDDEN_WASM_CRATES:
                kind = dep.get("kind") or "normal"
                target = dep.get("target")
                suffix = f" (kind={kind}, target={target})" if target else f" (kind={kind})"
                direct_violations.append(f"{crate_name} -> {dep_name}{suffix}")

    for crate_name in sorted(CORE_CRATES):
        pkg = packages_by_name.get(crate_name)
        if pkg is None:
            continue
        for dep in pkg.get("dependencies", []):
            dep_name = dep["name"]
            kind = dep.get("kind")
            if kind in (None, "build") and dep_name.startswith(FORBIDDEN_GAMEPLAY_PREFIXES):
                kind_label = kind or "normal"
                target = dep.get("target")
                suffix = f" (kind={kind_label}, target={target})" if target else f" (kind={kind_label})"
                direct_violations.append(f"{crate_name} -> {dep_name}{suffix}")

    return direct_violations


def main() -> int:
    host_triple = detect_host_triple()
    metadata = load_cargo_metadata(host_triple)

    packages_by_id = {pkg["id"]: pkg for pkg in metadata["packages"]}
    names_by_id = {pkg_id: pkg["name"] for pkg_id, pkg in packages_by_id.items()}
    nodes_by_id = {node["id"]: node for node in metadata["resolve"]["nodes"]}

    workspace_ids = set(metadata["workspace_members"])
    workspace_pkgs_by_name = {
        packages_by_id[pkg_id]["name"]: packages_by_id[pkg_id]
        for pkg_id in workspace_ids
        if pkg_id in packages_by_id
    }

    missing_core = sorted(CORE_CRATES - set(workspace_pkgs_by_name))
    if missing_core:
        print(
            f"ERROR: expected core workspace crates not found: {', '.join(missing_core)}",
            file=sys.stderr,
        )
        return 1

    plugin_crates = {
        name for name in workspace_pkgs_by_name if name.startswith("shardspan-plugin-")
    }
    wasm_checked_names = set(CORE_CRATES) | (
        {"shardspan-gameplay"} & set(workspace_pkgs_by_name)
    ) | plugin_crates

    core_ids = [workspace_pkgs_by_name[name]["id"] for name in sorted(CORE_CRATES)]
    wasm_checked_ids = [
        workspace_pkgs_by_name[name]["id"] for name in sorted(wasm_checked_names)
    ]

    wasm_violations = find_forbidden_paths(
        start_ids=wasm_checked_ids,
        nodes_by_id=nodes_by_id,
        names_by_id=names_by_id,
        forbidden_predicate=lambda name: name in FORBIDDEN_WASM_CRATES,
        normal_or_build_only=False,
    )

    gameplay_violations = find_forbidden_paths(
        start_ids=core_ids,
        nodes_by_id=nodes_by_id,
        names_by_id=names_by_id,
        forbidden_predicate=lambda name: name.startswith(FORBIDDEN_GAMEPLAY_PREFIXES),
        normal_or_build_only=True,
    )

    direct_violations = check_direct_manifest_deps(
        packages_by_name=workspace_pkgs_by_name,
        wasm_checked_crates=wasm_checked_names,
    )

    if wasm_violations or gameplay_violations or direct_violations:
        print("Architectural boundary violation(s) detected:", file=sys.stderr)
        for path in wasm_violations:
            print(f"  [WASM/Client Boundary] {' -> '.join(path)}", file=sys.stderr)
        for path in gameplay_violations:
            print(f"  [Core/Gameplay Boundary] {' -> '.join(path)}", file=sys.stderr)
        for entry in direct_violations:
            print(f"  [Direct Manifest Boundary] {entry}", file=sys.stderr)
        return 1

    print(
        f"Architecture boundaries OK ({host_triple}): "
        f"checked {len(core_ids)} core crates and {len(wasm_checked_ids)} non-WASM workspace crates "
        f"with 0 violations."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
