---
name: code-review
description: >-
  Structured architectural and security code review checklist for the MMO engine.
  Use when reviewing pull requests, local diffs, or OpenSpec design proposals.
---

# Code Review Checklist

Evaluate diffs, PRs, and architectural proposals against these five pillars:

## 1. Genre-Agnostic Core & Leaf-Crate Boundaries

- Verify `crates/core` (`shardspan-core`), `crates/node` (`shardspan-node`), `crates/schema` (`shardspan-schema`), `crates/storage` (`shardspan-storage`), `crates/gateway` (`shardspan-gateway`), and `crates/director` (`shardspan-director`) contain **zero** game-specific rules (no RPG stats, space flight, or voxel block arrays).
- Verify game mechanics live in `crates/gameplay` (`GameplayPlugin`) or `crates/plugins/*`.
- Verify `crates/client-wasm` and `web/` remain strict leaf packages with zero reverse dependencies from server crates.

## 2. Concurrency & Lock Ordering

- Check that `Mutex`/`RwLock` guards are never held across `.await` points.
- Check for `DashMap` re-entrant shard deadlocks (never hold a `Ref`/`RefMut` while accessing another key or calling external code).
- Prefer bounded channels with explicit backpressure over unbounded channels.
- Verify Two-Phase Live Entity Migration preserves zero-duplication and input freeze leases.

## 3. Server Authority & Anti-Cheat

- Verify elapsed time uses server monotonic clocks, not client-supplied timestamps.
- Verify kinematic bounds, RFC 1982 sequence continuity, and bounded decoding of untrusted wire inputs (no unbounded allocations or panics on malformed packets).

## 4. Wire Protocol & Persistence Safety

- Verify `0x4D4D` framing, `PROTOCOL_VERSION` compatibility, and golden byte-vector tests when touching `crates/schema`.
- Verify ACID and Two-Phase Commit (2PC) invariants for trading/container transfers in `crates/storage`.

## 5. Quality & Test Coverage

- Zero `clippy` warnings (`-D warnings`), no `dbg!` or `todo!` macros.
- Edge-case, boundary, and property tests accompany behavioral changes.

## Output Format

Report findings concisely under:
1. **Summary**
2. **Critical Findings** (blocking issues with file/line links)
3. **Recommendations** (non-blocking improvements)
4. **Verdict** (`APPROVED`, `APPROVED WITH MINOR ADJUSTMENTS`, or `CHANGES REQUESTED`)
