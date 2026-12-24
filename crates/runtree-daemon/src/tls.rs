use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SanType,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use runtree_core::paths::{ca_cert_path, ensure_secure_dir, expand_tilde_path, tls_dir_path};
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

pub struct LocalCa {
    pub cert: Certificate,
    pub key_pair: KeyPair,
    pub cert_path: PathBuf,
    pub cert_der: CertificateDer<'static>,
}

fn local_ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(DnType::CommonName, "runtree Local Development CA");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "runtree");
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
}

/// Ensures `~/.runtree/tls/ca.pem` & `ca-key.pem` exist, generating a persistent local Root CA once.
pub fn ensure_local_ca() -> RuntreeResult<LocalCa> {
    let dir = tls_dir_path()?;
    ensure_local_ca_in(&dir)
}

pub(crate) fn ensure_local_ca_in(dir: &std::path::Path) -> RuntreeResult<LocalCa> {
    ensure_secure_dir(dir)?;
    let cert_p = dir.join("ca.pem");
    let key_p = dir.join("ca-key.pem");

    if cert_p.is_file() && key_p.is_file() {
        let cert_pem = fs::read_to_string(&cert_p).map_err(|e| {
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!("Failed reading {}: {e}", cert_p.display()),
                ExitCode::GeneralError,
            )
        })?;
        let key_pem = fs::read_to_string(&key_p).map_err(|e| {
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!("Failed reading {}: {e}", key_p.display()),
                ExitCode::GeneralError,
            )
        })?;
        let key_pair = KeyPair::from_pem(&key_pem).map_err(|e| {
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!("Invalid CA private key: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let params = local_ca_params();
        let cert = params.self_signed(&key_pair).map_err(|e| {
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!("Failed reconstructing CA cert: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let mut reader = BufReader::new(cert_pem.as_bytes());
        let cert_der = rustls_pemfile::certs(&mut reader)
            .next()
            .transpose()
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!("Failed parsing CA PEM: {e}"),
                    ExitCode::GeneralError,
                )
            })?
            .ok_or_else(|| {
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    "No certificate found in ca.pem",
                    ExitCode::GeneralError,
                )
            })?;
        return Ok(LocalCa {
            cert,
            key_pair,
            cert_path: cert_p,
            cert_der,
        });
    }

    let params = local_ca_params();

    let key_pair = KeyPair::generate().map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed generating CA keypair: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    let cert = params.self_signed(&key_pair).map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed self-signing CA cert: {e}"),
            ExitCode::GeneralError,
        )
    })?;

    fs::write(&cert_p, cert.pem()).map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed writing CA cert: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    {
        let mut key_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&key_p)
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!("Failed creating CA key: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
        key_file
            .write_all(key_pair.serialize_pem().as_bytes())
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!("Failed writing CA key: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
    }
    let _ = fs::set_permissions(&key_p, fs::Permissions::from_mode(0o600));
    let _ = fs::set_permissions(&cert_p, fs::Permissions::from_mode(0o644));

    let cert_der = cert.der().clone();
    Ok(LocalCa {
        cert,
        key_pair,
        cert_path: cert_p,
        cert_der,
    })
}

const MAX_CERT_CACHE_ENTRIES: usize = 256;

struct BoundedCertCache {
    map: HashMap<String, Arc<CertifiedKey>>,
    order: VecDeque<String>,
}

impl BoundedCertCache {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, host: &str) -> Option<Arc<CertifiedKey>> {
        self.map.get(host).cloned()
    }

    fn insert(&mut self, host: String, key: Arc<CertifiedKey>) {
        if let Some(existing) = self.map.get_mut(&host) {
            *existing = key;
            return;
        }
        while self.map.len() >= MAX_CERT_CACHE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(host.clone());
        self.map.insert(host, key);
    }
}

/// On-the-fly SNI certificate resolver that mints & caches per-hostname leaf certificates
/// signed by `runtree`'s local Root CA (supporting arbitrarily deep `*.localhost` / `*.test` subdomains).
/// Bounded to `MAX_CERT_CACHE_ENTRIES` entries (FIFO eviction) so arbitrary SNI hostnames cannot leak RAM.
pub struct DynamicSniResolver {
    ca: LocalCa,
    cache: Mutex<BoundedCertCache>,
}

