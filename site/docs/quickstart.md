# Build Your First MMO in 15 Minutes

This hands-on tutorial walks you through building a custom, decoupled MMO gameplay module using the [`examples/hello-mmo/`](https://github.com/Jakousa/shardspan/tree/main/examples/hello-mmo) starter crate — without modifying any core engine crates (`shardspan-core`, `shardspan-node`, `shardspan-schema`, `shardspan-gateway`, `shardspan-director`, or `shardspan-storage`).

By the end, you will have:
1. Defined a custom ECS component (`GreetingComponent`) with dynamic JSON/MessagePack serialization.
2. Registered a non-colliding `module_id` (`0x00B0`) and `ModularPacketHandler` (`HelloPacketHandler`).
3. Verified the full `TickSimulation` packet roundtrip with `cargo test`.
4. Booted a local `shardspan-director` + `hello-mmo` node + `shardspan-gateway` stack and connected a client.

---

## Prerequisites

- **Rust toolchain** (matching `rust-toolchain.toml`)
- **`protoc`** (Protocol Buffers compiler, required by `shardspan-schema`)
- **Node.js 20+** (optional, for running the Three.js Web Inspector in `web/`)

---

## Step 1 (0–4 min): Scaffold a Standalone Plugin Crate

`examples/hello-mmo/` is a standalone Cargo package (`[workspace]` in its `Cargo.toml`) that depends on `shardspan-core`, `shardspan-node`, and `shardspan-schema` via relative paths:

```toml
# examples/hello-mmo/Cargo.toml
[package]
name = "hello-mmo"
version = "0.1.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
shardspan-core = { path = "../../crates/core" }
shardspan-node = { path = "../../crates/node" }
shardspan-schema = { path = "../../crates/schema" }
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
tokio = { version = "1.42", features = ["full"] }
```

Next, define a serializable ECS component and request/response payloads in `examples/hello-mmo/src/lib.rs`:

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GreetingComponent {
    pub greeting_count: u32,
    pub last_message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreetRequest {
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreetResponse {
    pub greeting_count: u32,
    pub reply: String,
}
```

---

## Step 2 (4–8 min): Register `module_id` & `ModularPacketHandler`

Every plugin claims a unique 16-bit `module_id` so the simulation node's `ModularPacketRouter` can dispatch incoming `InteractionPacket` payloads without coupling core crates to game-specific opcodes:

| `module_id` | Plugin | Crate |
| :--- | :--- | :--- |
| `0x0002` | `VillagePlugin` | `crates/gameplay` |
| `0x0003` | `AsteroidMiningPlugin` | `crates/gameplay` |
| `0x00A0` | `VoxelTerrainPlugin` | `crates/plugins/voxel` |
| `0x00B0` | `HelloMmoPlugin` | `examples/hello-mmo` |

Implement `ModularPacketHandler` to decode `GreetRequest`, attach or update `GreetingComponent` on the player entity in `EntityStore`, and return an encoded `GreetResponse`:

```rust
pub const HELLO_MODULE_ID: u16 = 0x00B0;
pub const SUB_OPCODE_GREET: u16 = 0x0001;
pub const HELLO_GREET_ACTION_ID: u32 =
    ((HELLO_MODULE_ID as u32) << 16) | (SUB_OPCODE_GREET as u32);
```

When `TickSimulation` receives a `ClientPacket::Interaction` whose `action_id` is `HELLO_GREET_ACTION_ID`, it routes the payload to `HelloPacketHandler::handle(...)` and wraps any `Some(bytes)` return value in a `ClientPacket::InteractionResult` broadcast back to the player's session.

Finally, wire the component codec and packet handler in `GameplayPlugin::build`:

```rust
use shardspan_core::{GameplayPlugin, PluginContext};

pub struct HelloMmoPlugin;

impl GameplayPlugin for HelloMmoPlugin {
    fn id(&self) -> &'static str {
        "hello-mmo"
    }

    fn build(&self, ctx: &mut PluginContext) {
        ctx.codecs.register::<GreetingComponent>("hello_greeting");
        ctx.packets
            .register(HELLO_MODULE_ID, Box::new(HelloPacketHandler));
    }
}
```

---

## Step 3 (8–11 min): Run Unit & Integration Tests

Run the `hello-mmo` test suite and Clippy lints:

```bash
cargo test --manifest-path examples/hello-mmo/Cargo.toml
cargo clippy --manifest-path examples/hello-mmo/Cargo.toml --all-targets -- -D warnings
```

The included tests verify:
- **Codec & router registration**: `HelloMmoPlugin` registers `HELLO_MODULE_ID` (`0x00B0`) and roundtrips `GreetingComponent` via `ComponentCodecRegistry`.
- **End-to-end `TickSimulation` dispatch**: `sim.queue_client_input(...)` + `sim.drain_client_inputs()` routes `InteractionPacket` to `HelloPacketHandler`, updates `GreetingComponent` on the player entity, and emits `ClientPacket::InteractionResult` via `sim.drain_broadcast_jobs()`.
- **Error handling**: Missing entities return `PacketHandlerError::EntityNotFound` and unknown sub-opcodes return `PacketHandlerError::MalformedPayload`.

---

## Step 4 (11–13 min): Boot a Local Node + Gateway

`examples/hello-mmo/src/main.rs` boots a full authoritative 20 Hz simulation node with `HelloMmoPlugin` installed:

```rust
use hello_mmo::HelloMmoPlugin;
use shardspan_core::BoundingBox3D;
use shardspan_node::{run_node_daemon_with_sim, TickSimulation};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let node_id: u16 = std::env::var("NODE_ID")
        .unwrap_or_else(|_| "1".to_string())
        .parse()?;

    let bounds = BoundingBox3D::new((-100.0, -100.0, -100.0), (100.0, 100.0, 100.0));
    let mut sim = TickSimulation::new(node_id, bounds);
    sim.add_plugin(Box::new(HelloMmoPlugin));
    sim.init_plugins();

    run_node_daemon_with_sim(node_id, bounds, sim).await
}
```

Start the three-tier local stack in three terminals:

```bash
# Terminal 1: Cluster Director (topology & shard placement)
cargo run --bin shardspan-director
```

```bash
# Terminal 2: Your Hello MMO Simulation Node
NODE_ID=1 LISTEN_ADDR=127.0.0.1:50052 DIRECTOR_ADDR=http://127.0.0.1:50051 \
  cargo run --manifest-path examples/hello-mmo/Cargo.toml
```

```bash
# Terminal 3: Edge Gateway (WebTransport / WebSocket ingress)
LISTEN_ADDR=127.0.0.1:8080 DIRECTOR_ADDR=http://127.0.0.1:50051 DEFAULT_NODE_ADDR=127.0.0.1:50052 \
  cargo run --bin shardspan-gateway
```

> [!TIP]
> Want to see the full built-in Village RPG or 6DoF Asteroid Miners stacks instead? Run `./scripts/dev-local.sh village` or `./scripts/dev-local.sh asteroid` to launch Director, Node, Gateway, and the Vite Web Inspector with one command.

---

## Step 5 (13–15 min): Connect a Client

With `shardspan-gateway` listening on `127.0.0.1:8080`, you can connect either:

- **Browser Web Inspector (`web/`)**:
  ```bash
  cd web
  npm install
  GATEWAY=local npm run dev
  ```
  Open `http://localhost:5173` to authenticate via `AuthRequest` (`0x0011`) and interact with your node over WebTransport or WebSocket.
- **CLI / Loadtest Client (`shardspan-loadtest`)**:
  Use `shardspan-loadtest` or any `0x4D4D`-framed WebSocket/WebTransport client to send `ClientPacket::Interaction` (`0x0003`) with `action_id = 0x00B0_0001` and JSON payload `{"message":"MMO"}`. See the [Wire Protocol & Client SDK](/docs/wire-protocol) guide for the exact binary framing layout.

---

## Next Steps

- [Gameplay Plugin Authoring](/docs/gameplay-plugins) — `EventQueue`, `TickSystem`, `HookDispatcher`, and cross-plugin communication.
- [Cluster Architecture](/docs/architecture) — 20 Hz simulation loop, 2PC live entity migration, and dual-game plugin composition.
- [Wire Protocol & Client SDK](/docs/wire-protocol) — `0x4D4D` binary framing, LEB128 varints, and `shardspan-client-wasm`.
- [Kubernetes Cluster Ops](/docs/kubernetes-ops) — deploying custom node images to a local `k3d` cluster.
