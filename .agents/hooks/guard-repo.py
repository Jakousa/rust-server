#!/usr/bin/env python3
"""PreToolUse lifecycle guardrail hook for the rust-server repository.

Enforces two deterministic invariants from AGENTS.md:
1. Never commit or push directly to 'main'.
2. Never hand-create openspec/changes/<name>/ without scaffolding via `openspec new change`.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
from pathlib import Path


def emit(decision: str, reason: str | None = None) -> None:
    payload: dict[str, str] = {"decision": decision}
    if reason:
        payload["reason"] = reason
    sys.stdout.write(json.dumps(payload) + "\n")


def find_repo_root(start: str) -> Path | None:
    cur = Path(start).resolve()
    for parent in [cur, *cur.parents]:
        if (parent / ".git").exists():
            return parent
    return None


def current_branch(cwd: str) -> str:
    res = subprocess.run(
        ["git", "-C", cwd, "branch", "--show-current"],
        capture_output=True,
        text=True,
        timeout=2,
        check=False,
    )
    return res.stdout.strip()


def check_run_command(args: dict, cwd: str) -> tuple[str, str | None]:
    cmd = str(args.get("CommandLine", ""))
    if not re.search(r"(^|[;&|\s])git\s+(commit|push)\b", cmd):
        return "allow", None

    branch = current_branch(cwd)
    if branch == "main":
        return (
            "deny",
            "Direct commits or pushes to 'main' are prohibited by AGENTS.md. "
            "Create a feature branch and open a PR instead.",
        )

    if re.search(r"(^|[;&|\s])git\s+push\b", cmd) and re.search(
        r"(\s|:)main(\s|$|;|&|\|)", cmd
    ):
        return (
            "deny",
            "Direct pushes targeting 'main' are prohibited by AGENTS.md. "
            "Push to a feature branch and open a PR instead.",
        )

    return "allow", None


def check_write_file(args: dict, cwd: str) -> tuple[str, str | None]:
    raw_path = str(args.get("Path", ""))
    if not raw_path:
        return "allow", None

    norm = raw_path.replace("\\", "/")
    match = re.search(r"(?:^|/)openspec/changes/([^/]+)/", norm)
    if not match:
        return "allow", None

    change_name = match.group(1)
    if change_name == "archive":
        return "allow", None

    repo_root = find_repo_root(cwd)
    if repo_root is None:
        return "allow", None

    meta_file = repo_root / "openspec" / "changes" / change_name / ".openspec.yaml"
    if not meta_file.exists():
        return (
            "deny",
            f"Never hand-create openspec/changes/{change_name}/. "
            f'Scaffold it first via: openspec new change "{change_name}"',
        )

    return "allow", None


def main() -> None:
    try:
        data = json.load(sys.stdin)
        tool_call = data.get("toolCall", {})
        tool_name = tool_call.get("name", "")
        args = tool_call.get("args", {}) or {}
        cwd = data.get("cwd") or os.getcwd()

        if tool_name == "run_command":
            decision, reason = check_run_command(args, cwd)
        elif tool_name == "write_file":
            decision, reason = check_write_file(args, cwd)
        else:
            decision, reason = "allow", None

        emit(decision, reason)
    except Exception:
        # Fail open on unexpected hook errors so broken hooks never wedge the loop.
        emit("allow")


if __name__ == "__main__":
    main()
