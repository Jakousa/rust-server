//! Cluster Mutual TLS (mTLS) Configuration and PEM Validation.
//!
//! Provides environment-driven loading and validation of cluster CA, node certificate,
//! private key PEM files, and expected cluster trust domain (`CLUSTER_TLS_*`).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Environment variable for the cluster CA certificate PEM file path.
pub const ENV_CLUSTER_TLS_CA_CERT: &str = "CLUSTER_TLS_CA_CERT";
/// Environment variable for the service/node certificate PEM file path.
pub const ENV_CLUSTER_TLS_CERT: &str = "CLUSTER_TLS_CERT";
/// Environment variable for the service/node private key PEM file path.
pub const ENV_CLUSTER_TLS_KEY: &str = "CLUSTER_TLS_KEY";
/// Environment variable for the cluster mTLS trust domain / SAN DNS name.
pub const ENV_CLUSTER_TLS_DOMAIN: &str = "CLUSTER_TLS_DOMAIN";

const CERT_PEM_BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const CERT_PEM_END: &str = "-----END CERTIFICATE-----";

const KEY_PEM_HEADERS: [(&str, &str); 3] = [
    ("-----BEGIN PRIVATE KEY-----", "-----END PRIVATE KEY-----"),
    (
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----END RSA PRIVATE KEY-----",
    ),
    (
        "-----BEGIN EC PRIVATE KEY-----",
        "-----END EC PRIVATE KEY-----",
    ),
];

/// Errors returned when loading or validating [`ClusterTlsConfig`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ClusterTlsError {
    #[error("Missing or empty environment variable: {0}")]
    MissingEnvVar(&'static str),

    #[error("TLS file does not exist or is not a regular file: {path}")]
    InvalidPath { path: PathBuf },

    #[error("Failed to read TLS file {path}: {reason}")]
    IoError { path: PathBuf, reason: String },

    #[error("Invalid PEM content in {path}: {reason}")]
    InvalidPem { path: PathBuf, reason: String },

    #[error("Invalid cluster TLS domain '{domain}': {reason}")]
    InvalidDomain { domain: String, reason: String },
}

/// Validated cluster mTLS configuration for internal service-to-service communication.
#[derive(Clone, PartialEq, Eq)]
pub struct ClusterTlsConfig {
    ca_cert_path: PathBuf,
    cert_path: PathBuf,
    key_path: PathBuf,
    domain: String,
    ca_cert_pem: Vec<u8>,
    cert_pem: Vec<u8>,
    key_pem: Vec<u8>,
}

impl fmt::Debug for ClusterTlsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClusterTlsConfig")
            .field("ca_cert_path", &self.ca_cert_path)
            .field("cert_path", &self.cert_path)
            .field("key_path", &self.key_path)
            .field("domain", &self.domain)
            .field("ca_cert_pem_len", &self.ca_cert_pem.len())
            .field("cert_pem_len", &self.cert_pem.len())
            .field("key_pem", &"[REDACTED]")
            .finish()
    }
}

impl ClusterTlsConfig {
    /// Constructs and validates a [`ClusterTlsConfig`] from file paths and a trust domain.
    pub fn new(
        ca_cert_path: impl Into<PathBuf>,
        cert_path: impl Into<PathBuf>,
        key_path: impl Into<PathBuf>,
        domain: impl Into<String>,
    ) -> Result<Self, ClusterTlsError> {
        let ca_cert_path = ca_cert_path.into();
        let cert_path = cert_path.into();
        let key_path = key_path.into();
        let domain = validate_domain(domain.into())?;

        let ca_cert_pem = read_and_validate_cert_pem(&ca_cert_path)?;
        let cert_pem = read_and_validate_cert_pem(&cert_path)?;
        let key_pem = read_and_validate_key_pem(&key_path)?;

        Ok(Self {
            ca_cert_path,
            cert_path,
            key_path,
            domain,
            ca_cert_pem,
            cert_pem,
            key_pem,
        })
    }

    /// Loads and validates [`ClusterTlsConfig`] from process environment variables:
    /// `CLUSTER_TLS_CA_CERT`, `CLUSTER_TLS_CERT`, `CLUSTER_TLS_KEY`, and `CLUSTER_TLS_DOMAIN`.
    pub fn from_env() -> Result<Self, ClusterTlsError> {
        Self::from_env_with(|key| std::env::var(key).ok())
    }

