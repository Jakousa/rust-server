#!/usr/bin/env python3
"""PreToolUse lifecycle guardrail hook for the Shardspan repository.

Enforces deterministic invariants from AGENTS.md and CONTRIBUTING.md:
1. Never commit or push directly to 'main'.
2. Validate Conventional Commits format on `git commit -m "..."`.
3. Never hand-create openspec/changes/<name>/ without scaffolding via `openspec new change`.
4. Never add forbidden leaf/gameplay crates to core crate Cargo.toml files
   (allowing `shardspan-gameplay` only under `[dev-dependencies]` of `crates/node/Cargo.toml`).
"""

from __future__ import annotations

import json
import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

CONVENTIONAL_COMMIT_RE = re.compile(
    r"^(feat|fix|chore|refactor|docs|test|perf|ci|build|security|style|revert)"
    r"(\([a-z0-9,._/-]+\))?!?: .+"
)

CORE_CARGO_TOML_RE = re.compile(
    r"(?:^|/)crates/(core|node|schema|storage|gateway|director)/Cargo\.toml$"
)

FORBIDDEN_CRATES_EXACT = frozenset(
    {
        "shardspan-gameplay",
        "shardspan-client-wasm",
        "wasm-bindgen",
        "web-sys",
        "js-sys",
    }
)


def is_forbidden_crate(name: str) -> bool:
    return name in FORBIDDEN_CRATES_EXACT or name.startswith("shardspan-plugin-")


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


def extract_commit_message(cmd: str) -> str | None:
    """Extract the first `-m` / `--message` value from a git commit command."""
    # Isolate the segment containing `git ... commit`
    segments = re.split(r"(?:&&|\|\||;|\|)", cmd)
    for seg in segments:
        if not re.search(r"\bgit\s+(?:(?:-C|-c)\s+\S+\s+)*commit\b", seg):
            continue
        try:
            tokens = shlex.split(seg)
        except ValueError:
            m = re.search(r'(?:^|\s)-[a-zA-Z]*m\s*(?:"([^"]*)"|\'([^\']*)\')', seg)
            if m:
                return m.group(1) if m.group(1) is not None else m.group(2)
            return None

        # Find 'commit' token after 'git'
        try:
            git_idx = tokens.index("git")
        except ValueError:
            continue

        i = git_idx + 1
        while i < len(tokens) and tokens[i] != "commit":
            i += 1
        if i >= len(tokens):
            continue

        i += 1
        while i < len(tokens):
            tok = tokens[i]
            if tok == "--":
                break
            if tok.startswith("--message="):
                return tok.split("=", 1)[1]
            if tok == "--message":
                return tokens[i + 1] if i + 1 < len(tokens) else ""
            if tok.startswith("-") and not tok.startswith("--") and "m" in tok[1:]:
                m_pos = tok.index("m")
                rest = tok[m_pos + 1 :]
                if rest:
                    return rest
                return tokens[i + 1] if i + 1 < len(tokens) else ""
            i += 1
    return None


def check_run_command(args: dict, cwd: str) -> tuple[str, str | None]:
    cmd = str(args.get("CommandLine", ""))
    git_match = re.search(
        r"(^|[;&|\s])git\s+(?:(?:-C|-c)\s+\S+\s+)*(commit|push)\b", cmd
    )
    if not git_match:
        return "allow", None

    subcmd = git_match.group(2)

    branch = current_branch(cwd)
    if branch == "main":
        return (
            "deny",
            "Direct commits or pushes to 'main' are prohibited by AGENTS.md. "
            "Create a feature branch and open a PR instead.",
        )

    if subcmd == "push" or re.search(
        r"(^|[;&|\s])git\s+(?:(?:-C|-c)\s+\S+\s+)*push\b", cmd
    ):
        if re.search(r"(\s|:)main(\s|$|;|&|\|)", cmd):
            return (
                "deny",
                "Direct pushes targeting 'main' are prohibited by AGENTS.md. "
                "Push to a feature branch and open a PR instead.",
            )

    if re.search(r"(^|[;&|\s])git\s+(?:(?:-C|-c)\s+\S+\s+)*commit\b", cmd):
        msg = extract_commit_message(cmd)
        if msg is not None:
            subject = msg.splitlines()[0].strip() if msg.strip() else ""
            if not CONVENTIONAL_COMMIT_RE.match(subject):
                return (
                    "deny",
                    f"Commit message '{subject}' does not follow Conventional Commits format: "
                    "<type>(<scope>): <description> "
                    "(allowed types: feat, fix, chore, refactor, docs, test, perf, ci, build, security, style, revert).",
                )

    return "allow", None


def match_core_cargo_toml(raw_path: str) -> str | None:
    norm = raw_path.replace("\\", "/")
    m = CORE_CARGO_TOML_RE.search(norm)
    return m.group(1) if m else None


def is_dev_dependencies_section(section: str) -> bool:
    return section == "dev-dependencies" or section.endswith(".dev-dependencies")


