#!/usr/bin/env python3
"""Unit tests for scripts/openspec_sync.py."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import openspec_sync  # noqa: E402


class TestIssueParsing(unittest.TestCase):
    def test_parses_lowercase_and_capitalized_issue_metadata(self) -> None:
        content = """---
issue: #293
---
## Metadata
Issue: #404
- issue: #505
"""
        self.assertEqual(openspec_sync.parse_linked_issues(content), [293, 404, 505])

    def test_deduplicates_and_ignores_unrelated_hashes(self) -> None:
        content = """## Why
See #999 in prose (not metadata).
issue: #123
Issue: #123, #456
"""
        self.assertEqual(openspec_sync.parse_linked_issues(content), [123, 456])

    def test_returns_empty_when_no_issue_metadata(self) -> None:
        content = "## Why\nNo issue metadata here.\n"
        self.assertEqual(openspec_sync.parse_linked_issues(content), [])


class TestLinkedIssuesExtraction(unittest.TestCase):
    def test_distinguishes_active_and_archived_proposals(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            root = Path(tmpdir)
            active_proposal = root / "openspec/changes/my-feature/proposal.md"
            archived_proposal = root / "openspec/changes/archive/2026-12-01-old-feature/proposal.md"
            unrelated_doc = root / "openspec/changes/my-feature/design.md"

            active_proposal.parent.mkdir(parents=True, exist_ok=True)
            archived_proposal.parent.mkdir(parents=True, exist_ok=True)

            active_proposal.write_text("issue: #101\n## Why\nActive.\n", encoding="utf-8")
            archived_proposal.write_text("Issue: #202\n## Why\nArchived.\n", encoding="utf-8")
            unrelated_doc.write_text("issue: #999\n", encoding="utf-8")

            result = openspec_sync.extract_linked_issues(
                [
                    "openspec/changes/my-feature/proposal.md",
                    "openspec/changes/archive/2026-12-01-old-feature/proposal.md",
                    "openspec/changes/my-feature/design.md",
                    "openspec/changes/missing/proposal.md",
                ],
                repo_root=root,
            )

            self.assertEqual(result["active_issues"], [101])
            self.assertEqual(result["archived_issues"], [202])
            self.assertEqual(
                result["active"],
                [{"file": "openspec/changes/my-feature/proposal.md", "issues": [101]}],
            )
            self.assertEqual(
                result["archived"],
                [
                    {
                        "file": "openspec/changes/archive/2026-12-01-old-feature/proposal.md",
                        "issues": [202],
                    }
                ],
            )


class TestSpecDriftDetection(unittest.TestCase):
    def test_drift_when_crates_changed_without_openspec_or_label(self) -> None:
        result = openspec_sync.check_drift(
            files=["crates/core/src/lib.rs", "crates/node/src/tick.rs"],
            labels=["rust", "core"],
        )
        self.assertTrue(result["drift"])
        self.assertEqual(
            result["crate_files"],
            ["crates/core/src/lib.rs", "crates/node/src/tick.rs"],
        )

    def test_no_drift_when_openspec_changed(self) -> None:
        result = openspec_sync.check_drift(
            files=[
                "crates/core/src/lib.rs",
                "openspec/changes/my-feature/proposal.md",
            ],
            labels=[],
        )
        self.assertFalse(result["drift"])
        self.assertEqual(result["crate_files"], ["crates/core/src/lib.rs"])

    def test_no_drift_when_no_spec_needed_label_present(self) -> None:
        result = openspec_sync.check_drift(
            files=["crates/gateway/src/router.rs"],
            labels=["no-spec-needed"],
        )
        self.assertFalse(result["drift"])
        self.assertEqual(result["crate_files"], ["crates/gateway/src/router.rs"])

    def test_no_drift_for_non_behavioral_or_test_files(self) -> None:
        result = openspec_sync.check_drift(
            files=[
                "crates/core/README.md",
                "crates/core/tests/integration.rs",
                "docs/architecture.md",
            ],
            labels=[],
        )
        self.assertFalse(result["drift"])
        self.assertEqual(result["crate_files"], [])

    def test_cli_drift_outputs_valid_json(self) -> None:
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPTS_DIR / "openspec_sync.py"),
                "drift",
                "--files",
                "crates/schema/src/packet.rs",
                "--labels",
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        payload = json.loads(proc.stdout)
        self.assertTrue(payload["drift"])
        self.assertEqual(payload["crate_files"], ["crates/schema/src/packet.rs"])


if __name__ == "__main__":
    unittest.main()
