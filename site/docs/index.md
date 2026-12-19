# Developer Documentation Portal

Welcome to the **Shardspan** Developer Documentation Portal — your unified technical reference for building, extending, and operating the genre-agnostic distributed Rust MMO engine.

## Documentation Guides

| Guide | Topics Covered |
| :--- | :--- |
| **[Build Your First MMO in 15 Minutes](/docs/quickstart)** | End-to-end starter walkthrough using `examples/hello-mmo/`: custom `module_id`, ECS component codec, `ModularPacketHandler`, local node + gateway boot, and client connection |
| **[Cluster Architecture](/docs/architecture)** | Edge gateway, cluster director, 20 Hz simulation loop, 2PC live migration, dual-game plugin composition, and Mermaid topology diagrams |
| **[Wire Protocol & Client SDK](/docs/wire-protocol)** | `0x4D4D` binary framing, LEB128 varints, fixed-point quantization, opcodes `0x0001..=0x001A`, WebTransport `/cert-hash`, and `shardspan-client-wasm` reconciliation |
| **[Gameplay Plugin Authoring](/docs/gameplay-plugins)** | `GameplayPlugin` trait, `PluginContext`, `EventQueue`, `module_id` allocation, and keeping core crates strictly genre-agnostic |
| **[Kubernetes Cluster Ops](/docs/kubernetes-ops)** | Local `k3d` lifecycle (`scripts/cluster.sh`), bot swarm load & chaos failover testing, Kustomize overlay validation, and dual-game namespaces |
| **[Cloud PoC Deployment](/docs/cloud-deployment)** | Cloud VM sizing, UDP/TCP firewall rules, sysctl QUIC tuning, domainless WebTransport TLS, and live `shardspan-loadtest` soak benchmarks |
| **[Deterministic Incident Replay](/docs/incident-replay)** | 20 Hz tick recording (`RollingRingRecorder`, `FileTickSink`), canonical FNV-1a state hashing, and headless `shardspan-replay` CLI debugging |

## Rustdoc API Reference

Browse the full generated Rust API documentation for every workspace crate (`shardspan_core`, `shardspan_schema`, `shardspan_node`, `shardspan_gateway`, `shardspan_director`, `shardspan_storage`, `shardspan_gameplay`, `shardspan_plugin_voxel`, `shardspan_client_wasm`, `shardspan_loadtest`):

- <a href="/api/index.html">Open Hosted Rustdoc API Reference (<code>/api/index.html</code>)</a>

## Quick Links

- **Product & Vision Overview**: [Landing Page](/)
- **Play Live Demo**: [Docker Compose & Web Visual Inspector](/#live-demo)
- **Dual-Game Proof**: [Medieval Village RPG vs. 6DoF Voxel Asteroid Miners](/#dual-game-proof)
- **Source Repository**: [Jakousa/shardspan on GitHub](https://github.com/Jakousa/shardspan)
