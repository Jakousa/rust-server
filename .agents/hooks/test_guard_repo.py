#!/usr/bin/env python3
"""Unit tests for .agents/hooks/guard-repo.py."""

from __future__ import annotations

import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HOOK_PATH = Path(__file__).resolve().parent / "guard-repo.py"
SPEC = importlib.util.spec_from_file_location("guard_repo", HOOK_PATH)
assert SPEC is not None and SPEC.loader is not None
guard_repo = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(guard_repo)


class TestRunCommandGuardrails(unittest.TestCase):
    def test_allows_non_git_commands(self) -> None:
        with mock.patch.object(guard_repo, "current_branch", return_value="main"):
            decision, reason = guard_repo.check_run_command(
                {"CommandLine": "cargo test --workspace"}, "/tmp"
            )
        self.assertEqual(decision, "allow")
        self.assertIsNone(reason)

    def test_denies_commit_on_main(self) -> None:
        with mock.patch.object(guard_repo, "current_branch", return_value="main"):
            decision, reason = guard_repo.check_run_command(
                {"CommandLine": 'git commit -m "feat(core): something"'}, "/tmp"
            )
        self.assertEqual(decision, "deny")
        self.assertIn("main", reason or "")

    def test_denies_push_on_main(self) -> None:
        with mock.patch.object(guard_repo, "current_branch", return_value="main"):
            decision, reason = guard_repo.check_run_command(
                {"CommandLine": "git push origin main"}, "/tmp"
            )
        self.assertEqual(decision, "deny")
        self.assertIn("main", reason or "")

    def test_denies_push_targeting_main_from_feature_branch(self) -> None:
        with mock.patch.object(
            guard_repo, "current_branch", return_value="feat/my-branch"
        ):
            decision, reason = guard_repo.check_run_command(
                {"CommandLine": "git push origin HEAD:main"}, "/tmp"
            )
        self.assertEqual(decision, "deny")
        self.assertIn("main", reason or "")

    def test_allows_push_to_feature_branch(self) -> None:
        with mock.patch.object(
            guard_repo, "current_branch", return_value="feat/my-branch"
        ):
            decision, reason = guard_repo.check_run_command(
                {"CommandLine": "git push -u origin feat/my-branch"}, "/tmp"
            )
        self.assertEqual(decision, "allow")
        self.assertIsNone(reason)

    def test_allows_valid_conventional_commit_messages(self) -> None:
        valid_cmds = [
            'git commit -m "feat(agents): add guardrails"',
            "git commit -am 'fix: resolve race condition'",
            'git commit -m "chore(ci)!: drop legacy runner" -m "Details here"',
            'git commit --message="docs(readme): update links"',
            "cargo fmt && git commit -m 'refactor(core): simplify loop'",
        ]
        with mock.patch.object(
            guard_repo, "current_branch", return_value="feat/my-branch"
        ):
            for cmd in valid_cmds:
                with self.subTest(cmd=cmd):
                    decision, reason = guard_repo.check_run_command(
                        {"CommandLine": cmd}, "/tmp"
                    )
                    self.assertEqual(decision, "allow", msg=reason)

    def test_denies_invalid_conventional_commit_messages(self) -> None:
        invalid_cmds = [
            'git commit -m "added some stuff"',
            'git commit -am "WIP"',
            'git commit -m "unknown(scope): not a valid type"',
            'git commit --message="feat(BadScope): uppercase scope"',
            'git commit -m "feat:missing space after colon"',
            "cargo fmt && git commit -m 'bad commit message'",
        ]
        with mock.patch.object(
            guard_repo, "current_branch", return_value="feat/my-branch"
        ):
            for cmd in invalid_cmds:
                with self.subTest(cmd=cmd):
                    decision, reason = guard_repo.check_run_command(
                        {"CommandLine": cmd}, "/tmp"
                    )
                    self.assertEqual(decision, "deny")
                    self.assertIn("Conventional Commits", reason or "")

    def test_allows_git_commit_without_message_flag(self) -> None:
        with mock.patch.object(
            guard_repo, "current_branch", return_value="feat/my-branch"
        ):
            decision, _ = guard_repo.check_run_command(
                {"CommandLine": "git commit --amend --no-edit"}, "/tmp"
            )
        self.assertEqual(decision, "allow")


