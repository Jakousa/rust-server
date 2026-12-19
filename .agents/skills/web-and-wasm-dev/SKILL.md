---
name: web-and-wasm-dev
description: >-
  Develop, playtest, and verify the 3D Three.js browser client (web/) and Rust
  WebAssembly adapter (crates/client-wasm). Use when modifying frontend code,
  WASM bindings, or running local full-stack playtests.
---

# Web & WebAssembly Development

## 1. Leaf-Crate Boundary

`crates/client-wasm` (`shardspan-client-wasm`) and `web/` are strict leaf packages. Core server crates must never depend on `shardspan-client-wasm` or WASM browser bindings.

## 2. Local Full-Stack Playtesting

Run the full distributed stack locally using Docker Compose, native `cargo run` terminals, or the isolated dev runner (`scripts/dev-local.sh` when present on your branch):

```bash
# Option A: Docker Compose stack
docker compose up -d

# Option B: Native Rust daemons + Vite dev server (in separate terminals)
cargo run -p shardspan-director
cargo run --bin shardspan-village-node   # or: cargo run --bin shardspan-asteroid-node
cargo run -p shardspan-gateway
npm --prefix web run dev

# Option C: Isolated local dev runner (if scripts/dev-local.sh is present)
./scripts/dev-local.sh asteroid    # or: village | both
```

## 3. Vite Dev Server & Dual-Game Modes

```bash
npm --prefix web run dev           # Default Vite dev server
npm --prefix web run dev:local     # Proxy to local native gateway (GATEWAY=local)
npm --prefix web run dev:village   # VITE_GAME_MODE=village
npm --prefix web run dev:asteroid  # VITE_GAME_MODE=asteroid
npm --prefix web run build         # Production bundle
npm --prefix web run preview       # Preview production build
```

Browser URLs select cartridges via `?game=village` (default) or `?game=asteroid`. The client auto-discovers `/cert-hash` and connects via HTTP/3 WebTransport (`:4433/udp`), falling back automatically to WebSocket (`:8443/tcp`).

## 4. Verification Gates

Run all applicable checks after modifying `web/` or `crates/client-wasm`:

```bash
cargo clippy --package shardspan-client-wasm --target wasm32-unknown-unknown -- -D warnings
npm --prefix web test
npm --prefix web run build
npm --prefix web run test:e2e
```

For local Playwright E2E debugging, use `npm --prefix web run test:e2e:headed` or `npm --prefix web run test:e2e:ui`.
