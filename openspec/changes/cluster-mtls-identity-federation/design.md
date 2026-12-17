# Design: Cluster mTLS & Identity Federation Foundation

## Context

This design establishes the foundational types and validation primitives for Epic #276 while keeping `mmo-core` strictly genre-agnostic and dependency-light, and keeping `crates/gateway/src/auth.rs` free of blocking I/O on hot authentication paths.

## Goals / Non-Goals

- **Goals**:
  - Provide a single, validated `ClusterTlsConfig` loader in `mmo-core` reusable by `mmo-gateway`, `mmo-director`, `mmo-node`, and `mmo-storage`.
  - Support zero-downtime JWT signing key rotation via `JwksKeyRing` keyed by JWT header `kid`.
  - Provide typed RBAC `Role` (`Player`, `Gm`, `Admin`) extraction from `JwtClaims`.
  - Define a clean `IdentityProvider` trait so future Steamworks, Epic Online Services (EOS), and remote OIDC discovery adapters can be plugged in without refactoring `EdgeAuthenticator`.
- **Non-Goals**:
  - Live HTTP/JWKS background polling or external Steam/EOS SDK network calls (deferred pending CEO Escalation Gate 2).
  - Wiring `tonic` mTLS server/client transport builders into `mmo-director`/`mmo-node` binaries (follow-up task in Epic #276).

## Decisions

### 1. Dependency-Free PEM & Path Validation in `mmo-core::tls`
- `mmo-core` does not depend on `rustls` or `tonic`. Adding heavy TLS crates to `mmo-core` would bloat all downstream crates including `mmo-gameplay`.
- Instead, `ClusterTlsConfig` reads the PEM files referenced by `CLUSTER_TLS_CA_CERT`, `CLUSTER_TLS_CERT`, and `CLUSTER_TLS_KEY`, verifies non-empty PEM headers/footers (`CERTIFICATE` and `PRIVATE KEY` / `RSA PRIVATE KEY` / `EC PRIVATE KEY`), validates `CLUSTER_TLS_DOMAIN` syntax, and exposes the raw PEM bytes and paths for transport crates (`tonic`/`rustls`) to consume.
- `Debug` is manually implemented on `ClusterTlsConfig` to redact private key material.

### 2. Multi-`kid` `JwksKeyRing` with Algorithm Pinning
- `JwksKeyRing` stores `HashMap<String, JwksKeyEntry>` behind `Arc<RwLock<_>>` (`std::sync::RwLock`, never held across `.await`).
- Each `JwksKeyEntry` pins its expected `jsonwebtoken::Algorithm` alongside its `DecodingKey`, `expires_at: Option<u64>`, and `revoked: bool`.
- Validation decodes the JWT header first, requires a non-empty `kid`, rejects unknown/revoked/expired keys, verifies `header.alg == entry.algorithm` (preventing algorithm-confusion attacks), and validates signature/claims.

### 3. Typed RBAC `Role` & `IdentityProvider` Trait
- `Role` orders `Player < Gm < Admin`. When `JwtClaims` contains both `role` and `roles`, `Role::from_claims` selects the highest-privilege valid role, defaulting to `Role::Player` when absent or unrecognized.
- `IdentityProvider` is synchronous (`fn verify(&self, credential: &str) -> Result<FederatedIdentity, AuthError>`) for this foundation, matching `EdgeAuthenticator::authenticate`.
