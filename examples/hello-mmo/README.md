# `hello-mmo` — Minimal `GameplayPlugin` Starter

A standalone starter crate demonstrating how to build a decoupled MMO gameplay module on top of `shardspan-core`, `shardspan-node`, and `shardspan-schema` without modifying any core engine crates.

## What's Inside

- `HELLO_MODULE_ID` (`0x00B0`) — non-colliding 16-bit module identifier.
- `GreetingComponent` — serializable ECS component registered with `TypedComponentCodec`.
- `HelloPacketHandler` — `ModularPacketHandler` handling `SUB_OPCODE_GREET` (`0x0001`).
- `HelloMmoPlugin` — `GameplayPlugin` implementation wired into `TickSimulation`.

## Run Tests & Lints

```bash
cargo test --manifest-path examples/hello-mmo/Cargo.toml
cargo clippy --manifest-path examples/hello-mmo/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path examples/hello-mmo/Cargo.toml -- --check
```

## Run the Simulation Node

Start `shardspan-director` and `shardspan-gateway` from the workspace, then boot this example node:

```bash
NODE_ID=1 LISTEN_ADDR=127.0.0.1:50052 DIRECTOR_ADDR=http://127.0.0.1:50051 \
  cargo run --manifest-path examples/hello-mmo/Cargo.toml
```

See the full walkthrough in [`site/docs/quickstart.md`](../../site/docs/quickstart.md).
