use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SanType,
};
use rustls::ServerConfig;
use rustls::pki_types::pem::{Error as PemError, PemObject};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use runtree_core::paths::{
    ca_bundle_path, ca_cert_path, ensure_secure_dir, expand_tilde_path, tls_dir_path,
};
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

pub struct LocalCa {
    pub cert: Certificate,
    pub key_pair: KeyPair,
    pub cert_path: PathBuf,
    pub cert_der: CertificateDer<'static>,
}

fn local_ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params
        .distinguished_name
        .push(DnType::CommonName, "runtree Local Development CA");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "runtree");
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.use_authority_key_identifier_extension = true;
    params
}

fn read_file_nofollow(path: &Path, require_private_key_mode: bool) -> RuntreeResult<String> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            let code = if e.raw_os_error() == Some(nix::libc::ELOOP) {
                "INSECURE_PATH"
            } else {
                "TLS_CA_ERROR"
            };
            RuntreeError::new(
                code,
                format!("Failed reading {}: {e}", path.display()),
                ExitCode::GeneralError,
            )
        })?;
    let meta = file.metadata().map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed inspecting {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;
    let my_uid = nix::unistd::geteuid().as_raw();
    if !meta.is_file() || meta.uid() != my_uid {
        return Err(RuntreeError::new(
            "INSECURE_PATH",
            format!(
                "Refusing to use TLS file {} not owned by current user",
                path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_hint(format!(
            "Ensure {} is a regular file owned by your user (not a symlink or another user's file).",
            path.display()
        )));
    }
    if require_private_key_mode && meta.mode() & 0o077 != 0 {
        return Err(RuntreeError::new(
            "INSECURE_PATH",
            format!(
                "Refusing to read overly permissive CA private key {} (expected mode 0600)",
                path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_hint(format!("Run `chmod 600 {}` and retry.", path.display())));
    }
    let mut content = String::new();
    file.read_to_string(&mut content).map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed reading {}: {e}", path.display()),
            ExitCode::GeneralError,
        )
    })?;
    Ok(content)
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

    if fs::symlink_metadata(&cert_p).is_ok() && fs::symlink_metadata(&key_p).is_ok() {
        let cert_pem = read_file_nofollow(&cert_p, false)?;
        let key_pem = read_file_nofollow(&key_p, true)?;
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
        let cert_der =
            CertificateDer::from_pem_slice(cert_pem.as_bytes()).map_err(|e| match e {
                PemError::NoItemsFound => RuntreeError::new(
                    "TLS_CA_ERROR",
                    "No certificate found in ca.pem",
                    ExitCode::GeneralError,
                ),
                other => RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!("Failed parsing CA PEM: {other}"),
                    ExitCode::GeneralError,
                ),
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

    {
        let mut cert_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
            .mode(0o644)
            .open(&cert_p)
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!("Failed creating CA cert: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
        cert_file.write_all(cert.pem().as_bytes()).map_err(|e| {
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!("Failed writing CA cert: {e}"),
                ExitCode::GeneralError,
            )
        })?;
    }
    {
        let mut key_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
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
    fs::set_permissions(&key_p, fs::Permissions::from_mode(0o600)).map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed setting permissions on CA key: {e}"),
            ExitCode::GeneralError,
        )
    })?;
    fs::set_permissions(&cert_p, fs::Permissions::from_mode(0o644)).map_err(|e| {
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!("Failed setting permissions on CA cert: {e}"),
            ExitCode::GeneralError,
        )
    })?;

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

pub type SniHostAllowlistFn = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// On-the-fly SNI certificate resolver that mints & caches per-hostname leaf certificates
/// signed by `runtree`'s local Root CA for local development hosts (`localhost`, `*.localhost`,
/// loopback IPs, `*.<tld>`) and actively registered proxy routes.
/// Reuses one daemon-ephemeral leaf keypair and caps the cache at `MAX_CERT_CACHE_ENTRIES`
/// so uncached SNI handshakes cannot exhaust CPU or RAM or mint certs for arbitrary domains.
pub struct DynamicSniResolver {
    ca: LocalCa,
    leaf_key: KeyPair,
    leaf_signing_key: Arc<dyn rustls::sign::SigningKey>,
    allowed_tld: String,
    extra_host_allowlist: Option<SniHostAllowlistFn>,
    cache: Mutex<BoundedCertCache>,
}

impl std::fmt::Debug for DynamicSniResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynamicSniResolver")
            .field("ca_path", &self.ca.cert_path)
            .field("allowed_tld", &self.allowed_tld)
            .finish()
    }
}

