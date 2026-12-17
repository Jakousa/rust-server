#!/usr/bin/env python3
"""OpenSpec-GitHub synchronization and spec-drift detection helper."""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Iterable

ISSUE_LINE_RE = re.compile(
    r"^\s*(?:-\s*|\*\*)?issue(?:\*\*)?\s*:\s*(.+)$",
    re.IGNORECASE | re.MULTILINE,
)
ISSUE_ID_RE = re.compile(r"#(\d+)\b")


def normalize_path(path: str) -> str:
    """Normalize a repository-relative path to POSIX format."""
    norm = path.replace("\\", "/").strip()
    while norm.startswith("./"):
        norm = norm[2:]
    return norm


def parse_linked_issues(text: str) -> list[int]:
    """Extract deduplicated GitHub issue numbers from `issue: #<id>` metadata lines."""
    issues: list[int] = []
    seen: set[int] = set()
    for line_match in ISSUE_LINE_RE.finditer(text):
        for id_match in ISSUE_ID_RE.finditer(line_match.group(1)):
            issue_id = int(id_match.group(1))
            if issue_id not in seen:
                seen.add(issue_id)
                issues.append(issue_id)
    return issues


def is_behavioral_crate_file(path: str) -> bool:
    """Return True if the path is a behavioral/public-API Rust source file under crates/."""
    norm = normalize_path(path)
    if not norm.startswith("crates/") or not norm.endswith(".rs"):
        return False
    parts = norm.split("/")
    return "tests" not in parts and "benches" not in parts


def check_drift(files: Iterable[str], labels: Iterable[str]) -> dict[str, object]:
    """Check whether behavioral crate files changed without an openspec/ change or exemption label."""
    normalized_files = [normalize_path(f) for f in files if f.strip()]
    crate_files = [f for f in normalized_files if is_behavioral_crate_file(f)]
    has_openspec = any(f.startswith("openspec/") for f in normalized_files)
    has_no_spec_label = any(
        label.strip().lower() == "no-spec-needed" for label in labels if label.strip()
    )

    drift = bool(crate_files) and not has_openspec and not has_no_spec_label

    if drift:
        message = (
            f"Spec drift detected: {len(crate_files)} behavioral/public-API crate file(s) "
            "modified without an openspec/ change or the 'no-spec-needed' label."
        )
    elif not crate_files:
        message = "No behavioral/public-API crate files modified."
    elif has_openspec:
        message = "OpenSpec change present alongside crate modifications."
    else:
        message = "Exempted from OpenSpec requirement via the 'no-spec-needed' label."

    return {
        "drift": drift,
        "crate_files": crate_files,
        "message": message,
    }


def extract_linked_issues(
    files: Iterable[str],
    repo_root: Path | str = Path("."),
) -> dict[str, object]:
    """Extract linked GitHub issue numbers from changed OpenSpec proposal.md files."""
    root = Path(repo_root)
    active: list[dict[str, object]] = []
    archived: list[dict[str, object]] = []
    active_issues: list[int] = []
    archived_issues: list[int] = []
    seen_active: set[int] = set()
    seen_archived: set[int] = set()

    for raw_path in files:
        norm = normalize_path(raw_path)
        if not (norm.startswith("openspec/changes/") and norm.endswith("/proposal.md")):
            continue

        full_path = root / norm
        if not full_path.is_file():
            continue

        issues = parse_linked_issues(full_path.read_text(encoding="utf-8"))
        entry = {"file": norm, "issues": issues}

        if norm.startswith("openspec/changes/archive/"):
            archived.append(entry)
            for issue_id in issues:
                if issue_id not in seen_archived:
                    seen_archived.add(issue_id)
                    archived_issues.append(issue_id)
        else:
            active.append(entry)
            for issue_id in issues:
                if issue_id not in seen_active:
                    seen_active.add(issue_id)
                    active_issues.append(issue_id)

    return {
        "active": active,
        "archived": archived,
        "active_issues": active_issues,
        "archived_issues": archived_issues,
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="OpenSpec-GitHub sync and spec-drift detection CLI."
    )
    subparsers = parser.add_subparsers(dest="command", required=True)

    drift_parser = subparsers.add_parser(
        "drift",
        help="Check for spec drift when crates/ files change without openspec/.",
    )
    drift_parser.add_argument(
        "--files",
        nargs="*",
        default=[],
        help="List of changed file paths.",
    )
    drift_parser.add_argument(
        "--labels",
        nargs="*",
        default=[],
        help="List of PR labels.",
    )

    linked_parser = subparsers.add_parser(
        "linked-issues",
        help="Extract linked GitHub Issue IDs from changed proposal.md files.",
    )
    linked_parser.add_argument(
        "--files",
        nargs="*",
        default=[],
        help="List of changed file paths.",
    )
    linked_parser.add_argument(
        "--repo-root",
        default=".",
        help="Repository root directory (defaults to current working directory).",
    )

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.command == "drift":
        result = check_drift(args.files, args.labels)
    elif args.command == "linked-issues":
        result = extract_linked_issues(args.files, repo_root=args.repo_root)
    else:
        parser.error(f"Unknown command: {args.command}")
        return 2

    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
