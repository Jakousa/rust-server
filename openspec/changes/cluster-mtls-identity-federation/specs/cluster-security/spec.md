# Cluster Security: mTLS Config, JWKS Rotation, RBAC & Identity Federation

## Purpose
Specifies environment-driven cluster mTLS configuration validation in `mmo-core`, multi-`kid` JWKS key ring rotation and revocation, RBAC role extraction, and the pluggable `IdentityProvider` trait in `mmo-gateway`.

---

## ADDED Requirements

### Requirement: Cluster mTLS Configuration Loading and Validation
`mmo-core::tls::ClusterTlsConfig` SHALL load and validate cluster mTLS configuration from `CLUSTER_TLS_CA_CERT`, `CLUSTER_TLS_CERT`, `CLUSTER_TLS_KEY`, and `CLUSTER_TLS_DOMAIN`.

#### Scenario: Valid PEM files and domain load successfully
- **GIVEN** readable PEM files containing valid `CERTIFICATE` blocks for `CLUSTER_TLS_CA_CERT` and `CLUSTER_TLS_CERT`, a valid `PRIVATE KEY` block for `CLUSTER_TLS_KEY`, and a valid `CLUSTER_TLS_DOMAIN` (e.g., `cluster.mmo.internal`)
- **WHEN** `ClusterTlsConfig::from_env()` is called
- **THEN** it SHALL return `Ok(ClusterTlsConfig)` with the configured paths, domain, and loaded PEM bytes
- **AND** its `Debug` output SHALL redact the private key contents.

#### Scenario: Missing environment variable or invalid PEM is rejected
- **GIVEN** a missing/empty `CLUSTER_TLS_*` variable, a nonexistent file path, a malformed PEM file lacking expected `BEGIN`/`END` markers, or an invalid domain containing whitespace
- **WHEN** `ClusterTlsConfig::from_env()` or `ClusterTlsConfig::new(...)` is called
- **THEN** it SHALL return `Err(ClusterTlsError)` describing the validation failure.

---

### Requirement: Multi-`kid` JWKS Key Ring with Rotation and Revocation
`mmo-gateway::auth::JwksKeyRing` SHALL support multiple signing keys indexed by `kid`, zero-downtime key rotation, key expiration, and explicit key revocation.

#### Scenario: Zero-downtime key rotation accepts both active keys
- **GIVEN** a `JwksKeyRing` with `kid-1` and `kid-2` both active and unexpired
- **WHEN** tokens signed with `kid-1` and `kid-2` are validated
- **THEN** both tokens SHALL validate successfully.

#### Scenario: Expired, revoked, or unknown `kid` is rejected
- **GIVEN** a `JwksKeyRing` containing an expired key `kid-exp`, a revoked key `kid-rev`, and no entry for `kid-unknown`
- **WHEN** tokens referencing `kid-exp`, `kid-rev`, or `kid-unknown` are validated
- **THEN** validation SHALL fail with an `AuthError` rejecting the expired, revoked, or unknown key.

---

### Requirement: RBAC Role Extraction and Pluggable IdentityProvider
`mmo-gateway::auth::Role` SHALL parse `Player`, `Gm`, and `Admin` from JWT `role` and `roles` claims, and `IdentityProvider` SHALL provide a pluggable verification interface.

#### Scenario: RBAC role extraction from claims
- **GIVEN** `JwtClaims` with `role: Some("admin")` or `roles: Some(vec!["player", "gm"])` or neither
- **WHEN** `Role::from_claims(&claims)` is evaluated
- **THEN** it SHALL return `Role::Admin` for `"admin"`, `Role::Gm` for `["player", "gm"]`, and `Role::Player` when no recognized role is present.

#### Scenario: Pluggable IdentityProvider verification
- **GIVEN** an `IdentityProvider` implementation (such as `JwksKeyRing`)
- **WHEN** `verify(credential)` is called with a valid token
- **THEN** it SHALL return `Ok(FederatedIdentity)` containing the provider name, external ID, resolved `Guid`, and `Role`.