    /// Loads [`ClusterTlsConfig`] if any `CLUSTER_TLS_*` variable is set, or returns `Ok(None)`
    /// when all four variables are unset/empty.
    pub fn from_env_optional() -> Result<Option<Self>, ClusterTlsError> {
        Self::from_env_optional_with(|key| std::env::var(key).ok())
    }

    /// Loads and validates [`ClusterTlsConfig`] using a custom environment lookup function.
    pub fn from_env_with<F>(mut get_env: F) -> Result<Self, ClusterTlsError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let ca_cert = require_env(&mut get_env, ENV_CLUSTER_TLS_CA_CERT)?;
        let cert = require_env(&mut get_env, ENV_CLUSTER_TLS_CERT)?;
        let key = require_env(&mut get_env, ENV_CLUSTER_TLS_KEY)?;
        let domain = require_env(&mut get_env, ENV_CLUSTER_TLS_DOMAIN)?;

        Self::new(ca_cert, cert, key, domain)
    }

    /// Optional variant of [`Self::from_env_with`].
    pub fn from_env_optional_with<F>(mut get_env: F) -> Result<Option<Self>, ClusterTlsError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let ca_cert = non_empty_env(&mut get_env, ENV_CLUSTER_TLS_CA_CERT);
        let cert = non_empty_env(&mut get_env, ENV_CLUSTER_TLS_CERT);
        let key = non_empty_env(&mut get_env, ENV_CLUSTER_TLS_KEY);
        let domain = non_empty_env(&mut get_env, ENV_CLUSTER_TLS_DOMAIN);

        if ca_cert.is_none() && cert.is_none() && key.is_none() && domain.is_none() {
            return Ok(None);
        }

        let ca_cert = ca_cert.ok_or(ClusterTlsError::MissingEnvVar(ENV_CLUSTER_TLS_CA_CERT))?;
        let cert = cert.ok_or(ClusterTlsError::MissingEnvVar(ENV_CLUSTER_TLS_CERT))?;
        let key = key.ok_or(ClusterTlsError::MissingEnvVar(ENV_CLUSTER_TLS_KEY))?;
        let domain = domain.ok_or(ClusterTlsError::MissingEnvVar(ENV_CLUSTER_TLS_DOMAIN))?;

        Self::new(ca_cert, cert, key, domain).map(Some)
    }

    /// Path to the cluster CA certificate PEM file.
    pub fn ca_cert_path(&self) -> &Path {
        &self.ca_cert_path
    }

    /// Path to the service/node certificate PEM file.
    pub fn cert_path(&self) -> &Path {
        &self.cert_path
    }

    /// Path to the service/node private key PEM file.
    pub fn key_path(&self) -> &Path {
        &self.key_path
    }

    /// Configured cluster trust domain / SAN DNS name.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// Validated CA certificate PEM bytes.
    pub fn ca_cert_pem(&self) -> &[u8] {
        &self.ca_cert_pem
    }

    /// Validated service/node certificate PEM bytes.
    pub fn cert_pem(&self) -> &[u8] {
        &self.cert_pem
    }

    /// Validated service/node private key PEM bytes.
    pub fn key_pem(&self) -> &[u8] {
        &self.key_pem
    }
}