def is_dependency_section(section: str) -> bool:
    if section == "":
        # Unknown/snippet context without a section header: treat conservatively as dependency context
        return True
    return (
        section in {"dependencies", "dev-dependencies", "build-dependencies"}
        or section.endswith(".dependencies")
        or section.endswith(".dev-dependencies")
        or section.endswith(".build-dependencies")
    )


def check_cargo_toml_content(core_crate: str, content: str) -> str | None:
    """Return a denial reason if content introduces a forbidden crate dependency, else None."""
    section = ""
    for raw_line in content.splitlines():
        stripped = raw_line.split("#", 1)[0].strip()
        if not stripped:
            continue

        if stripped.startswith("["):
            sec_match = re.match(r"^\[+\s*([^\]]+?)\s*\]+$", stripped)
            if sec_match:
                section = sec_match.group(1).strip().lower()
                parts = [p.strip().strip("\"'") for p in section.split(".")]
                if len(parts) >= 2 and parts[-2] in {
                    "dependencies",
                    "dev-dependencies",
                    "build-dependencies",
                }:
                    dep_name = parts[-1]
                    if is_forbidden_crate(dep_name):
                        if (
                            dep_name == "shardspan-gameplay"
                            and core_crate == "node"
                            and parts[-2] == "dev-dependencies"
                        ):
                            continue
                        return (
                            f"Forbidden dependency '{dep_name}' in crates/{core_crate}/Cargo.toml "
                            f"under [{section}]. Core crates must remain decoupled from gameplay/leaf crates."
                        )
            continue

        if not is_dependency_section(section):
            continue

        key_match = re.match(
            r'^(?:"([^"]+)"|\'([^\']+)\'|([A-Za-z0-9_-]+))(?:\.[A-Za-z0-9_.-]+)?\s*=',
            stripped,
        )
        if not key_match:
            continue

        dep_name = (
            key_match.group(1) or key_match.group(2) or key_match.group(3)
        ).strip()
        if not is_forbidden_crate(dep_name):
            continue

        if (
            dep_name == "shardspan-gameplay"
            and core_crate == "node"
            and is_dev_dependencies_section(section)
        ):
            continue

        sec_label = f"[{section}]" if section else "unknown section"
        return (
            f"Forbidden dependency '{dep_name}' in crates/{core_crate}/Cargo.toml "
            f"under {sec_label}. Core crates must remain decoupled from gameplay/leaf crates."
        )

    return None


def resolve_existing_file(raw_path: str, cwd: str) -> Path | None:
    p = Path(raw_path)
    if p.is_file():
        return p
    if not p.is_absolute():
        candidate = Path(cwd) / p
        if candidate.is_file():
            return candidate
        repo_root = find_repo_root(cwd)
        if repo_root is not None:
            candidate = repo_root / p
            if candidate.is_file():
                return candidate
    return None


def check_write_file(args: dict, cwd: str) -> tuple[str, str | None]:
    raw_path = str(args.get("Path", ""))
    if not raw_path:
        return "allow", None

    norm = raw_path.replace("\\", "/")

    # 1. Core Cargo.toml dependency boundary check
    core_crate = match_core_cargo_toml(norm)
    if core_crate is not None:
        content = str(args.get("Content", ""))
        if args.get("Append"):
            existing = resolve_existing_file(raw_path, cwd)
            if existing is not None:
                content = existing.read_text(encoding="utf-8") + content
        reason = check_cargo_toml_content(core_crate, content)
        if reason:
            return "deny", reason

    # 2. OpenSpec scaffolding check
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


def check_edit_file(args: dict, cwd: str) -> tuple[str, str | None]:
    raw_path = str(args.get("Path", ""))
    if not raw_path:
        return "allow", None

    core_crate = match_core_cargo_toml(raw_path)
    if core_crate is None:
        return "allow", None

    edits = args.get("Edits")
    if not edits:
        edits = [
            {
                "Target": str(args.get("Target", "")),
                "Replacement": str(args.get("Replacement", "")),
            }
        ]

    existing = resolve_existing_file(raw_path, cwd)
    if existing is not None:
        content = existing.read_text(encoding="utf-8")
        for edit in edits:
            target = str(edit.get("Target", ""))
            replacement = str(edit.get("Replacement", ""))
            if target and target in content:
                content = content.replace(target, replacement)
            else:
                # Target not found or empty: check replacement snippet directly
                reason = check_cargo_toml_content(core_crate, replacement)
                if reason:
                    return "deny", reason
        reason = check_cargo_toml_content(core_crate, content)
        if reason:
            return "deny", reason
        return "allow", None

    # File does not exist on disk (e.g., mocked path in unit tests): check replacement snippets
    for edit in edits:
        replacement = str(edit.get("Replacement", ""))
        reason = check_cargo_toml_content(core_crate, replacement)
        if reason:
            return "deny", reason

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
        elif tool_name == "edit_file":
            decision, reason = check_edit_file(args, cwd)
        else:
            decision, reason = "allow", None

        emit(decision, reason)
    except Exception:
        # Fail open on unexpected hook errors so broken hooks never wedge the loop.
        emit("allow")


if __name__ == "__main__":
    main()
