# Developer Documentation Portal

Welcome to the **rust-server** Developer Documentation Portal — your unified technical reference for building, extending, and operating the genre-agnostic distributed Rust MMO engine.

## Documentation Guides

| Guide | Topics Covered |
| :--- | :--- |
| **[Build Your First MMO in 15 Minutes](/docs/quickstart)** | End-to-end starter walkthrough using `examples/hello-mmo/`: custom `module_id`, ECS component codec, `ModularPacketHandler`, local node + gateway boot, and client connection |
| **[Cluster Architecture](/docs/architecture)** | Edge gateway, cluster director, 20 Hz simulation loop, 2PC live migration, dual-game plugin composition, and Mermaid topology diagrams |
| **[Wire Protocol & Client SDK](/docs/wire-protocol)** | `0x4D4D` binary framing, LEB128 varints, fixed-point quantization, opcodes `0x0001..=0x001A`, WebTransport `/cert-hash`, and `mmo-client-wasm` reconciliation |
| **[Gameplay Plugin Authoring](/docs/gameplay-plugins)** | `GameplayPlugin` trait, `PluginContext`, `EventQueue`, `module_id` allocation, and keeping core crates strictly genre-agnostic |
| **[Kubernetes Cluster Ops](/docs/kubernetes-ops)** | Local `k3d` lifecycle (`scripts/cluster.sh`), bot swarm load & chaos failover testing, Kustomize overlay validation, and dual-game namespaces |
| **[Cloud PoC Deployment](/docs/cloud-deployment)** | Cloud VM sizing, UDP/TCP firewall rules, sysctl QUIC tuning, domainless WebTransport TLS, and live `mmo-loadtest` soak benchmarks |
| **[Deterministic Incident Replay](/docs/incident-replay)** | 20 Hz tick recording (`RollingRingRecorder`, `FileTickSink`), canonical FNV-1a state hashing, and headless `mmo-replay` CLI debugging |

## Rustdoc API Reference

Browse the full generated Rust API documentation for every workspace crate (`mmo_core`, `mmo_schema`, `mmo_node`, `mmo_gateway`, `mmo_director`, `mmo_storage`, `mmo_gameplay`, `mmo_plugin_voxel`, `mmo_client_wasm`, `mmo_loadtest`):

- <a href="/rust-server/api/index.html">Open Hosted Rustdoc API Reference (<code>/rust-server/api/index.html</code>)</a>

## Quick Links

- **Product & Vision Overview**: [Landing Page](/)
- **Play Live Demo**: [Docker Compose & Web Visual Inspector](/#live-demo)
- **Dual-Game Proof**: [Medieval Village RPG vs. 6DoF Voxel Asteroid Miners](/#dual-game-proof)
- **Source Repository**: [Jakousa/rust-server on GitHub](https://github.com/Jakousa/rust-server)
