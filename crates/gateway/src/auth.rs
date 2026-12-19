//! Edge Gateway Authentication and Zero-Trust Admission Control.
//!
//! Provides cryptographic JWT/OIDC token verification, cross-gateway handover
//! ticket validation, and identity binding for incoming client connections.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jsonwebtoken::{
    decode, decode_header, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use shardspan_core::guid::Guid;
use shardspan_schema::client::auth_error_codes;

use crate::handover::{HandoverError, HandoverRateLimiter, HandoverTicket};

/// Authentication errors occurring during token or ticket validation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuthError {
    #[error("Invalid token format or encoding: {0}")]
    InvalidToken(String),

    #[error("Token has expired")]
    ExpiredToken,

    #[error("Cryptographic signature verification failed")]
    InvalidSignature,

    #[error("Token claims validation failed: {0}")]
    InvalidClaims(String),

    #[error("Algorithm not allowed: {0}")]
    AlgorithmNotAllowed(String),

    #[error("Unknown JWKS key ID: {0}")]
    UnknownKeyId(String),

    #[error("JWKS key '{0}' has expired")]
    KeyExpired(String),

    #[error("JWKS key '{0}' has been revoked")]
    KeyRevoked(String),

    #[error("Handover ticket error: {0}")]
    Handover(#[from] HandoverError),

    #[error("Authentication timed out")]
    Timeout,

    #[error("Client protocol version mismatch")]
    VersionMismatch,
}

impl AuthError {
    /// Maps internal authentication error to standard client protocol error code.
    pub fn to_error_code(&self) -> u32 {
        match self {
            AuthError::InvalidToken(_) => auth_error_codes::INVALID_TOKEN,
            AuthError::ExpiredToken => auth_error_codes::EXPIRED_TOKEN,
            AuthError::InvalidSignature => auth_error_codes::INVALID_SIGNATURE,
            AuthError::InvalidClaims(_) => auth_error_codes::INVALID_CLAIMS,
            AuthError::AlgorithmNotAllowed(_) => auth_error_codes::INVALID_TOKEN,
            AuthError::UnknownKeyId(_) | AuthError::KeyRevoked(_) => {
                auth_error_codes::INVALID_SIGNATURE
            }
            AuthError::KeyExpired(_) => auth_error_codes::EXPIRED_TOKEN,
            AuthError::Handover(HandoverError::Expired) => auth_error_codes::EXPIRED_TOKEN,
            AuthError::Handover(HandoverError::InvalidSignature) => {
                auth_error_codes::INVALID_SIGNATURE
            }
            AuthError::Handover(HandoverError::RateLimited) => auth_error_codes::RATE_LIMITED,
            AuthError::Handover(_) => auth_error_codes::INVALID_TOKEN,
            AuthError::Timeout => auth_error_codes::TIMEOUT,
            AuthError::VersionMismatch => auth_error_codes::VERSION_MISMATCH,
        }
    }
}

/// Standard OIDC/JWT claims payload parsed from client identity tokens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JwtClaims {
    /// Subject identifier (numeric player GUID string or account ID).
    pub sub: String,
    /// Issuer URL or authority string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iss: Option<String>,
    /// Target audience identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aud: Option<String>,
    /// Expiration timestamp in seconds since UNIX epoch.
    pub exp: u64,
    /// Not before timestamp in seconds since UNIX epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nbf: Option<u64>,
    /// Issued at timestamp in seconds since UNIX epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iat: Option<u64>,
    /// Optional explicit raw 64-bit GUID override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guid: Option<u64>,
    /// Optional user authorization role (singular claim).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Optional user authorization roles (plural claim).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
}

/// RBAC authorization role assigned to an authenticated session.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Standard player role (default when no elevated role claim is present).
    #[default]
    Player,
    /// Game Master / moderator role.
    Gm,
    /// Cluster or game administrator role.
    Admin,
}

impl Role {
    /// Returns the canonical lowercase string representation of the role.
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Player => "player",
            Role::Gm => "gm",
            Role::Admin => "admin",
        }
    }

    /// Parses a role string case-insensitively.
    pub fn from_str_lossy(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "player" => Some(Role::Player),
            "gm" | "game_master" | "gamemaster" => Some(Role::Gm),
            "admin" | "administrator" => Some(Role::Admin),
            _ => None,
        }
    }

    /// Extracts the highest-privilege [`Role`] from [`JwtClaims`] (`role` and `roles`),
    /// defaulting to [`Role::Player`] when absent or unrecognized.
    pub fn from_claims(claims: &JwtClaims) -> Self {
        let mut highest: Option<Role> = None;

        if let Some(ref single) = claims.role {
            if let Some(parsed) = Self::from_str_lossy(single) {
                highest = Some(highest.map_or(parsed, |curr| curr.max(parsed)));
            }
        }

        if let Some(ref many) = claims.roles {
            for raw in many {
                if let Some(parsed) = Self::from_str_lossy(raw) {
                    highest = Some(highest.map_or(parsed, |curr| curr.max(parsed)));
                }
            }
        }

        highest.unwrap_or(Role::Player)
    }
}