impl std::fmt::Debug for DynamicSniResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynamicSniResolver")
            .field("ca_path", &self.ca.cert_path)
            .finish()
    }
}

impl DynamicSniResolver {
    pub fn new(ca: LocalCa) -> Self {
        Self {
            ca,
            cache: Mutex::new(BoundedCertCache::new()),
        }
    }

    pub fn cached_len(&self) -> usize {
        self.cache.lock().map(|g| g.map.len()).unwrap_or(0)
    }

    pub fn resolve_for_host(&self, raw_host: &str) -> Option<Arc<CertifiedKey>> {
        let host = if raw_host.is_empty()
            || raw_host.len() > 253
            || raw_host
                .bytes()
                .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        {
            "localhost".to_string()
        } else {
            raw_host.to_ascii_lowercase()
        };
        if let Ok(guard) = self.cache.lock()
            && let Some(existing) = guard.get(&host)
        {
            return Some(existing);
        }
        let signed = self.sign_for_host(&host).ok()?;
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(host, signed.clone());
        }
        Some(signed)
    }

    fn sign_for_host(&self, host: &str) -> Result<Arc<CertifiedKey>, String> {
        let mut params =
            CertificateParams::new(vec![host.to_string()]).map_err(|e| e.to_string())?;
        params.distinguished_name.push(DnType::CommonName, host);
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            params.subject_alt_names = vec![SanType::IpAddress(ip)];
        }
        let leaf_key = KeyPair::generate().map_err(|e| e.to_string())?;
        let leaf_cert = params
            .signed_by(&leaf_key, &self.ca.cert, &self.ca.key_pair)
            .map_err(|e| e.to_string())?;

        let key_der = PrivateKeyDer::try_from(leaf_key.serialize_der())
            .map_err(|e| format!("Invalid leaf key DER: {e}"))?;
        let signing_key = rustls::crypto::ring::sign::any_supported_type(&key_der)
            .map_err(|e| format!("Unsupported signing key: {e}"))?;

        let chain = vec![leaf_cert.der().clone(), self.ca.cert_der.clone()];
        Ok(Arc::new(CertifiedKey::new(chain, signing_key)))
    }
}

impl ResolvesServerCert for DynamicSniResolver {
    fn resolve(&self, client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let raw = client_hello.server_name().unwrap_or("localhost");
        self.resolve_for_host(raw)
    }
}

/// Builds a `rustls::ServerConfig` using either user-supplied PEM cert/key or `runtree`'s dynamic local CA.
pub fn build_tls_server_config(
    custom_cert: Option<&str>,
    custom_key: Option<&str>,
) -> RuntreeResult<Arc<ServerConfig>> {
    build_tls_server_config_in(custom_cert, custom_key, None)
}

pub(crate) fn build_tls_server_config_in(
    custom_cert: Option<&str>,
    custom_key: Option<&str>,
    ca_dir: Option<&std::path::Path>,
) -> RuntreeResult<Arc<ServerConfig>> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());

    let mut config = if let (Some(cert_p), Some(key_p)) = (custom_cert, custom_key) {
        let cert_expanded = expand_tilde_path(cert_p);
        let key_expanded = expand_tilde_path(key_p);
        let cert_bytes = fs::read(&cert_expanded).map_err(|e| {
            RuntreeError::new(
                "TLS_CERT_ERROR",
                format!("Failed reading cert {cert_expanded}: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let key_bytes = fs::read(&key_expanded).map_err(|e| {
            RuntreeError::new(
                "TLS_CERT_ERROR",
                format!("Failed reading key {key_expanded}: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let certs: Vec<CertificateDer<'static>> =
            rustls_pemfile::certs(&mut BufReader::new(&cert_bytes[..]))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| {
                    RuntreeError::new(
                        "TLS_CERT_ERROR",
                        format!("Invalid cert PEM: {e}"),
                        ExitCode::GeneralError,
                    )
                })?;
        let key = rustls_pemfile::private_key(&mut BufReader::new(&key_bytes[..]))
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CERT_ERROR",
                    format!("Invalid key PEM: {e}"),
                    ExitCode::GeneralError,
                )
            })?
            .ok_or_else(|| {
                RuntreeError::new(
                    "TLS_CERT_ERROR",
                    "No private key found in key PEM",
                    ExitCode::GeneralError,
                )
            })?;

        ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| {
                RuntreeError::new("TLS_CONFIG_ERROR", e.to_string(), ExitCode::GeneralError)
            })?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| {
                RuntreeError::new("TLS_CONFIG_ERROR", e.to_string(), ExitCode::GeneralError)
            })?
    } else {
        let ca = match ca_dir {
            Some(dir) => ensure_local_ca_in(dir)?,
            None => ensure_local_ca()?,
        };
        let resolver = Arc::new(DynamicSniResolver::new(ca));
        ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| {
                RuntreeError::new("TLS_CONFIG_ERROR", e.to_string(), ExitCode::GeneralError)
            })?
            .with_no_client_auth()
            .with_cert_resolver(resolver)
    };

    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlsStatusInfo {
    pub ca_exists: bool,
    pub ca_cert_path: String,
    pub trusted: bool,
}

