---
name: openspec-pro-workflow
description: >-
  Rigorous engineering workflow combining OpenSpec 2.0 change proposals, Pro model
  architectural review subagent validation, review refinement, verified Rust/Web
  implementation with CI quality gates, and spec sync/archiving.
license: MIT
metadata:
  author: MMO Engineering Team
  version: "2.0"
---

# OpenSpec 2.0 + Pro Architectural Review Workflow

This skill codifies the standard engineering process used for major architectural changes, concurrency improvements, security hardening, and infrastructure upgrades in the MMO server codebase.

> **Note for Implementation Agents**: If an active change already exists under `openspec/changes/<change-name>/`, use the [`openspec-apply-change`](../openspec-apply-change/SKILL.md) skill to proceed directly to Stage 4 & Stage 5 using the existing `design.md` and `tasks.md` blueprint.

---

## The 5-Stage Cadence

```mermaid
flowchart TD
    S1["1. OpenSpec Proposal\n(openspec new change + Artifacts)"] --> S2["2. Pro Subagent Review\n(Architectural Assessment)"]
    S2 --> S3["3. Review Refinement\n(Update Specs, Design, Tasks)"]
    S3 --> S4["4. Implementation & Gates\n(Tests, Clippy, Web, Validate)"]
    S4 --> S5["5. Verify, Archive & PR\n(Sync Specs, Archive, Auto-Merge)"]
```

---

### Stage 1: OpenSpec Change Proposal

1. Scaffold the change using the OpenSpec 2.0 CLI (never create directories manually by hand):
   ```bash
   openspec new change "<change-name>"
   ```
2. Populate all required artifacts under `openspec/changes/<change-name>/`:
   - `proposal.md`: Context, motivation, scope, and non-goals.
   - `specs/<capability-domain>/<feature>/spec.md`: Formal delta spec (`## Purpose` for new capabilities, `## ADDED/MODIFIED/REMOVED/RENAMED Requirements`, `### Requirement: <Name>` with `SHALL`/`MUST`, and `#### Scenario: <Name>` with GIVEN/WHEN/THEN).
   - `design.md`: Technical architecture, data structures, concurrency models, and failure modes.
   - `tasks.md`: Numbered, granular `- [ ]` implementation tasks with concrete verification steps.
3. Validate the drafted change with the CLI:
   ```bash
   openspec validate "<change-name>"
   ```

---

### Stage 2: Pro Subagent Architectural Review

1. Spawn an independent architecture reviewer subagent using `invoke_subagent` following the criteria in [`code-review`](../code-review/SKILL.md):
   ```json
   {
     "TypeName": "self",
     "Role": "Architecture Reviewer",
     "Model": "pro",
     "Prompt": "Please conduct a rigorous architectural and code review of the newly drafted OpenSpec change for <change-name> using the .agents/skills/code-review/SKILL.md checklist.\n\nChange directory: openspec/changes/<change-name>\nFiles to examine:\n- proposal.md\n- specs/.../spec.md\n- design.md\n- tasks.md\n\nRelevant codebase files: ...\n\nReport findings under Summary, Critical Findings, Recommendations, and Verdict."
   }
   ```
2. Wait for the subagent to report its findings without polling.

---

### Stage 3: Review Incorporation & Artifact Refinement

1. Carefully analyze the review recommendations.
2. Update `design.md`, `specs/`, and `tasks.md` to incorporate all critical findings (e.g., lock ordering rules, test-safe static initializers, edge case handling, missing metrics or probes).
3. Re-run `openspec validate "<change-name>"` to confirm artifact validity before writing code.

---

### Stage 4: Granular Implementation & Quality Gates

1. Implement tasks sequentially according to `tasks.md` (or via [`openspec-apply-change`](../openspec-apply-change/SKILL.md)).
2. Keep edits focused and delegate self-contained boilerplate, codecs, SQL queries, and unit tests to subagents where appropriate.
3. Verify every module incrementally (see [`rust-testing-and-debugging`](../rust-testing-and-debugging/SKILL.md) and [`web-and-wasm-dev`](../web-and-wasm-dev/SKILL.md)).
4. Run all applicable CI quality gates via [`quality-gates`](../quality-gates/SKILL.md):
   ```bash
   ./.agents/skills/quality-gates/scripts/check.sh
   ```
5. Mark completed tasks `- [x]` in `tasks.md`.

---

### Stage 5: Verification, Spec Sync, Archive & PR Auto-Merge

1. Verify implementation coherence against the change artifacts (see [`openspec-verify-change`](../openspec-verify-change/SKILL.md)).
2. Sync delta specs into `openspec/specs/` and archive the completed change into `openspec/changes/archive/YYYY-MM-DD-<change-name>/` (using [`openspec-archive-change`](../openspec-archive-change/SKILL.md)), then verify all specs:
   ```bash
   openspec validate --all
   ```
3. For infrastructure or Kubernetes changes, optionally validate on the local cluster (see [`k8s-cluster-ops`](../k8s-cluster-ops/SKILL.md)).
4. Branch, commit, push, open a Pull Request, and enable squash auto-merge following [`git-pr-workflow`](../git-pr-workflow/SKILL.md).
5. Report the completion summary with clickable file links and PR merge status.