fn non_empty_env<F>(get_env: &mut F, key: &'static str) -> Option<String>
where
    F: FnMut(&str) -> Option<String>,
{
    get_env(key).and_then(|val| {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn require_env<F>(get_env: &mut F, key: &'static str) -> Result<String, ClusterTlsError>
where
    F: FnMut(&str) -> Option<String>,
{
    non_empty_env(get_env, key).ok_or(ClusterTlsError::MissingEnvVar(key))
}

fn validate_domain(raw_domain: String) -> Result<String, ClusterTlsError> {
    let trimmed = raw_domain.trim();
    if trimmed.is_empty() {
        return Err(ClusterTlsError::InvalidDomain {
            domain: raw_domain,
            reason: "domain cannot be empty".to_string(),
        });
    }
    if trimmed.len() > 253 {
        return Err(ClusterTlsError::InvalidDomain {
            domain: trimmed.to_string(),
            reason: "domain exceeds 253 characters".to_string(),
        });
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '/')
    {
        return Err(ClusterTlsError::InvalidDomain {
            domain: trimmed.to_string(),
            reason: "domain contains invalid characters".to_string(),
        });
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') || trimmed.contains("..") {
        return Err(ClusterTlsError::InvalidDomain {
            domain: trimmed.to_string(),
            reason: "domain contains empty DNS labels".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

fn read_pem_file(path: &Path) -> Result<Vec<u8>, ClusterTlsError> {
    let metadata = fs::metadata(path).map_err(|_| ClusterTlsError::InvalidPath {
        path: path.to_path_buf(),
    })?;
    if !metadata.is_file() {
        return Err(ClusterTlsError::InvalidPath {
            path: path.to_path_buf(),
        });
    }

    fs::read(path).map_err(|err| ClusterTlsError::IoError {
        path: path.to_path_buf(),
        reason: err.to_string(),
    })
}

fn has_non_empty_pem_block(text: &str, begin: &str, end: &str) -> bool {
    if let Some(start_idx) = text.find(begin) {
        let after_begin = &text[start_idx + begin.len()..];
        if let Some(end_idx) = after_begin.find(end) {
            let body = after_begin[..end_idx].trim();
            return !body.is_empty();
        }
    }
    false
}

fn read_and_validate_cert_pem(path: &Path) -> Result<Vec<u8>, ClusterTlsError> {
    let bytes = read_pem_file(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| ClusterTlsError::InvalidPem {
        path: path.to_path_buf(),
        reason: "file is not valid UTF-8 PEM".to_string(),
    })?;

    if !has_non_empty_pem_block(text, CERT_PEM_BEGIN, CERT_PEM_END) {
        return Err(ClusterTlsError::InvalidPem {
            path: path.to_path_buf(),
            reason: "missing valid CERTIFICATE PEM block".to_string(),
        });
    }

    Ok(bytes)
}

fn read_and_validate_key_pem(path: &Path) -> Result<Vec<u8>, ClusterTlsError> {
    let bytes = read_pem_file(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| ClusterTlsError::InvalidPem {
        path: path.to_path_buf(),
        reason: "file is not valid UTF-8 PEM".to_string(),
    })?;

    let valid_key = KEY_PEM_HEADERS
        .iter()
        .any(|(begin, end)| has_non_empty_pem_block(text, begin, end));

    if !valid_key {
        return Err(ClusterTlsError::InvalidPem {
            path: path.to_path_buf(),
            reason: "missing valid PRIVATE KEY PEM block".to_string(),
        });
    }

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    const SAMPLE_CERT_PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A\n-----END CERTIFICATE-----\n";
    const SAMPLE_KEY_PEM: &str =
        "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n-----END PRIVATE KEY-----\n";

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "mmo_core_tls_{prefix}_{}_{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }

        fn write_file(&self, name: &str, contents: &str) -> PathBuf {
            let file_path = self.path.join(name);
            fs::write(&file_path, contents).expect("write temp file");
            file_path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn test_from_env_with_valid_pems_and_domain() {
        let dir = TempDirGuard::new("valid");
        let ca_path = dir.write_file("ca.pem", SAMPLE_CERT_PEM);
        let cert_path = dir.write_file("node.pem", SAMPLE_CERT_PEM);
        let key_path = dir.write_file("node-key.pem", SAMPLE_KEY_PEM);

        let mut env = HashMap::new();
        env.insert(
            ENV_CLUSTER_TLS_CA_CERT,
            ca_path.to_string_lossy().into_owned(),
        );
        env.insert(
            ENV_CLUSTER_TLS_CERT,
            cert_path.to_string_lossy().into_owned(),
        );
        env.insert(ENV_CLUSTER_TLS_KEY, key_path.to_string_lossy().into_owned());
        env.insert(ENV_CLUSTER_TLS_DOMAIN, "cluster.mmo.internal".to_string());

        let config = ClusterTlsConfig::from_env_with(|k| env.get(k).cloned())
            .expect("valid cluster TLS config should load");

        assert_eq!(config.ca_cert_path(), ca_path.as_path());
        assert_eq!(config.cert_path(), cert_path.as_path());
        assert_eq!(config.key_path(), key_path.as_path());
        assert_eq!(config.domain(), "cluster.mmo.internal");
        assert_eq!(config.ca_cert_pem(), SAMPLE_CERT_PEM.as_bytes());
        assert_eq!(config.cert_pem(), SAMPLE_CERT_PEM.as_bytes());
        assert_eq!(config.key_pem(), SAMPLE_KEY_PEM.as_bytes());

        let debug_str = format!("{config:?}");
        assert!(debug_str.contains("[REDACTED]"));
        assert!(!debug_str.contains("MIIEvQIBADAN"));
    }

    #[test]
    fn test_from_env_with_missing_env_var_fails() {
        let env: HashMap<&str, String> = HashMap::from([
            (ENV_CLUSTER_TLS_CA_CERT, "/tmp/ca.pem".to_string()),
            (ENV_CLUSTER_TLS_CERT, "/tmp/cert.pem".to_string()),
            (ENV_CLUSTER_TLS_DOMAIN, "cluster.local".to_string()),
        ]);

        let err = ClusterTlsConfig::from_env_with(|k| env.get(k).cloned()).unwrap_err();
        assert_eq!(err, ClusterTlsError::MissingEnvVar(ENV_CLUSTER_TLS_KEY));
    }

    #[test]
    fn test_from_env_optional_none_when_unset() {
        let empty: HashMap<&str, String> = HashMap::new();
        let res = ClusterTlsConfig::from_env_optional_with(|k| empty.get(k).cloned())
            .expect("unset optional env should return Ok(None)");
        assert!(res.is_none());
    }

    #[test]
    fn test_invalid_path_rejected() {
        let dir = TempDirGuard::new("missing_path");
        let ca_path = dir.write_file("ca.pem", SAMPLE_CERT_PEM);
        let cert_path = dir.write_file("node.pem", SAMPLE_CERT_PEM);
        let missing_key = dir.path.join("does_not_exist.pem");

        let err =
            ClusterTlsConfig::new(&ca_path, &cert_path, &missing_key, "cluster.local").unwrap_err();
        assert_eq!(err, ClusterTlsError::InvalidPath { path: missing_key });
    }

    #[test]
    fn test_invalid_pem_rejected() {
        let dir = TempDirGuard::new("bad_pem");
        let ca_path = dir.write_file("ca.pem", "not a pem certificate");
        let cert_path = dir.write_file("node.pem", SAMPLE_CERT_PEM);
        let key_path = dir.write_file("node-key.pem", SAMPLE_KEY_PEM);

        let err =
            ClusterTlsConfig::new(&ca_path, &cert_path, &key_path, "cluster.local").unwrap_err();
        assert!(matches!(err, ClusterTlsError::InvalidPem { .. }));

        // Also test empty PEM body
        let empty_key = dir.write_file(
            "empty-key.pem",
            "-----BEGIN PRIVATE KEY-----\n   \n-----END PRIVATE KEY-----\n",
        );
        let ca_valid = dir.write_file("ca_valid.pem", SAMPLE_CERT_PEM);
        let key_err =
            ClusterTlsConfig::new(&ca_valid, &cert_path, &empty_key, "cluster.local").unwrap_err();
        assert!(matches!(key_err, ClusterTlsError::InvalidPem { .. }));
    }

    #[test]
    fn test_invalid_domain_rejected() {
        let dir = TempDirGuard::new("bad_domain");
        let ca_path = dir.write_file("ca.pem", SAMPLE_CERT_PEM);
        let cert_path = dir.write_file("node.pem", SAMPLE_CERT_PEM);
        let key_path = dir.write_file("node-key.pem", SAMPLE_KEY_PEM);

        let err =
            ClusterTlsConfig::new(&ca_path, &cert_path, &key_path, "bad domain name").unwrap_err();
        assert!(matches!(err, ClusterTlsError::InvalidDomain { .. }));

        let dot_err =
            ClusterTlsConfig::new(&ca_path, &cert_path, &key_path, "bad..domain").unwrap_err();
        assert!(matches!(dot_err, ClusterTlsError::InvalidDomain { .. }));
    }
}