impl DynamicSniResolver {
    #[cfg(test)]
    pub fn new(ca: LocalCa) -> Self {
        Self::with_allowlist(ca, "localhost".to_string(), None)
            .expect("generate ephemeral leaf TLS keypair")
    }

    pub fn with_allowlist(
        ca: LocalCa,
        allowed_tld: String,
        extra_host_allowlist: Option<SniHostAllowlistFn>,
    ) -> RuntreeResult<Self> {
        let leaf_key = KeyPair::generate().map_err(|e| {
            RuntreeError::new(
                "TLS_CONFIG_ERROR",
                format!("Failed generating ephemeral leaf TLS keypair: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let key_der = PrivateKeyDer::try_from(leaf_key.serialize_der()).map_err(|e| {
            RuntreeError::new(
                "TLS_CONFIG_ERROR",
                format!("Invalid leaf key DER: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        let leaf_signing_key =
            rustls::crypto::ring::sign::any_supported_type(&key_der).map_err(|e| {
                RuntreeError::new(
                    "TLS_CONFIG_ERROR",
                    format!("Unsupported leaf signing key: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
        Ok(Self {
            ca,
            leaf_key,
            leaf_signing_key,
            allowed_tld: allowed_tld
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase(),
            extra_host_allowlist,
            cache: Mutex::new(BoundedCertCache::new()),
        })
    }

    pub fn cached_len(&self) -> usize {
        self.cache.lock().map(|g| g.map.len()).unwrap_or(0)
    }

    fn is_allowed_sni_host(&self, host: &str) -> bool {
        if host == "localhost"
            || host.ends_with(".localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        {
            return true;
        }
        if !self.allowed_tld.is_empty() && host.ends_with(&format!(".{}", self.allowed_tld)) {
            return true;
        }
        if let Some(ref check) = self.extra_host_allowlist
            && check(host)
        {
            return true;
        }
        false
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
        if !self.is_allowed_sni_host(&host) {
            return None;
        }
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
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            params.subject_alt_names = vec![SanType::IpAddress(ip)];
        }
        let leaf_cert = params
            .signed_by(&self.leaf_key, &self.ca.cert, &self.ca.key_pair)
            .map_err(|e| e.to_string())?;

        let chain = vec![leaf_cert.der().clone(), self.ca.cert_der.clone()];
        Ok(Arc::new(CertifiedKey::new(
            chain,
            Arc::clone(&self.leaf_signing_key),
        )))
    }
}

impl ResolvesServerCert for DynamicSniResolver {
    fn resolve(&self, client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let raw = client_hello.server_name().unwrap_or("localhost");
        self.resolve_for_host(raw)
    }
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b))
        && ca == cb
    {
        return true;
    }
    use std::os::unix::fs::MetadataExt as _;
    if let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) {
        return ma.dev() == mb.dev() && ma.ino() == mb.ino();
    }
    false
}

fn is_runtree_generated_ca_bundle(
    path: &Path,
    exclude_dir: Option<&Path>,
    exclude_path: &Path,
) -> bool {
    if is_same_file(path, exclude_path) {
        return true;
    }
    if let Some(dir) = exclude_dir
        && let (Ok(canon_dir), Some(parent)) = (fs::canonicalize(dir), path.parent())
        && let Ok(canon_parent) = fs::canonicalize(parent)
        && canon_parent == canon_dir
        && let Some(name) = path.file_name().and_then(|n| n.to_str())
        && name.starts_with("ca-bundle")
        && name.ends_with(".pem")
    {
        return true;
    }
    false
}

fn read_system_ca_bundle_pem_with_env(
    exclude_dir: Option<&Path>,
    exclude_path: &Path,
    ssl_cert_file: Option<&str>,
) -> Option<String> {
    if let Some(env_file) = ssl_cert_file {
        let trimmed = env_file.trim();
        if !trimmed.is_empty() {
            let p = Path::new(trimmed);
            if !is_runtree_generated_ca_bundle(p, exclude_dir, exclude_path)
                && p.is_file()
                && let Ok(content) = fs::read_to_string(p)
                && content.contains("-----BEGIN CERTIFICATE-----")
            {
                return Some(content);
            }
        }
    }
    for candidate in [
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/ssl/ca-bundle.pem",
        "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
        "/etc/ssl/cert.pem",
    ] {
        let p = Path::new(candidate);
        if !is_runtree_generated_ca_bundle(p, exclude_dir, exclude_path)
            && p.is_file()
            && let Ok(content) = fs::read_to_string(p)
            && content.contains("-----BEGIN CERTIFICATE-----")
        {
            return Some(content);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("security")
            .args([
                "find-certificate",
                "-a",
                "-p",
                "/System/Library/Keychains/SystemRootCertificates.keychain",
            ])
            .output()
            && out.status.success()
            && let Ok(pem) = String::from_utf8(out.stdout)
            && pem.contains("-----BEGIN CERTIFICATE-----")
        {
            return Some(pem);
        }
    }
    let certs_dir = Path::new("/etc/ssl/certs");
    if certs_dir.is_dir()
        && let Ok(entries) = fs::read_dir(certs_dir)
    {
        let mut combined = String::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("pem")
                && !is_runtree_generated_ca_bundle(&p, exclude_dir, exclude_path)
                && let Ok(content) = fs::read_to_string(&p)
                && content.contains("-----BEGIN CERTIFICATE-----")
            {
                combined.push_str(&content);
                if !combined.ends_with('\n') {
                    combined.push('\n');
                }
            }
        }
        if !combined.is_empty() {
            return Some(combined);
        }
    }
    None
}

fn read_system_ca_bundle_pem(exclude_dir: Option<&Path>, exclude_path: &Path) -> Option<String> {
    let env_val = std::env::var("SSL_CERT_FILE").ok();
    read_system_ca_bundle_pem_with_env(exclude_dir, exclude_path, env_val.as_deref())
}

static NEXT_CA_BUNDLE_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SYSTEM_ROOT_CERTS: std::sync::OnceLock<Vec<CertificateDer<'static>>> =
    std::sync::OnceLock::new();

fn cached_system_root_certs() -> &'static [CertificateDer<'static>] {
    SYSTEM_ROOT_CERTS
        .get_or_init(|| {
            let exclude_dir = tls_dir_path().ok();
            let exclude = ca_bundle_path().unwrap_or_default();
            let Some(sys_pem) = read_system_ca_bundle_pem(exclude_dir.as_deref(), &exclude) else {
                return Vec::new();
            };
            CertificateDer::pem_slice_iter(sys_pem.as_bytes())
                .filter_map(Result::ok)
                .collect()
        })
        .as_slice()
}

/// Ensures `<state-dir>/tls/ca-bundle.pem` exists by merging OS root CA certificates with
/// `runtree`'s local CA certificate atomically without requiring root privileges.
pub fn ensure_merged_ca_bundle() -> RuntreeResult<PathBuf> {
    let dir = tls_dir_path()?;
    ensure_merged_ca_bundle_in(&dir, None)
}

/// Builds a `rustls::RootCertStore` containing cached OS root CAs plus `runtree`'s local Root CA
/// (`<state-dir>/tls/ca.pem`) when present and owned by the current user.
/// Must be called from a blocking thread (`tokio::task::spawn_blocking`) on async paths.
pub(crate) fn load_verified_root_store(local_ca_path: Option<&Path>) -> rustls::RootCertStore {
    let mut store = rustls::RootCertStore::empty();
    store.add_parsable_certificates(cached_system_root_certs().iter().cloned());
    if let Some(local_ca_path) = local_ca_path
        && let Ok(local_pem) = read_file_nofollow(local_ca_path, false)
    {
        let certs: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(local_pem.as_bytes())
                .filter_map(Result::ok)
                .collect();
        store.add_parsable_certificates(certs);
    }
    store
}

pub(crate) fn current_local_ca_stamp() -> (Option<PathBuf>, Option<(u64, std::time::SystemTime)>) {
    let Ok(path) = ca_cert_path() else {
        return (None, None);
    };
    let stamp = fs::symlink_metadata(&path)
        .ok()
        .filter(|m| !m.file_type().is_symlink() && m.is_file())
        .and_then(|m| m.modified().ok().map(|t| (m.len(), t)));
    (Some(path), stamp)
}

pub(crate) fn ensure_merged_ca_bundle_in(
    dir: &Path,
    extra_cert: Option<&Path>,
) -> RuntreeResult<PathBuf> {
    let env_val = std::env::var("SSL_CERT_FILE").ok();
    ensure_merged_ca_bundle_in_with_env(dir, extra_cert, env_val.as_deref())
}

pub(crate) fn ensure_merged_ca_bundle_in_with_env(
    dir: &Path,
    extra_cert: Option<&Path>,
    ssl_cert_file: Option<&str>,
) -> RuntreeResult<PathBuf> {
    ensure_secure_dir(dir)?;
    let shared_bundle_path = dir.join("ca-bundle.pem");
    let local_ca_path = dir.join("ca.pem");
    let is_custom_cert = extra_cert.is_some_and(|p| !is_same_file(p, &local_ca_path));

    let local_pem = if let Some(cert_p) = extra_cert {
        fs::read_to_string(cert_p).map_err(|e| {
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!(
                    "Failed reading custom TLS certificate {}: {e}",
                    cert_p.display()
                ),
                ExitCode::GeneralError,
            )
        })?
    } else {
        let ca = ensure_local_ca_in(dir)?;
        read_file_nofollow(&ca.cert_path, false)?
    };

    // Never overwrite the shared machine-wide `ca-bundle.pem` with a repository-supplied custom
    // certificate; write custom-cert bundles to a content-addressed path instead.
    let bundle_path = if is_custom_cert {
        let digest = ring::digest::digest(&ring::digest::SHA256, local_pem.as_bytes());
        let mut hex = String::with_capacity(16);
        for b in &digest.as_ref()[..8] {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        dir.join(format!("ca-bundle-custom-{hex}.pem"))
    } else {
        shared_bundle_path.clone()
    };

    let mut merged = String::new();
    if let Some(sys_pem) =
        read_system_ca_bundle_pem_with_env(Some(dir), &shared_bundle_path, ssl_cert_file)
    {
        merged.push_str(&sys_pem);
        if !merged.ends_with('\n') {
            merged.push('\n');
        }
    }
    merged.push_str("# runtree Local Development CA\n");
    merged.push_str(&local_pem);
    if !merged.ends_with('\n') {
        merged.push('\n');
    }

    let seq = NEXT_CA_BUNDLE_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = dir.join(format!("ca-bundle.pem.tmp.{}.{seq}", std::process::id()));
    {
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
            .mode(0o644)
            .open(&tmp_path)
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!(
                        "Failed creating temporary CA bundle {}: {e}",
                        tmp_path.display()
                    ),
                    ExitCode::GeneralError,
                )
            })?;
        f.write_all(merged.as_bytes()).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            RuntreeError::new(
                "TLS_CA_ERROR",
                format!("Failed writing merged CA bundle: {e}"),
                ExitCode::GeneralError,
            )
        })?;
        f.set_permissions(fs::Permissions::from_mode(0o644))
            .map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                RuntreeError::new(
                    "TLS_CA_ERROR",
                    format!("Failed setting permissions on merged CA bundle: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
    }
    fs::rename(&tmp_path, &bundle_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        RuntreeError::new(
            "TLS_CA_ERROR",
            format!(
                "Failed finalizing merged CA bundle {}: {e}",
                bundle_path.display()
            ),
            ExitCode::GeneralError,
        )
    })?;
    Ok(bundle_path)
}

/// Builds a `rustls::ServerConfig` using either user-supplied PEM cert/key or `runtree`'s dynamic local CA.
pub fn build_tls_server_config(
    custom_cert: Option<&str>,
    custom_key: Option<&str>,
) -> RuntreeResult<Arc<ServerConfig>> {
    build_tls_server_config_in(custom_cert, custom_key, None, "localhost", None)
}

pub(crate) fn build_tls_server_config_in(
    custom_cert: Option<&str>,
    custom_key: Option<&str>,
    ca_dir: Option<&std::path::Path>,
    allowed_tld: &str,
    extra_host_allowlist: Option<SniHostAllowlistFn>,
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
        let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_bytes)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                RuntreeError::new(
                    "TLS_CERT_ERROR",
                    format!("Invalid cert PEM: {e}"),
                    ExitCode::GeneralError,
                )
            })?;
        let key = PrivateKeyDer::from_pem_slice(&key_bytes).map_err(|e| match e {
            PemError::NoItemsFound => RuntreeError::new(
                "TLS_CERT_ERROR",
                "No private key found in key PEM",
                ExitCode::GeneralError,
            ),
            other => RuntreeError::new(
                "TLS_CERT_ERROR",
                format!("Invalid key PEM: {other}"),
                ExitCode::GeneralError,
            ),
        })?;

        let target_dir = match ca_dir {
            Some(dir) => dir.to_path_buf(),
            None => tls_dir_path()?,
        };
        ensure_merged_ca_bundle_in(&target_dir, Some(Path::new(&cert_expanded)))?;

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
            Some(dir) => {
                let ca = ensure_local_ca_in(dir)?;
                ensure_merged_ca_bundle_in(dir, Some(&ca.cert_path))?;
                ca
            }
            None => {
                let dir = tls_dir_path()?;
                let ca = ensure_local_ca_in(&dir)?;
                ensure_merged_ca_bundle_in(&dir, Some(&ca.cert_path))?;
                ca
            }
        };
        let resolver = Arc::new(DynamicSniResolver::with_allowlist(
            ca,
            allowed_tld.to_string(),
            extra_host_allowlist,
        )?);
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
    pub ca_bundle_exists: bool,
    pub ca_bundle_path: String,
    pub trusted: bool,
}