impl FromStr for Role {
    type Err = AuthError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_str_lossy(s)
            .ok_or_else(|| AuthError::InvalidClaims(format!("Unrecognized RBAC role: '{s}'")))
    }
}

/// Cryptographic JWT validator enforcing strict algorithm whitelisting and claims validation.
#[derive(Clone)]
pub struct TokenValidator {
    algorithm: Algorithm,
    decoding_key: DecodingKey,
    expected_issuer: Option<String>,
    expected_audience: Option<String>,
}

impl TokenValidator {
    /// Creates a new validator using HMAC-SHA256 (HS256) and a shared secret.
    pub fn new_hs256(
        secret: &[u8],
        expected_issuer: Option<String>,
        expected_audience: Option<String>,
    ) -> Self {
        Self {
            algorithm: Algorithm::HS256,
            decoding_key: DecodingKey::from_secret(secret),
            expected_issuer,
            expected_audience,
        }
    }

    /// Creates a new validator using Ed25519 (EdDSA) and a public key in PEM or DER format.
    pub fn new_eddsa(
        public_key_pem: &[u8],
        expected_issuer: Option<String>,
        expected_audience: Option<String>,
    ) -> Result<Self, AuthError> {
        let decoding_key = DecodingKey::from_ed_pem(public_key_pem)
            .map_err(|e| AuthError::InvalidToken(e.to_string()))?;
        Ok(Self {
            algorithm: Algorithm::EdDSA,
            decoding_key,
            expected_issuer,
            expected_audience,
        })
    }

    /// Creates a new validator using RSA (RS256) and an RSA public key in PEM format.
    pub fn new_rs256(
        public_key_pem: &[u8],
        expected_issuer: Option<String>,
        expected_audience: Option<String>,
    ) -> Result<Self, AuthError> {
        let decoding_key = DecodingKey::from_rsa_pem(public_key_pem)
            .map_err(|e| AuthError::InvalidToken(e.to_string()))?;
        Ok(Self {
            algorithm: Algorithm::RS256,
            decoding_key,
            expected_issuer,
            expected_audience,
        })
    }

    /// Validates an incoming JWT token string and returns parsed claims on success.
    pub fn validate(&self, token_str: &str) -> Result<JwtClaims, AuthError> {
        decode_and_validate_jwt(
            token_str,
            self.algorithm,
            &self.decoding_key,
            self.expected_issuer.as_deref(),
            self.expected_audience.as_deref(),
        )
    }

    /// Resolves an authoritative `Guid` from validated claims.
    pub fn resolve_guid(claims: &JwtClaims) -> Result<Guid, AuthError> {
        if let Some(raw_guid) = claims.guid {
            return Ok(Guid::from_raw(raw_guid));
        }

        if let Ok(raw_numeric) = claims.sub.parse::<u64>() {
            return Ok(Guid::from_raw(raw_numeric));
        }

        Err(AuthError::InvalidClaims(format!(
            "Subject '{}' cannot be converted into entity GUID",
            claims.sub
        )))
    }
}

