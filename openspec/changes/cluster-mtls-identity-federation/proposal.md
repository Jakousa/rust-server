---
issue: "#276"
status: proposed
---

# Proposal: Cluster mTLS & Identity Federation Foundation

## Why

Production multi-node MMO clusters require two foundational security layers:
1. **Service-to-Service Mutual TLS (mTLS)**: Internal gRPC and cluster control-plane traffic between `mmo-gateway`, `mmo-director`, `mmo-node`, and `mmo-storage` must be authenticated and encrypted using a shared cluster Certificate Authority (`CLUSTER_TLS_*`) so compromised or rogue pods cannot impersonate cluster nodes.
2. **Dynamic Key Rotation & Federated Identity**: `EdgeAuthenticator` currently validates JWTs against a single static key (`TokenValidator`) and returns raw role strings. Production identity federation requires a multi-`kid` `JwksKeyRing` supporting zero-downtime key rotation, expiry/revocation, typed RBAC (`Role`), and a pluggable `IdentityProvider` trait for upcoming Steam/EOS/OIDC adapters (pending CEO Escalation Gate 2).

## What Changes

- **Core Cluster TLS Configuration (`crates/core/src/tls.rs`)**:
  - Introduce `ClusterTlsConfig` and `ClusterTlsConfig::from_env()` reading `CLUSTER_TLS_CA_CERT`, `CLUSTER_TLS_CERT`, `CLUSTER_TLS_KEY`, and `CLUSTER_TLS_DOMAIN`.
  - Validate file existence, PEM structure (X.509 certificates and PKCS#8/RSA/EC private keys), and domain formatting at startup without introducing heavy TLS dependencies into `mmo-core`.
  - Export `pub mod tls;` from `crates/core/src/lib.rs` while preserving `#![forbid(unsafe_code)]`.
- **Gateway JWKS Key Ring, RBAC & Identity Federation (`crates/gateway/src/auth.rs`)**:
  - Introduce `Role` (`Player`, `Gm`, `Admin`) parsed case-insensitively from JWT `role` / `roles` claims (defaulting to `Player`, selecting highest privilege when multiple roles are present).
  - Introduce `JwksKeyRing` supporting multiple `kid` entries, per-key algorithm pinning, key expiry, explicit key revocation, and atomic zero-downtime key rollover.
  - Introduce the pluggable `IdentityProvider` trait and `FederatedIdentity` output type, with built-in implementations for `JwksKeyRing` and `TokenValidator`, ready for Steam/EOS/OIDC adapters.

## Capabilities

### New Capabilities
- `cluster-security`: Cluster-wide mTLS configuration loading/validation (`ClusterTlsConfig`) and gateway multi-`kid` JWKS rotation, RBAC `Role` extraction, and pluggable `IdentityProvider` federation.

### Modified Capabilities
- None (additive foundation; existing `EdgeAuthenticator::new_hs256` and `HandoverTicket` flows remain backwards-compatible).

## Impact

- `crates/core/src/tls.rs`, `crates/core/src/lib.rs`: New `tls` module; zero new crate dependencies; `#![forbid(unsafe_code)]` preserved.
- `crates/gateway/src/auth.rs`, `crates/gateway/src/lib.rs`: Extended auth primitives and re-exports; `#![forbid(unsafe_code)]` preserved.
- `openspec/changes/cluster-mtls-identity-federation/`: Design, spec, and task tracking for Epic #276 Foundation.
