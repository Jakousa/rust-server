# CLAUDE.md — Claude Code Entrypoint

This repository uses [`AGENTS.md`](AGENTS.md) as the single source of truth for AI coding agent architecture, invariants, and workflows.

## Required Reading & Delegation

- **Core Guardrails & Architecture**: Read [`AGENTS.md`](AGENTS.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md) before making any changes.
- **Procedural Workflows**: Load the relevant skill from [`.agents/skills/`](.agents/skills/) (e.g., `quality-gates`, `git-pr-workflow`, `openspec-pro-workflow`, `gameplay-plugin-authoring`, `wire-protocol-and-schema`).

## Non-Negotiable Invariants

1. **Genre-Agnostic Core**: `crates/{core,node,schema,storage,gateway,director}` must never contain game-specific mechanics or depend on `shardspan-gameplay`, `shardspan-plugin-*`, `shardspan-client-wasm`, `wasm-bindgen`, `web-sys`, or `js-sys` (except `shardspan-gameplay` in `crates/node`'s `[dev-dependencies]`).
2. **Branch & PR Workflow**: Never commit or push directly to `main`. Work on a dedicated feature/fix branch, use Conventional Commits, and open a PR with squash auto-merge.
3. **OpenSpec 2.0**: Always scaffold new changes with `openspec new change "<change-name>"`; never hand-create `openspec/changes/<name>/`.
4. **Zero-Warning Quality Gate**: Run `./.agents/skills/quality-gates/scripts/check.sh` (or `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`) before opening a PR.