fn decode_and_validate_jwt(
    token_str: &str,
    algorithm: Algorithm,
    decoding_key: &DecodingKey,
    expected_issuer: Option<&str>,
    expected_audience: Option<&str>,
) -> Result<JwtClaims, AuthError> {
    // Enforce strict allowed algorithms and reject 'none' or unapproved algorithms
    let mut validation = Validation::new(algorithm);
    validation.algorithms = vec![algorithm];
    validation.validate_exp = true;
    validation.leeway = 60; // 60 seconds clock skew tolerance

    if let Some(iss) = expected_issuer {
        validation.set_issuer(&[iss]);
    } else {
        validation.validate_nbf = false;
    }

    if let Some(aud) = expected_audience {
        validation.set_audience(&[aud]);
    } else {
        validation.aud = None;
    }

    let token_data = decode::<JwtClaims>(token_str, decoding_key, &validation).map_err(|err| {
        match err.kind() {
            jsonwebtoken::errors::ErrorKind::ExpiredSignature => AuthError::ExpiredToken,
            jsonwebtoken::errors::ErrorKind::InvalidSignature => AuthError::InvalidSignature,
            jsonwebtoken::errors::ErrorKind::InvalidAlgorithmName
            | jsonwebtoken::errors::ErrorKind::InvalidAlgorithm => {
                AuthError::AlgorithmNotAllowed("Algorithm not permitted".to_string())
            }
            jsonwebtoken::errors::ErrorKind::InvalidIssuer
            | jsonwebtoken::errors::ErrorKind::InvalidAudience => {
                AuthError::InvalidClaims(err.to_string())
            }
            _ => AuthError::InvalidToken(err.to_string()),
        }
    })?;

    Ok(token_data.claims)
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn collect_raw_roles(claims: &JwtClaims) -> Vec<String> {
    let mut raw_roles = claims.roles.clone().unwrap_or_default();
    if let Some(ref single) = claims.role {
        if !raw_roles.iter().any(|r| r == single) {
            raw_roles.push(single.clone());
        }
    }
    raw_roles
}

/// Entry in a [`JwksKeyRing`] representing a single verification key indexed by `kid`.
#[derive(Clone)]
pub struct JwksKeyEntry {
    /// Key ID (`kid`) matching the JWT header.
    pub kid: String,
    /// Pinned cryptographic verification algorithm for this key.
    pub algorithm: Algorithm,
    /// Public or symmetric decoding key.
    pub decoding_key: DecodingKey,
    /// Optional expiration timestamp (UNIX seconds); keys at or past expiry are rejected.
    pub expires_at: Option<u64>,
    /// Whether this key has been explicitly revoked.
    pub revoked: bool,
}

impl JwksKeyEntry {
    /// Creates a new active [`JwksKeyEntry`].
    pub fn new(
        kid: impl Into<String>,
        algorithm: Algorithm,
        decoding_key: DecodingKey,
        expires_at: Option<u64>,
    ) -> Self {
        Self {
            kid: kid.into(),
            algorithm,
            decoding_key,
            expires_at,
            revoked: false,
        }
    }
}

/// Multi-`kid` JWKS key ring supporting zero-downtime key rotation, key expiry, and revocation.
#[derive(Clone)]
pub struct JwksKeyRing {
    keys: Arc<RwLock<HashMap<String, JwksKeyEntry>>>,
    expected_issuer: Option<String>,
    expected_audience: Option<String>,
}

impl JwksKeyRing {
    /// Creates an empty [`JwksKeyRing`] with optional issuer and audience enforcement.
    pub fn new(expected_issuer: Option<String>, expected_audience: Option<String>) -> Self {
        Self {
            keys: Arc::new(RwLock::new(HashMap::new())),
            expected_issuer,
            expected_audience,
        }
    }

    /// Inserts or updates a key entry in the ring.
    pub fn add_key(&self, entry: JwksKeyEntry) {
        let mut guard = self.keys.write().expect("JwksKeyRing write lock poisoned");
        guard.insert(entry.kid.clone(), entry);
    }

    /// Convenience helper to add an HS256 key under `kid`.
    pub fn add_hs256_key(&self, kid: impl Into<String>, secret: &[u8], expires_at: Option<u64>) {
        self.add_key(JwksKeyEntry::new(
            kid,
            Algorithm::HS256,
            DecodingKey::from_secret(secret),
            expires_at,
        ));
    }

    /// Convenience helper to add an Ed25519 (EdDSA) PEM public key under `kid`.
    pub fn add_eddsa_key(
        &self,
        kid: impl Into<String>,
        public_key_pem: &[u8],
        expires_at: Option<u64>,
    ) -> Result<(), AuthError> {
        let decoding_key = DecodingKey::from_ed_pem(public_key_pem)
            .map_err(|e| AuthError::InvalidToken(e.to_string()))?;
        self.add_key(JwksKeyEntry::new(
            kid,
            Algorithm::EdDSA,
            decoding_key,
            expires_at,
        ));
        Ok(())
    }

    /// Convenience helper to add an RS256 PEM public key under `kid`.
    pub fn add_rs256_key(
        &self,
        kid: impl Into<String>,
        public_key_pem: &[u8],
        expires_at: Option<u64>,
    ) -> Result<(), AuthError> {
        let decoding_key = DecodingKey::from_rsa_pem(public_key_pem)
            .map_err(|e| AuthError::InvalidToken(e.to_string()))?;
        self.add_key(JwksKeyEntry::new(
            kid,
            Algorithm::RS256,
            decoding_key,
            expires_at,
        ));
        Ok(())
    }

    /// Marks an existing key as revoked so subsequent tokens signed with it are rejected.
    pub fn revoke_key(&self, kid: &str) -> bool {
        let mut guard = self.keys.write().expect("JwksKeyRing write lock poisoned");
        if let Some(entry) = guard.get_mut(kid) {
            entry.revoked = true;
            true
        } else {
            false
        }
    }

    /// Removes a key from the ring entirely.
    pub fn remove_key(&self, kid: &str) -> bool {
        let mut guard = self.keys.write().expect("JwksKeyRing write lock poisoned");
        guard.remove(kid).is_some()
    }

    /// Performs zero-downtime key rotation.
    ///
    /// When `retain_existing_grace` is `true`, existing non-revoked keys remain in the ring
    /// alongside `new_keys` so in-flight tokens signed with the previous key continue to validate
    /// until they expire. When `false`, the key ring is atomically replaced with `new_keys`.
    pub fn rotate_keys<I>(&self, new_keys: I, retain_existing_grace: bool)
    where
        I: IntoIterator<Item = JwksKeyEntry>,
    {
        let mut guard = self.keys.write().expect("JwksKeyRing write lock poisoned");
        if !retain_existing_grace {
            guard.clear();
        }
        for entry in new_keys {
            guard.insert(entry.kid.clone(), entry);
        }
    }

    /// Returns all non-revoked, unexpired `kid`s as of `now_secs`.
    pub fn active_kids(&self, now_secs: u64) -> Vec<String> {
        let guard = self.keys.read().expect("JwksKeyRing read lock poisoned");
        guard
            .values()
            .filter(|e| !e.revoked && e.expires_at.is_none_or(|exp| now_secs < exp))
            .map(|e| e.kid.clone())
            .collect()
    }

    /// Validates a JWT against the key ring using the current system clock.
    pub fn validate(&self, token_str: &str) -> Result<JwtClaims, AuthError> {
        self.validate_at(token_str, current_unix_secs())
    }

    /// Validates a JWT against the key ring at an explicit UNIX timestamp `now_secs`.
    pub fn validate_at(&self, token_str: &str, now_secs: u64) -> Result<JwtClaims, AuthError> {
        let header = decode_header(token_str)
            .map_err(|e| AuthError::InvalidToken(format!("Invalid JWT header: {e}")))?;

        let kid = header
            .kid
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| AuthError::InvalidToken("Missing 'kid' in JWT header".to_string()))?
            .to_string();

        let (algorithm, decoding_key) = {
            let guard = self.keys.read().expect("JwksKeyRing read lock poisoned");
            let entry = guard
                .get(&kid)
                .ok_or_else(|| AuthError::UnknownKeyId(kid.clone()))?;

            if entry.revoked {
                return Err(AuthError::KeyRevoked(kid));
            }
            if entry.expires_at.is_some_and(|exp| now_secs >= exp) {
                return Err(AuthError::KeyExpired(kid));
            }
            if header.alg != entry.algorithm {
                return Err(AuthError::AlgorithmNotAllowed(format!(
                    "Header algorithm {:?} does not match pinned key algorithm {:?}",
                    header.alg, entry.algorithm
                )));
            }
            (entry.algorithm, entry.decoding_key.clone())
        };

        decode_and_validate_jwt(
            token_str,
            algorithm,
            &decoding_key,
            self.expected_issuer.as_deref(),
            self.expected_audience.as_deref(),
        )
    }
}

