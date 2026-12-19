# Engineering & Agent Architecture Guidelines (`AGENTS.md`)

Authoritative invariants and guardrails for AI coding agents working in this repository. Detailed procedures live in [`.agents/skills/`](.agents/skills/).

---

## 1. Prime Directive: Unopinionated, Genre-Agnostic MMO Engine

1. **Zero Game-Specific Assumptions in Core**:
   - Core crates (`crates/core`, `crates/node`, `crates/schema`, `crates/storage`, `crates/gateway`, `crates/director`) MUST remain strictly **genre-agnostic, unopinionated, and mathematically generalized**.
   - DO NOT hardcode fantasy RPG mechanics, space flight rules, survival crafting formulas, or voxel block arrays into core primitives.

2. **Decoupled Plugin & Leaf-Crate Architecture**:
   - ALL game-specific mechanics belong in [`crates/gameplay`](crates/gameplay) (`GameplayPlugin`) or modular extension crates under `crates/plugins/*` (e.g., [`crates/plugins/voxel`](crates/plugins/voxel)).
   - [`crates/client-wasm`](crates/client-wasm) and [`web/`](web/) are strict leaf packages. Core server crates must never depend on `shardspan-client-wasm` or WASM browser bindings.

3. **Core Primitives Are Generalized Substrates**:
   - Spatial indexing uses generalized 3D AABBs, `CollisionWorld` traits, navgrids, and octree domains.
   - Actions use generalized `TimedAction` state machines with interruption triggers.
   - Persistence uses generic 64-bit GUID containers, access control policies, and 2PC transfer coordinators.

---

## 2. Hard Engineering Guardrails

- **Never commit or push directly to `main`**: Work on a dedicated feature/fix branch, open a PR, and enable squash auto-merge.
- **OpenSpec 2.0 Lifecycle**: Always scaffold new changes via `openspec new change "<change-name>"` (never hand-create `openspec/changes/<name>`). Active backlog is tracked in GitHub Issues (`gh issue list`).
- **Zero-Warning Quality Gate**: All applicable formatting, `clippy -D warnings`, workspace/web tests, and `openspec validate --all` checks must pass before opening a PR.

---

## 3. Subagent Delegation

Delegate self-contained boilerplate (structs, `From`/`Into`, builders), binary codecs/match arms, SQL queries/migrations, and unit/property test suites to subagents when available. Keep the primary orchestrator focused on architecture, OpenSpec planning, cross-crate integration, and quality gate verification.

---

## 4. Workspace Skills Index

Load the relevant skill from `.agents/skills/` when performing these workflows:

| Skill | When to Load |
| :--- | :--- |
| [`quality-gates`](.agents/skills/quality-gates/SKILL.md) | Before opening a PR or verifying CI checks (Rust, WASM, Web, K8s, OpenSpec) |
| [`git-pr-workflow`](.agents/skills/git-pr-workflow/SKILL.md) | Branching, conventional commits, `gh pr create`, and squash auto-merge |
| [`code-review`](.agents/skills/code-review/SKILL.md) | Reviewing PRs, diffs, or OpenSpec architectural proposals |
| [`rust-testing-and-debugging`](.agents/skills/rust-testing-and-debugging/SKILL.md) | Targeted tests, Postgres storage tests, `llvm-cov`, and `cargo-mutants` |
| [`k8s-cluster-ops`](.agents/skills/k8s-cluster-ops/SKILL.md) | Local `k3d` cluster, Kustomize overlay validation, load/chaos testing |
| [`web-and-wasm-dev`](.agents/skills/web-and-wasm-dev/SKILL.md) | `web/` Three.js client, `shardspan-client-wasm`, local playtesting, Playwright E2E |
| [`gameplay-plugin-authoring`](.agents/skills/gameplay-plugin-authoring/SKILL.md) | Adding `GameplayPlugin` modules, `module_id`s, ECS components, or `crates/plugins/*` |
| [`wire-protocol-and-schema`](.agents/skills/wire-protocol-and-schema/SKILL.md) | Evolving `crates/schema` (`0x4D4D` framing, quantizers, `client-wasm` sync) |
| [`openspec-propose`](.agents/skills/openspec-propose/SKILL.md) / [`openspec-pro-workflow`](.agents/skills/openspec-pro-workflow/SKILL.md) | Proposing new OpenSpec changes (and Pro architectural review) |
| [`openspec-apply-change`](.agents/skills/openspec-apply-change/SKILL.md) / [`openspec-verify-change`](.agents/skills/openspec-verify-change/SKILL.md) / [`openspec-archive-change`](.agents/skills/openspec-archive-change/SKILL.md) | Implementing, verifying, and archiving OpenSpec changes |