class TestOpenSpecGuardrails(unittest.TestCase):
    def test_denies_unscaffolded_openspec_change(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".git").mkdir()
            (root / "openspec" / "changes").mkdir(parents=True)
            decision, reason = guard_repo.check_write_file(
                {
                    "Path": str(
                        root / "openspec" / "changes" / "hand-made" / "proposal.md"
                    ),
                    "Content": "# Proposal",
                },
                str(root),
            )
        self.assertEqual(decision, "deny")
        self.assertIn("openspec new change", reason or "")

    def test_allows_scaffolded_openspec_change(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".git").mkdir()
            change_dir = root / "openspec" / "changes" / "proper-change"
            change_dir.mkdir(parents=True)
            (change_dir / ".openspec.yaml").write_text("schema: spec-driven\n")
            decision, reason = guard_repo.check_write_file(
                {
                    "Path": str(change_dir / "proposal.md"),
                    "Content": "# Proposal",
                },
                str(root),
            )
        self.assertEqual(decision, "allow")
        self.assertIsNone(reason)

    def test_allows_openspec_archive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".git").mkdir()
            decision, _ = guard_repo.check_write_file(
                {
                    "Path": str(
                        root / "openspec" / "changes" / "archive" / "2026-01-01-old" / "proposal.md"
                    ),
                    "Content": "# Archived",
                },
                str(root),
            )
        self.assertEqual(decision, "allow")