/// Authenticated identity resolved by a pluggable [`IdentityProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FederatedIdentity {
    /// Unique provider identifier (e.g., `"oidc-jwks"`, `"steam"`, `"eos"`).
    pub provider: String,
    /// External account/subject identifier from the provider.
    pub external_id: String,
    /// Authoritative 64-bit entity GUID mapped for this identity.
    pub guid: Guid,
    /// Resolved RBAC role for this identity.
    pub role: Role,
    /// Raw role strings extracted from the provider credential.
    pub raw_roles: Vec<String>,
}

/// Pluggable identity verification trait for external federation adapters
/// (e.g., OIDC/JWKS, Steamworks Session Tickets, Epic Online Services).
pub trait IdentityProvider: Send + Sync {
    /// Unique provider identifier (e.g., `"oidc-jwks"`, `"steam"`, `"eos"`).
    fn provider_name(&self) -> &str;

    /// Verifies an incoming credential/token and returns the resolved [`FederatedIdentity`].
    fn verify(&self, credential: &str) -> Result<FederatedIdentity, AuthError>;
}

impl IdentityProvider for JwksKeyRing {
    fn provider_name(&self) -> &str {
        "oidc-jwks"
    }

    fn verify(&self, credential: &str) -> Result<FederatedIdentity, AuthError> {
        let claims = self.validate(credential)?;
        let guid = TokenValidator::resolve_guid(&claims)?;
        let role = Role::from_claims(&claims);
        let raw_roles = collect_raw_roles(&claims);
        Ok(FederatedIdentity {
            provider: self.provider_name().to_string(),
            external_id: claims.sub,
            guid,
            role,
            raw_roles,
        })
    }
}

impl IdentityProvider for TokenValidator {
    fn provider_name(&self) -> &str {
        "jwt"
    }

    fn verify(&self, credential: &str) -> Result<FederatedIdentity, AuthError> {
        let claims = self.validate(credential)?;
        let guid = TokenValidator::resolve_guid(&claims)?;
        let role = Role::from_claims(&claims);
        let raw_roles = collect_raw_roles(&claims);
        Ok(FederatedIdentity {
            provider: self.provider_name().to_string(),
            external_id: claims.sub,
            guid,
            role,
            raw_roles,
        })
    }
}

/// Result of successful client admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthResult {
    /// Authoritative entity identity.
    pub guid: Guid,
    /// Primary resolved RBAC role.
    pub role: Role,
    /// Authorized roles assigned to player.
    pub roles: Vec<String>,
    /// Whether authentication was performed via a cross-gateway handover ticket.
    pub is_handover: bool,
    /// Monotonic session epoch (e.g. from handover ticket or 1 for fresh session).
    pub session_epoch: u64,
}

