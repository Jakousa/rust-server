# GitHub Copilot Instructions

This repository uses [`AGENTS.md`](../AGENTS.md) as the authoritative specification for AI coding agents.

## Delegation

- **Architecture & Guardrails**: Follow [`AGENTS.md`](../AGENTS.md) and [`CONTRIBUTING.md`](../CONTRIBUTING.md).
- **Workflow Skills**: Consult [`.agents/skills/`](../.agents/skills/) for task-specific procedures (`quality-gates`, `git-pr-workflow`, `openspec-pro-workflow`, `gameplay-plugin-authoring`, `wire-protocol-and-schema`, `web-and-wasm-dev`).

## Key Rules

- **Strict Crate Boundaries**: Keep `crates/{core,node,schema,storage,gateway,director}` genre-agnostic and free of `shardspan-gameplay`, `shardspan-plugin-*`, `shardspan-client-wasm`, `wasm-bindgen`, `web-sys`, and `js-sys` (only `shardspan-gameplay` under `[dev-dependencies]` of `crates/node/Cargo.toml` is permitted).
- **Git & PR Hygiene**: Never commit or push directly to `main`. Use Conventional Commits (`<type>(<scope>): <description>`) on a dedicated branch and open a PR referencing an issue or OpenSpec change.
- **OpenSpec 2.0**: Scaffold new changes via `openspec new change "<change-name>"`.
- **Quality Gates**: Verify changes with `./.agents/skills/quality-gates/scripts/check.sh` before submitting a PR.