class TestCoreCargoTomlGuardrails(unittest.TestCase):
    CORE_CRATES = ["core", "node", "schema", "storage", "gateway", "director"]
    FORBIDDEN_LEAF_CRATES = [
        "mmo-plugin-voxel",
        "mmo-plugin-asteroid",
        "mmo-client-wasm",
        "wasm-bindgen",
        "web-sys",
        "js-sys",
    ]

    def test_denies_forbidden_crates_in_all_core_crates_write_file(self) -> None:
        for crate in self.CORE_CRATES:
            for dep in [*self.FORBIDDEN_LEAF_CRATES, "mmo-gameplay"]:
                with self.subTest(crate=crate, dep=dep):
                    content = f'[package]\nname = "mmo-{crate}"\n\n[dependencies]\n{dep} = "0.1"\n'
                    decision, reason = guard_repo.check_write_file(
                        {
                            "Path": f"/repo/crates/{crate}/Cargo.toml",
                            "Content": content,
                        },
                        "/tmp",
                    )
                    self.assertEqual(decision, "deny")
                    self.assertIn(dep, reason or "")

    def test_allows_mmo_gameplay_in_node_dev_dependencies_only(self) -> None:
        allowed_content = (
            '[package]\nname = "mmo-node"\n\n'
            '[dependencies]\nmmo-core = { path = "../core" }\n\n'
            '[dev-dependencies]\nmmo-gameplay = { path = "../gameplay" }\n'
        )
        decision, reason = guard_repo.check_write_file(
            {"Path": "/repo/crates/node/Cargo.toml", "Content": allowed_content},
            "/tmp",
        )
        self.assertEqual(decision, "allow", msg=reason)

        # Denied in crates/core [dev-dependencies]
        decision_core, _ = guard_repo.check_write_file(
            {
                "Path": "/repo/crates/core/Cargo.toml",
                "Content": '[dev-dependencies]\nmmo-gameplay = { path = "../gameplay" }\n',
            },
            "/tmp",
        )
        self.assertEqual(decision_core, "deny")

        # Denied in crates/node [dependencies]
        decision_node_dep, _ = guard_repo.check_write_file(
            {
                "Path": "/repo/crates/node/Cargo.toml",
                "Content": '[dependencies]\nmmo-gameplay = { path = "../gameplay" }\n',
            },
            "/tmp",
        )
        self.assertEqual(decision_node_dep, "deny")

        # Other forbidden crates still denied in crates/node [dev-dependencies]
        for dep in self.FORBIDDEN_LEAF_CRATES:
            with self.subTest(dep=dep):
                decision_leaf, _ = guard_repo.check_write_file(
                    {
                        "Path": "/repo/crates/node/Cargo.toml",
                        "Content": f'[dev-dependencies]\n{dep} = "0.1"\n',
                    },
                    "/tmp",
                )
                self.assertEqual(decision_leaf, "deny")

    def test_edit_file_intercepts_forbidden_dep_on_existing_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            node_toml = root / "crates" / "node" / "Cargo.toml"
            node_toml.parent.mkdir(parents=True)
            node_toml.write_text(
                '[package]\nname = "mmo-node"\n\n'
                '[dependencies]\nmmo-core = { path = "../core" }\n\n'
                '[dev-dependencies]\nmmo-gameplay = { path = "../gameplay" }\n'
            )

            # Unrelated edit to [dependencies] keeps mmo-gameplay in [dev-dependencies] -> allowed
            decision_ok, reason_ok = guard_repo.check_edit_file(
                {
                    "Path": str(node_toml),
                    "Target": 'mmo-core = { path = "../core" }',
                    "Replacement": 'mmo-core = { path = "../core" }\ntracing.workspace = true',
                },
                str(root),
            )
            self.assertEqual(decision_ok, "allow", msg=reason_ok)

            # Adding wasm-bindgen to [dependencies] -> denied
            decision_bad, reason_bad = guard_repo.check_edit_file(
                {
                    "Path": str(node_toml),
                    "Target": 'mmo-core = { path = "../core" }',
                    "Replacement": 'mmo-core = { path = "../core" }\nwasm-bindgen = "0.2"',
                },
                str(root),
            )
            self.assertEqual(decision_bad, "deny")
            self.assertIn("wasm-bindgen", reason_bad or "")

            # Multi-edit adding mmo-plugin-voxel -> denied
            decision_multi, _ = guard_repo.check_edit_file(
                {
                    "Path": str(node_toml),
                    "Edits": [
                        {
                            "Target": 'mmo-core = { path = "../core" }',
                            "Replacement": 'mmo-core = { path = "../core" }\nmmo-plugin-voxel = { path = "../plugins/voxel" }',
                        }
                    ],
                },
                str(root),
            )
            self.assertEqual(decision_multi, "deny")

    def test_allows_leaf_crates_in_non_core_crates(self) -> None:
        for path in [
            "/repo/crates/client-wasm/Cargo.toml",
            "/repo/crates/gameplay/Cargo.toml",
            "/repo/crates/plugins/voxel/Cargo.toml",
        ]:
            with self.subTest(path=path):
                decision, reason = guard_repo.check_write_file(
                    {
                        "Path": path,
                        "Content": '[dependencies]\nwasm-bindgen = "0.2"\nmmo-gameplay = { path = "../gameplay" }\n',
                    },
                    "/tmp",
                )
                self.assertEqual(decision, "allow", msg=reason)


class TestMainEntrypoint(unittest.TestCase):
    def test_main_handles_edit_file_stdin_stdout(self) -> None:
        payload = {
            "toolCall": {
                "name": "edit_file",
                "args": {
                    "Path": "/repo/crates/core/Cargo.toml",
                    "Target": "tokio.workspace = true",
                    "Replacement": "tokio.workspace = true\nweb-sys = \"0.3\"",
                },
            },
            "cwd": "/tmp",
        }
        stdout_buf = io.StringIO()
        with (
            mock.patch.object(sys, "stdin", io.StringIO(json.dumps(payload))),
            mock.patch.object(sys, "stdout", stdout_buf),
        ):
            guard_repo.main()

        result = json.loads(stdout_buf.getvalue())
        self.assertEqual(result["decision"], "deny")
        self.assertIn("web-sys", result["reason"])


if __name__ == "__main__":
    unittest.main()