/// Unified Edge Authenticator managing JWT/OIDC tokens, JWKS key rings, pluggable identity
/// providers, and handover ticket validation.
#[derive(Clone)]
pub struct EdgeAuthenticator {
    token_validator: Option<TokenValidator>,
    identity_provider: Option<Arc<dyn IdentityProvider>>,
    handover_secret: Option<Vec<u8>>,
    handover_rate_limiter: Arc<HandoverRateLimiter>,
    auth_timeout: Duration,
}

impl EdgeAuthenticator {
    /// Creates a new `EdgeAuthenticator` backed by an HS256 JWT validator.
    pub fn new_hs256(
        secret: &[u8],
        expected_issuer: Option<String>,
        expected_audience: Option<String>,
    ) -> Self {
        Self {
            token_validator: Some(TokenValidator::new_hs256(
                secret,
                expected_issuer,
                expected_audience,
            )),
            identity_provider: None,
            handover_secret: None,
            handover_rate_limiter: Arc::new(HandoverRateLimiter::new()),
            auth_timeout: Duration::from_secs(5),
        }
    }

    /// Creates a new `EdgeAuthenticator` with custom `TokenValidator`.
    pub fn with_validator(validator: TokenValidator) -> Self {
        Self {
            token_validator: Some(validator),
            identity_provider: None,
            handover_secret: None,
            handover_rate_limiter: Arc::new(HandoverRateLimiter::new()),
            auth_timeout: Duration::from_secs(5),
        }
    }

    /// Creates a new `EdgeAuthenticator` backed by a multi-`kid` [`JwksKeyRing`].
    pub fn with_jwks_keyring(keyring: JwksKeyRing) -> Self {
        Self::with_identity_provider(Arc::new(keyring))
    }

    /// Creates a new `EdgeAuthenticator` backed by a pluggable [`IdentityProvider`].
    pub fn with_identity_provider(provider: Arc<dyn IdentityProvider>) -> Self {
        Self {
            token_validator: None,
            identity_provider: Some(provider),
            handover_secret: None,
            handover_rate_limiter: Arc::new(HandoverRateLimiter::new()),
            auth_timeout: Duration::from_secs(5),
        }
    }

    /// Configures the shared secret for validating migrating `HandoverTicket` tokens.
    pub fn with_handover_secret(mut self, secret: Vec<u8>) -> Self {
        self.handover_secret = Some(secret);
        self
    }

    /// Sets the maximum allowable handshake timeout window.
    pub fn with_auth_timeout(mut self, timeout: Duration) -> Self {
        self.auth_timeout = timeout;
        self
    }

    /// Returns the configured authentication timeout.
    pub fn auth_timeout(&self) -> Duration {
        self.auth_timeout
    }

