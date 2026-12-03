//! Dynamic MITM ECDSA P-256 Root CA and per-host leaf certificate generator using `rcgen`.

use parking_lot::RwLock;
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::collections::HashMap;
use std::sync::Arc;
use zydra_types::{ZydraError, ZydraResult};

/// A generated leaf certificate + private key signed by a [`MitmCa`].
#[derive(Debug, Clone)]
pub struct LeafCertificate {
    pub hostname: String,
    pub cert_pem: String,
    pub key_pem: String,
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
}

/// Dynamic ECDSA P-256 MITM Certificate Authority that mints and caches per-host leaf
/// certificates for TLS traffic inspection.
pub struct MitmCa {
    ca_cert: Certificate,
    ca_key: KeyPair,
    ca_cert_pem: String,
    ca_key_pem: String,
    ca_cert_der: Vec<u8>,
    leaf_cache: RwLock<HashMap<String, LeafCertificate>>,
}

impl std::fmt::Debug for MitmCa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MitmCa")
            .field("cached_hosts", &self.leaf_cache.read().len())
            .finish()
    }
}

impl MitmCa {
    /// Generate a fresh ECDSA P-256 Root CA certificate for an instance.
    pub fn generate(common_name: &str) -> ZydraResult<Self> {
        let ca_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|e| {
            ZydraError::Network(format!("failed to generate ECDSA P-256 CA keypair: {e}"))
        })?;

        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        params
            .distinguished_name
            .push(DnType::CommonName, common_name);
        params
            .distinguished_name
            .push(DnType::OrganizationName, "Zydra MITM Proxy");

        let ca_cert = params.self_signed(&ca_key).map_err(|e| {
            ZydraError::Network(format!("failed to self-sign MITM Root CA certificate: {e}"))
        })?;

        let ca_cert_pem = ca_cert.pem();
        let ca_key_pem = ca_key.serialize_pem();
        let ca_cert_der = ca_cert.der().to_vec();

        Ok(Self {
            ca_cert,
            ca_key,
            ca_cert_pem,
            ca_key_pem,
            ca_cert_der,
            leaf_cache: RwLock::new(HashMap::new()),
        })
    }

    /// Return the Root CA certificate in PEM format (installable into an instance's trust store).
    pub fn ca_cert_pem(&self) -> &str {
        &self.ca_cert_pem
    }

    /// Return the Root CA private key in PKCS#8 PEM format.
    pub fn ca_key_pem(&self) -> &str {
        &self.ca_key_pem
    }

    /// Return the Root CA certificate in DER bytes.
    pub fn ca_cert_der(&self) -> &[u8] {
        &self.ca_cert_der
    }

    /// Issue (or return cached) ECDSA P-256 leaf certificate signed by this Root CA for `hostname`
    /// (supports both DNS hostnames such as `"api.example.com"` and IP literals like `"127.0.0.1"`).
    pub fn issue_leaf_cert(&self, hostname: &str) -> ZydraResult<LeafCertificate> {
        let host = hostname.trim();
        if host.is_empty() {
            return Err(ZydraError::Usage(
                "hostname for leaf certificate must not be empty".to_string(),
            ));
        }
        let cache_key = host.to_ascii_lowercase();

        if let Some(existing) = self.leaf_cache.read().get(&cache_key) {
            return Ok(existing.clone());
        }

        let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|e| {
            ZydraError::Network(format!("failed to generate leaf ECDSA P-256 keypair: {e}"))
        })?;

        let mut params = CertificateParams::new(vec![host.to_string()]).map_err(|e| {
            ZydraError::Network(format!("invalid subject alt name '{host}': {e}"))
        })?;
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.distinguished_name.push(DnType::CommonName, host);
        params
            .distinguished_name
            .push(DnType::OrganizationName, "Zydra MITM Proxy");

        let leaf_cert = params
            .signed_by(&leaf_key, &self.ca_cert, &self.ca_key)
            .map_err(|e| {
                ZydraError::Network(format!("failed to sign leaf cert for '{host}': {e}"))
            })?;

        let issued = LeafCertificate {
            hostname: host.to_string(),
            cert_pem: leaf_cert.pem(),
            key_pem: leaf_key.serialize_pem(),
            cert_der: leaf_cert.der().to_vec(),
            key_der: leaf_key.serialize_der(),
        };

        self.leaf_cache.write().insert(cache_key, issued.clone());
        Ok(issued)
    }

    /// Build a `rustls::ServerConfig` presenting the CA-signed leaf certificate chain for `hostname`.
    pub fn server_tls_config_for_host(&self, hostname: &str) -> ZydraResult<Arc<rustls::ServerConfig>> {
        let leaf = self.issue_leaf_cert(hostname)?;
        let chain = vec![
            CertificateDer::from(leaf.cert_der),
            CertificateDer::from(self.ca_cert_der.clone()),
        ];
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf.key_der));

        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| ZydraError::Network(format!("rustls protocol config error: {e}")))?
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .map_err(|e| ZydraError::Network(format!("rustls server cert config error: {e}")))?;

        Ok(Arc::new(config))
    }

    /// Clear cached leaf certificates (e.g. after rotating or resetting proxy state).
    pub fn clear_leaf_cache(&self) {
        self.leaf_cache.write().clear();
    }
}