pub fn get_tls_status() -> RuntreeResult<TlsStatusInfo> {
    let cert_p = ca_cert_path()?;
    let ca_exists = cert_p.is_file();
    let trusted = if ca_exists {
        is_ca_trusted(&cert_p)
    } else {
        false
    };
    Ok(TlsStatusInfo {
        ca_exists,
        ca_cert_path: cert_p.to_string_lossy().to_string(),
        trusted,
    })
}

fn is_ca_trusted(cert_path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        Command::new("security")
            .args(["verify-cert", "-c"])
            .arg(cert_path)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cert_path;
        Path::new("/usr/local/share/ca-certificates/runtree-local-ca.crt").exists()
            || Path::new("/etc/pki/ca-trust/source/anchors/runtree-local-ca.crt").exists()
            || Path::new("/etc/ca-certificates/trust-source/anchors/runtree-local-ca.crt").exists()
    }
}

/// Ensures the local CA exists and installs it into the OS root trust store (`runtree tls trust`).
pub fn trust_local_ca() -> RuntreeResult<PathBuf> {
    let ca = ensure_local_ca()?;
    let cert_str = ca.cert_path.to_string_lossy().to_string();

    #[cfg(target_os = "macos")]
    {
        let status = Command::new("sudo")
            .args([
                "security",
                "add-trusted-cert",
                "-d",
                "-r",
                "trustRoot",
                "-k",
                "/Library/Keychains/System.keychain",
                &cert_str,
            ])
            .status()
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_TRUST_ERROR",
                    format!("Failed executing security add-trusted-cert: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
        if !status.success() {
            return Err(RuntreeError::new(
                "TLS_TRUST_FAILED",
                "Failed to install runtree local CA into macOS System Keychain",
                ExitCode::GeneralError,
            )
            .with_hint(format!(
                "You can manually trust {cert_str} in Keychain Access or re-run `runtree tls trust`."
            )));
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let escaped = cert_str.replace('\'', "'\\''");
        let shell_script = if Path::new("/usr/local/share/ca-certificates").is_dir() {
            format!(
                "cp '{escaped}' /usr/local/share/ca-certificates/runtree-local-ca.crt && update-ca-certificates"
            )
        } else if Path::new("/etc/pki/ca-trust/source/anchors").is_dir() {
            format!(
                "cp '{escaped}' /etc/pki/ca-trust/source/anchors/runtree-local-ca.crt && update-ca-trust extract"
            )
        } else {
            format!("trust anchor '{escaped}'")
        };
        let is_root = nix::unistd::Uid::effective().is_root();
        let status = if is_root {
            Command::new("sh").args(["-c", &shell_script]).status()
        } else {
            Command::new("sudo")
                .args(["sh", "-c", &shell_script])
                .status()
        }
        .map_err(|e| {
            RuntreeError::new(
                "TLS_TRUST_ERROR",
                format!("Failed installing Linux CA trust: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        if !status.success() {
            return Err(RuntreeError::new(
                "TLS_TRUST_FAILED",
                "Failed installing runtree local CA into Linux trust store",
                ExitCode::GeneralError,
            )
            .with_hint(format!(
                "You can manually trust {cert_str} via update-ca-certificates / update-ca-trust / trust anchor."
            )));
        }
    }

    Ok(ca.cert_path)
}