    /// Authenticates an incoming token string.
    ///
    /// Supports standard JWT format (`header.payload.signature`) as well as base64-encoded `HandoverTicket`.
    pub fn authenticate(&self, token_str: &str) -> Result<AuthResult, AuthError> {
        metrics::counter!("mmo_gateway_auth_attempts_total").increment(1);

        // Check if token is a 3-part JWT
        let parts: Vec<&str> = token_str.split('.').collect();
        if parts.len() == 3 {
            if let Some(ref provider) = self.identity_provider {
                match provider.verify(token_str) {
                    Ok(identity) => {
                        metrics::counter!("mmo_gateway_auth_success_total").increment(1);
                        return Ok(AuthResult {
                            guid: identity.guid,
                            role: identity.role,
                            roles: identity.raw_roles,
                            is_handover: false,
                            session_epoch: 1,
                        });
                    }
                    Err(e) => {
                        let reason = auth_error_metric_reason(&e);
                        metrics::counter!("mmo_gateway_auth_failures_total", "reason" => reason)
                            .increment(1);
                        return Err(e);
                    }
                }
            }

            if let Some(ref validator) = self.token_validator {
                match validator.validate(token_str) {
                    Ok(claims) => {
                        let guid = TokenValidator::resolve_guid(&claims)?;
                        let role = Role::from_claims(&claims);
                        let roles = collect_raw_roles(&claims);
                        metrics::counter!("mmo_gateway_auth_success_total").increment(1);
                        return Ok(AuthResult {
                            guid,
                            role,
                            roles,
                            is_handover: false,
                            session_epoch: 1,
                        });
                    }
                    Err(e) => {
                        let reason = auth_error_metric_reason(&e);
                        metrics::counter!("mmo_gateway_auth_failures_total", "reason" => reason)
                            .increment(1);
                        return Err(e);
                    }
                }
            }
        }

        // Try parsing as base64 HandoverTicket if handover secret is configured
        if let Some(ref secret) = self.handover_secret {
            if let Ok(ticket_bytes) = data_encoding::BASE64URL_NOPAD
                .decode(token_str.as_bytes())
                .or_else(|_| data_encoding::BASE64.decode(token_str.as_bytes()))
            {
                if let Ok(ticket) = HandoverTicket::from_bytes(&ticket_bytes) {
                    match self
                        .handover_rate_limiter
                        .verify_and_consume(&ticket, secret)
                    {
                        Ok(()) => {
                            metrics::counter!("mmo_gateway_auth_success_total").increment(1);
                            return Ok(AuthResult {
                                guid: ticket.guid,
                                role: Role::Player,
                                roles: vec![],
                                is_handover: true,
                                session_epoch: ticket.session_epoch,
                            });
                        }
                        Err(HandoverError::RateLimited) => {
                            metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "rate_limited").increment(1);
                            return Err(AuthError::Handover(HandoverError::RateLimited));
                        }
                        Err(HandoverError::AlreadyConsumed) => {
                            metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "ticket_replayed").increment(1);
                            return Err(AuthError::Handover(HandoverError::AlreadyConsumed));
                        }
                        Err(_) => {}
                    }
                }
            }
        }

        // Fallback for non-JWT credentials when a custom IdentityProvider is configured
        if let Some(ref provider) = self.identity_provider {
            match provider.verify(token_str) {
                Ok(identity) => {
                    metrics::counter!("mmo_gateway_auth_success_total").increment(1);
                    return Ok(AuthResult {
                        guid: identity.guid,
                        role: identity.role,
                        roles: identity.raw_roles,
                        is_handover: false,
                        session_epoch: 1,
                    });
                }
                Err(e) => {
                    let reason = auth_error_metric_reason(&e);
                    metrics::counter!("mmo_gateway_auth_failures_total", "reason" => reason)
                        .increment(1);
                    return Err(e);
                }
            }
        }

        metrics::counter!("mmo_gateway_auth_failures_total", "reason" => "invalid_token")
            .increment(1);
        Err(AuthError::InvalidToken(
            "Unrecognized token format or missing validator".to_string(),
        ))
    }

    /// Convenience helper to create a signed test JWT for unit tests.
    pub fn create_test_jwt(
        guid: Guid,
        secret: &[u8],
        ttl_secs: u64,
        issuer: Option<&str>,
        audience: Option<&str>,
    ) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let claims = JwtClaims {
            sub: guid.raw().to_string(),
            iss: issuer.map(|s| s.to_string()),
            aud: audience.map(|s| s.to_string()),
            exp: now + ttl_secs,
            nbf: Some(now.saturating_sub(10)),
            iat: Some(now),
            guid: Some(guid.raw()),
            role: None,
            roles: Some(vec!["player".to_string()]),
        };

        encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(secret),
        )
        .expect("Encoding test JWT should succeed")
    }
}

