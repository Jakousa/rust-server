---
name: wire-protocol-and-schema
description: >-
  Evolve the 0x4D4D binary wire protocol, bit-packed codecs, fixed-point
  quantizers, and gRPC cluster schemas safely. Use when modifying crates/schema,
  PROTOCOL_VERSION, packet opcodes, or client-wasm decoders.
---

# Wire Protocol & Schema Evolution

`crates/schema` (`shardspan-schema`) defines the shared binary wire protocol (`PACKET_MAGIC = 0x4D4D`, `PROTOCOL_VERSION`, `HEADER_SIZE`, `MAX_PACKET_PAYLOAD_SIZE`, `ClientPacket`, `Opcode`), LEB128/bit-packing (`bitpack.rs`), fixed-point quantizers (`quantize.rs`), and internal gRPC cluster protos (`cluster`).

## 1. Safety & Compatibility Checklist

1. **Bounded Decoding**: Enforce `MAX_PACKET_PAYLOAD_SIZE` and strict length bounds on all variable-length fields so malformed packets return `ClientCodecError` instead of panicking or allocating unbounded memory.
2. **Protocol Versioning**: Bump or verify `PROTOCOL_VERSION` when changing framing or wire layouts, and keep golden byte-vector tests in `crates/schema` passing/updated.
3. **Sync Leaf Decoders**: Update `crates/client-wasm` (`shardspan-client-wasm`) and `web/` whenever client-facing packet opcodes or delta layouts change.
4. **Update SDK Docs**: Keep `docs/WIRE_PROTOCOL_AND_CLIENT_SDK.md` aligned with any wire-level changes.

## 2. Verification Commands

```bash
cargo test -p shardspan-schema
cargo clippy --package shardspan-client-wasm --target wasm32-unknown-unknown -- -D warnings
cargo mutants --package shardspan-schema --file crates/schema/src/quantize.rs --jobs 2 -- --lib quantize
```

Or run `./.agents/skills/quality-gates/scripts/check.sh` to execute all applicable gates automatically.
