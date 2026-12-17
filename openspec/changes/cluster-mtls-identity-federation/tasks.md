# Tasks: Cluster mTLS & Identity Federation Foundation (Epic #276)

- [x] **1. OpenSpec Proposal & Spec**
  - [x] Scaffold `openspec/changes/cluster-mtls-identity-federation/` via `openspec new change`
  - [x] Author `proposal.md` (`issue: "#276"`), `design.md`, `specs/cluster-security/spec.md`, and `tasks.md`
- [x] **2. Core Cluster mTLS Config (`mmo-core`)**
  - [x] Create `crates/core/src/tls.rs` with `ClusterTlsConfig` and `ClusterTlsConfig::from_env()` reading `CLUSTER_TLS_CA_CERT`, `CLUSTER_TLS_CERT`, `CLUSTER_TLS_KEY`, `CLUSTER_TLS_DOMAIN`
  - [x] Implement PEM/path/domain validation, secret-redacting `Debug`, and unit tests
  - [x] Export `pub mod tls;` in `crates/core/src/lib.rs` preserving `#![forbid(unsafe_code)]`
- [x] **3. Gateway JWKS, RBAC & Identity Federation (`mmo-gateway`)**
  - [x] Add `Role` (`Player`, `Gm`, `Admin`) and `JwtClaims.role` parsing in `crates/gateway/src/auth.rs`
  - [x] Add `JwksKeyRing` (multi-`kid`, rotation, expiry, revocation) and `IdentityProvider` trait
  - [x] Add unit tests for key rotation, expired/revoked key rejection, unknown `kid` rejection, and RBAC role extraction
- [ ] **4. Follow-Up (Post-Gate 2)**
  - [ ] Wire `ClusterTlsConfig` into `mmo-director`, `mmo-node`, and `mmo-storage` gRPC servers/clients
  - [ ] Implement concrete Steamworks, EOS, and remote OIDC discovery adapters implementing `IdentityProvider`