fn auth_error_metric_reason(err: &AuthError) -> &'static str {
    match err {
        AuthError::ExpiredToken | AuthError::KeyExpired(_) => "expired",
        AuthError::InvalidSignature | AuthError::UnknownKeyId(_) | AuthError::KeyRevoked(_) => {
            "signature"
        }
        AuthError::AlgorithmNotAllowed(_) => "algorithm",
        AuthError::InvalidClaims(_) => "claims",
        _ => "invalid_token",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::guid::EntityType;

    const TEST_SECRET: &[u8] = b"super_secret_edge_authentication_key_1234567890";

    #[test]
    fn test_valid_jwt_authentication() {
        let guid = Guid::new(EntityType::Player, 1, 42);
        let auth = EdgeAuthenticator::new_hs256(
            TEST_SECRET,
            Some("mmo-auth".to_string()),
            Some("shardspan-gateway".to_string()),
        );

        let token = EdgeAuthenticator::create_test_jwt(
            guid,
            TEST_SECRET,
            3600,
            Some("mmo-auth"),
            Some("shardspan-gateway"),
        );

        let result = auth
            .authenticate(&token)
            .expect("authentication should pass");
        assert_eq!(result.guid, guid);
        assert!(!result.is_handover);
        assert_eq!(result.roles, vec!["player".to_string()]);
    }

    #[test]
    fn test_expired_jwt_authentication_rejected() {
        let guid = Guid::new(EntityType::Player, 1, 42);
        let auth = EdgeAuthenticator::new_hs256(TEST_SECRET, None, None);

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let claims = JwtClaims {
            sub: guid.raw().to_string(),
            iss: None,
            aud: None,
            exp: now - 100, // Expired in the past
            nbf: None,
            iat: Some(now - 200),
            guid: Some(guid.raw()),
            role: None,
            roles: None,
        };

        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(TEST_SECRET),
        )
        .unwrap();

        let err = auth.authenticate(&token).unwrap_err();
        assert_eq!(err, AuthError::ExpiredToken);
        assert_eq!(err.to_error_code(), auth_error_codes::EXPIRED_TOKEN);
    }

    #[test]
    fn test_tampered_jwt_signature_rejected() {
        let guid = Guid::new(EntityType::Player, 1, 42);
        let auth = EdgeAuthenticator::new_hs256(TEST_SECRET, None, None);

        let mut token = EdgeAuthenticator::create_test_jwt(guid, TEST_SECRET, 3600, None, None);
        // Tamper with the last signature character
        let last_char = if token.ends_with('A') { 'B' } else { 'A' };
        token.pop();
        token.push(last_char);

        let err = auth.authenticate(&token).unwrap_err();
        assert_eq!(err, AuthError::InvalidSignature);
        assert_eq!(err.to_error_code(), auth_error_codes::INVALID_SIGNATURE);
    }

    #[test]
    fn test_wrong_issuer_and_audience_rejected() {
        let guid = Guid::new(EntityType::Player, 1, 42);
        let auth = EdgeAuthenticator::new_hs256(
            TEST_SECRET,
            Some("correct-issuer".to_string()),
            Some("correct-audience".to_string()),
        );

        let token = EdgeAuthenticator::create_test_jwt(
            guid,
            TEST_SECRET,
            3600,
            Some("wrong-issuer"),
            Some("correct-audience"),
        );

        let err = auth.authenticate(&token).unwrap_err();
        assert!(matches!(err, AuthError::InvalidClaims(_)));
    }

    #[test]
    fn test_handover_ticket_authentication() {
        let guid = Guid::new(EntityType::Player, 1, 999);
        let handover_secret = b"handover_cluster_shared_secret_key_987";
        let auth = EdgeAuthenticator::new_hs256(TEST_SECRET, None, None)
            .with_handover_secret(handover_secret.to_vec());

        let ticket = HandoverTicket::create(guid, 555, 2, "gw-us-east", handover_secret, 10000);
        let ticket_bytes = ticket.to_bytes();
        let token = data_encoding::BASE64URL_NOPAD.encode(&ticket_bytes);

        let result = auth
            .authenticate(&token)
            .expect("handover ticket should authenticate");
        assert_eq!(result.guid, guid);
        assert!(result.is_handover);
        assert_eq!(result.session_epoch, 2);
    }

    #[test]
    fn test_algorithm_none_rejected() {
        let auth = EdgeAuthenticator::new_hs256(TEST_SECRET, None, None);
        // Header {"alg": "none", "typ": "JWT"} in base64url is "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0"
        let header = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0";
        let claims = JwtClaims {
            sub: "42".to_string(),
            iss: None,
            aud: None,
            exp: 9999999999,
            nbf: None,
            iat: None,
            guid: Some(42),
            role: None,
            roles: None,
        };
        let claims_json = serde_json::to_string(&claims).unwrap();
        let payload = data_encoding::BASE64URL_NOPAD.encode(claims_json.as_bytes());
        let none_token = format!("{}.{}.", header, payload);

        let err = auth.authenticate(&none_token).unwrap_err();
        assert!(
            matches!(
                err,
                AuthError::AlgorithmNotAllowed(_) | AuthError::InvalidToken(_)
            ),
            "Expected algorithm rejection, got {:?}",
            err
        );
    }

    #[test]
    fn test_handover_ticket_replay_rejected() {
        let guid = Guid::new(EntityType::Player, 1, 999);
        let handover_secret = b"handover_cluster_shared_secret_key_987";
        let auth = EdgeAuthenticator::new_hs256(TEST_SECRET, None, None)
            .with_handover_secret(handover_secret.to_vec());

        let ticket = HandoverTicket::create(guid, 556, 3, "gw-us-east", handover_secret, 10_000);
        let token = data_encoding::BASE64URL_NOPAD.encode(&ticket.to_bytes());

        // First presentation succeeds
        assert!(auth.authenticate(&token).is_ok());

        // Replay of the same ticket must be rejected
        assert!(
            auth.authenticate(&token).is_err(),
            "Replaying a consumed HandoverTicket must fail authentication"
        );
    }

    fn sign_hs256_with_kid(
        guid: Guid,
        kid: &str,
        secret: &[u8],
        role: Option<&str>,
        roles: Option<Vec<&str>>,
    ) -> String {
        let now = current_unix_secs();
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(kid.to_string());
        let claims = JwtClaims {
            sub: guid.raw().to_string(),
            iss: Some("mmo-auth".to_string()),
            aud: Some("shardspan-gateway".to_string()),
            exp: now + 3600,
            nbf: None,
            iat: Some(now),
            guid: Some(guid.raw()),
            role: role.map(str::to_string),
            roles: roles.map(|r| r.into_iter().map(str::to_string).collect()),
        };
        encode(&header, &claims, &EncodingKey::from_secret(secret)).expect("encode JWT")
    }

    #[test]
    fn test_jwks_keyring_rotation_zero_downtime() {
        let guid = Guid::new(EntityType::Player, 1, 777);
        let secret_v1 = b"jwks_secret_key_version_1_1234567890";
        let secret_v2 = b"jwks_secret_key_version_2_0987654321";

        let ring = JwksKeyRing::new(
            Some("mmo-auth".to_string()),
            Some("shardspan-gateway".to_string()),
        );
        ring.add_hs256_key("kid-1", secret_v1, None);

        let token_v1 = sign_hs256_with_kid(guid, "kid-1", secret_v1, None, None);
        assert!(ring.validate(&token_v1).is_ok());

        // Zero-downtime rollover: add kid-2 while keeping kid-1 in grace window
        ring.rotate_keys(
            [JwksKeyEntry::new(
                "kid-2",
                Algorithm::HS256,
                DecodingKey::from_secret(secret_v2),
                None,
            )],
            true,
        );

        let token_v2 = sign_hs256_with_kid(guid, "kid-2", secret_v2, Some("gm"), None);
        assert!(ring.validate(&token_v1).is_ok());
        assert!(ring.validate(&token_v2).is_ok());

        let auth = EdgeAuthenticator::with_jwks_keyring(ring.clone());
        let res = auth.authenticate(&token_v2).expect("kid-2 should auth");
        assert_eq!(res.guid, guid);
        assert_eq!(res.role, Role::Gm);

        // Hard rollover: drop kid-1, keep only kid-2
        ring.rotate_keys(
            [JwksKeyEntry::new(
                "kid-2",
                Algorithm::HS256,
                DecodingKey::from_secret(secret_v2),
                None,
            )],
            false,
        );
        assert_eq!(
            ring.validate(&token_v1).unwrap_err(),
            AuthError::UnknownKeyId("kid-1".to_string())
        );
        assert!(ring.validate(&token_v2).is_ok());
    }

    #[test]
    fn test_jwks_keyring_expired_and_revoked_and_unknown_kid_rejected() {
        let guid = Guid::new(EntityType::Player, 1, 888);
        let secret = b"jwks_secret_key_for_expiry_revocation";
        let now = current_unix_secs();

        let ring = JwksKeyRing::new(None, None);
        ring.add_hs256_key("kid-exp", secret, Some(now.saturating_sub(10)));
        ring.add_hs256_key("kid-rev", secret, Some(now + 3600));
        assert!(ring.revoke_key("kid-rev"));

        let tok_exp = sign_hs256_with_kid(guid, "kid-exp", secret, None, None);
        let tok_rev = sign_hs256_with_kid(guid, "kid-rev", secret, None, None);
        let tok_unk = sign_hs256_with_kid(guid, "kid-missing", secret, None, None);

        assert_eq!(
            ring.validate_at(&tok_exp, now).unwrap_err(),
            AuthError::KeyExpired("kid-exp".to_string())
        );
        assert_eq!(
            ring.validate_at(&tok_rev, now).unwrap_err(),
            AuthError::KeyRevoked("kid-rev".to_string())
        );
        assert_eq!(
            ring.validate_at(&tok_unk, now).unwrap_err(),
            AuthError::UnknownKeyId("kid-missing".to_string())
        );
    }

    #[test]
    fn test_rbac_role_extraction_from_claims() {
        let base_claims = |role: Option<&str>, roles: Option<Vec<&str>>| JwtClaims {
            sub: "42".to_string(),
            iss: None,
            aud: None,
            exp: 9999999999,
            nbf: None,
            iat: None,
            guid: Some(42),
            role: role.map(str::to_string),
            roles: roles.map(|r| r.into_iter().map(str::to_string).collect()),
        };

        assert_eq!(Role::from_claims(&base_claims(None, None)), Role::Player);
        assert_eq!(
            Role::from_claims(&base_claims(Some("unknown_role"), None)),
            Role::Player
        );
        assert_eq!(Role::from_claims(&base_claims(Some("GM"), None)), Role::Gm);
        assert_eq!(
            Role::from_claims(&base_claims(Some("player"), Some(vec!["gm", "Admin"]))),
            Role::Admin
        );
    }

    #[test]
    fn test_custom_identity_provider_integration() {
        struct MockSteamProvider;
        impl IdentityProvider for MockSteamProvider {
            fn provider_name(&self) -> &str {
                "steam"
            }

            fn verify(&self, credential: &str) -> Result<FederatedIdentity, AuthError> {
                if let Some(steam_id) = credential.strip_prefix("steam_ticket:") {
                    let raw: u32 = steam_id
                        .parse()
                        .map_err(|_| AuthError::InvalidToken("bad steam id".into()))?;
                    Ok(FederatedIdentity {
                        provider: "steam".to_string(),
                        external_id: steam_id.to_string(),
                        guid: Guid::new(EntityType::Player, 1, raw),
                        role: Role::Player,
                        raw_roles: vec!["player".to_string()],
                    })
                } else {
                    Err(AuthError::InvalidToken("not a steam ticket".into()))
                }
            }
        }

        let auth = EdgeAuthenticator::with_identity_provider(Arc::new(MockSteamProvider));
        let res = auth
            .authenticate("steam_ticket:12345")
            .expect("mock steam ticket should authenticate");
        assert_eq!(res.guid, Guid::new(EntityType::Player, 1, 12345));
        assert_eq!(res.role, Role::Player);
    }
}
