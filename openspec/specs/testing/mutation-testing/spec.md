# Mutation Testing Specification

## Purpose
Ensures test suite rigor by verifying that code mutations introduced by `cargo-mutants` are reliably caught with zero surviving mutants across the nightly CI matrix.

## Requirements

### Requirement: Nightly Mutation Matrix
`.github/workflows/mutation-tests.yml` SHALL test `shardspan-schema`, `shardspan-storage`, `shardspan-core` (`crates/core/src/collision.rs`), `shardspan-node` (`crates/node/src/kinematics.rs`), and `shardspan-gameplay` (`crates/gameplay/src/trade.rs`) with zero missed mutants.

#### Scenario: Codec and boundary mutation testing in shardspan-schema
- **WHEN** mutations are introduced into packet decoders, encoders, enum converters, `Vec3::normalized()` (length `1e-6`), `LagCompensationPayload`, or truncated `Social*`/`Market*` packets
- **THEN** automated unit tests SHALL detect the mutation and assert exact boundary errors (`None`, `InvalidData`, `ClientCodecError::BufferTooShort`).

#### Scenario: Collision, kinematics, and trade modules
- **GIVEN** target files `crates/core/src/collision.rs`, `crates/node/src/kinematics.rs`, and `crates/gameplay/src/trade.rs`
- **WHEN** `cargo mutants` is executed against each module's unit tests (`-- --lib`)
- **THEN** all viable mutants SHALL be caught with zero missed mutants.

#### Scenario: Storage determinism and declarative exclusions
- **WHEN** mutation testing runs in headless unit test environments without external Postgres/Redis servers
- **THEN** `MemorySocialBus` publish tests SHALL fail within a bounded timeout rather than hanging
- **AND** time helper functions (`current_time_secs()`, `current_time_ms()`) SHALL be asserted `> 1_700_000_000`
- **AND** external service backend paths (`DbBackend::Postgres`, `RedisCache::remove_session`, `RedisSocialBus::publish`) SHALL be declaratively excluded in `.cargo/mutants.toml` `exclude_re`.
