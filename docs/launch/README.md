# Technical Launch Kit & Go-To-Market Collateral

This directory contains repeatable technical Go-To-Market (GTM) collateral for studio evaluation, community launches (Show HN, r/rust, Rust GameDev Newsletter), and architectural onboarding.

> [!IMPORTANT]
> **Escalation Gate 1 (CEO Sign-Off)**: [`SHOW_HN_LAUNCH_POST.md`](SHOW_HN_LAUNCH_POST.md) contains `[CEO REVIEW: final brand name / custom domain]` markers where final brand naming, custom domain, and live demo URLs should be confirmed before external publication.

## Contents

| Document | Audience | Purpose |
| :--- | :--- | :--- |
| [`CTO_EVALUATION_CHECKLIST.md`](CTO_EVALUATION_CHECKLIST.md) | CTOs, Principal Engineers, Technical Directors | **"Can this run our MMO?"** — Pass/fail technical evaluation checklist covering server authority, 3D Octree spatial scale, persistence & 2PC migration, HTTP/3 + `:8443` WSS transport, and zero-pollution architecture. |
| [`GENRE_BLUEPRINTS.md`](GENRE_BLUEPRINTS.md) | Game Architects, Gameplay Engineers | **Genre Blueprints** — Concrete architectural mappings for MMORPG (Village RPG), 6DoF Space Sim (Asteroid Miners), Voxel Survival Sandbox, and Social Metaverse onto `shardspan-core`, `shardspan-node`, `shardspan-gateway`, `shardspan-storage`, and `GameplayPlugin`. |
| [`SHOW_HN_LAUNCH_POST.md`](SHOW_HN_LAUNCH_POST.md) | Developer Community (Show HN, r/rust, Rust GameDev) | **Flagship Technical Launch Post** — Draft narrative covering the genre-agnostic Rust engine, HTTP/3 WebTransport + WSS fallback, 3D Octree live migration, and the dual-game proof (`shardspan-village-node` & `shardspan-asteroid-node`). |

## Related Documentation

- **System Architecture**: [`../../ARCHITECTURE.md`](../../ARCHITECTURE.md)
- **Repository Overview & Quickstart**: [`../../README.md`](../../README.md)
- **Wire Protocol & External Client SDK**: [`../WIRE_PROTOCOL_AND_CLIENT_SDK.md`](../WIRE_PROTOCOL_AND_CLIENT_SDK.md)
- **Cloud PoC Deployment & Live Benchmarks**: [`../CLOUD_POC_DEPLOYMENT.md`](../CLOUD_POC_DEPLOYMENT.md)
- **Engineering & Agent Guardrails**: [`../../AGENTS.md`](../../AGENTS.md)