pub fn get_tls_status() -> RuntreeResult<TlsStatusInfo> {
    let cert_p = ca_cert_path()?;
    let bundle_p = ca_bundle_path()?;
    let ca_exists = cert_p.is_file();
    let ca_bundle_exists = bundle_p.is_file();
    let trusted = if ca_exists {
        is_ca_trusted(&cert_p)
    } else {
        false
    };
    Ok(TlsStatusInfo {
        ca_exists,
        ca_cert_path: cert_p.to_string_lossy().to_string(),
        ca_bundle_exists,
        ca_bundle_path: bundle_p.to_string_lossy().to_string(),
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

/// Ensures the local CA exists and installs it into the OS root trust store (`runtree daemon tls trust`).
pub fn trust_local_ca() -> RuntreeResult<PathBuf> {
    use std::os::unix::fs::MetadataExt;

    let ca = ensure_local_ca()?;
    let meta = fs::symlink_metadata(&ca.cert_path).map_err(|e| {
        RuntreeError::new(
            "TLS_TRUST_ERROR",
            format!("Failed inspecting {}: {e}", ca.cert_path.display()),
            ExitCode::GeneralError,
        )
    })?;
    if meta.file_type().is_symlink()
        || !meta.is_file()
        || meta.uid() != nix::unistd::geteuid().as_raw()
    {
        return Err(RuntreeError::new(
            "INSECURE_PATH",
            format!(
                "Refusing to install unsafe CA certificate path {}",
                ca.cert_path.display()
            ),
            ExitCode::GeneralError,
        )
        .with_hint(format!(
            "Remove or repair {} so it is a regular file owned by your user, then retry `runtree daemon tls trust`.",
            ca.cert_path.display()
        )));
    }
    let cert_display = ca.cert_path.display().to_string();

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
            ])
            .arg(&ca.cert_path)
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
                "You can manually trust {cert_display} in Keychain Access or re-run `runtree daemon tls trust`."
            )));
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        // Pass the certificate path as positional argument `$1` (raw OsStr) to avoid
        // shell string interpolation and lossy UTF-8 conversion.
        let shell_script = if Path::new("/usr/local/share/ca-certificates").is_dir() {
            "cp -- \"$1\" /usr/local/share/ca-certificates/runtree-local-ca.crt && update-ca-certificates"
        } else if Path::new("/etc/pki/ca-trust/source/anchors").is_dir() {
            "cp -- \"$1\" /etc/pki/ca-trust/source/anchors/runtree-local-ca.crt && update-ca-trust extract"
        } else {
            "trust anchor -- \"$1\""
        };
        let is_root = nix::unistd::Uid::effective().is_root();
        let status = if is_root {
            Command::new("sh")
                .args(["-c", shell_script, "_"])
                .arg(&ca.cert_path)
                .status()
        } else {
            Command::new("sudo")
                .args(["sh", "-c", shell_script, "_"])
                .arg(&ca.cert_path)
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
                "You can manually trust {cert_display} via update-ca-certificates / update-ca-trust / trust anchor."
            )));
        }
    }

    Ok(ca.cert_path)
}
