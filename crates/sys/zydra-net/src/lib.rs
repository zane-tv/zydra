//! Per-instance virtual network router, dynamic ECDSA P-256 MITM CA & leaf cert generator,
//! async HTTP `CONNECT` / SOCKS5 proxy dialer, and bounded HTTP Traffic Inspector ring buffer.

mod mitm;
mod proxy;

use parking_lot::{Mutex, RwLock};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::net::TcpStream;
use zydra_abi::NetworkRouter;
use zydra_types::{HttpTrafficEntry, NetworkProfile, ProxyKind, ZydraError, ZydraResult};

pub use mitm::{LeafCertificate, MitmCa};
pub use proxy::{dial_tcp_via_proxy, throttle_delay_for_bytes};

/// Default bounded capacity of the per-instance live HTTP Traffic Inspector ring buffer.
pub const DEFAULT_TRAFFIC_BUFFER_CAPACITY: usize = 500;

/// Per-instance network router implementing [`zydra_abi::NetworkRouter`].
pub struct InstanceNetworkRouter {
    profile: RwLock<NetworkProfile>,
    ca: RwLock<Option<Arc<MitmCa>>>,
    ca_common_name: String,
    traffic: Mutex<VecDeque<HttpTrafficEntry>>,
    traffic_capacity: usize,
}

impl Default for InstanceNetworkRouter {
    fn default() -> Self {
        Self::new(NetworkProfile::default())
    }
}

impl InstanceNetworkRouter {
    /// Create a new router with the given [`NetworkProfile`] and default 500-entry traffic ring buffer.
    pub fn new(profile: NetworkProfile) -> Self {
        Self::with_traffic_capacity(profile, DEFAULT_TRAFFIC_BUFFER_CAPACITY)
    }

    /// Create a router with an explicit bounded capacity for the HTTP traffic inspector ring buffer.
    pub fn with_traffic_capacity(profile: NetworkProfile, traffic_capacity: usize) -> Self {
        let cap = traffic_capacity.max(1);
        Self {
            profile: RwLock::new(profile),
            ca: RwLock::new(None),
            ca_common_name: "Zydra MITM Root CA".to_string(),
            traffic: Mutex::new(VecDeque::with_capacity(cap)),
            traffic_capacity: cap,
        }
    }

    /// Customize the Common Name embedded in the dynamically generated MITM Root CA.
    pub fn with_ca_common_name(mut self, common_name: impl Into<String>) -> Self {
        self.ca_common_name = common_name.into();
        self
    }

    /// Ensure the lazy ECDSA P-256 MITM Root CA is initialized and return a shared handle to it.
    pub fn mitm_ca(&self) -> ZydraResult<Arc<MitmCa>> {
        if let Some(ca) = self.ca.read().as_ref() {
            return Ok(Arc::clone(ca));
        }
        let mut guard = self.ca.write();
        if let Some(ca) = guard.as_ref() {
            return Ok(Arc::clone(ca));
        }
        let generated = Arc::new(MitmCa::generate(&self.ca_common_name)?);
        *guard = Some(Arc::clone(&generated));
        Ok(generated)
    }

    /// Generate (or retrieve from cache) a CA-signed leaf certificate for an intercepted hostname.
    pub fn issue_leaf_cert(&self, hostname: &str) -> ZydraResult<LeafCertificate> {
        let ca = self.mitm_ca()?;
        ca.issue_leaf_cert(hostname)
    }

    /// Dial an upstream TCP stream according to this instance's live [`NetworkProfile`].
    pub async fn dial_tcp(&self, target_host: &str, target_port: u16) -> ZydraResult<TcpStream> {
        let profile = self.profile();
        dial_tcp_via_proxy(&profile, target_host, target_port).await
    }

    /// Clear all recorded HTTP inspector entries.
    pub fn clear_traffic(&self) {
        self.traffic.lock().clear();
    }

    /// Return the configured ring buffer capacity.
    pub fn traffic_capacity(&self) -> usize {
        self.traffic_capacity
    }

    /// Return the current number of stored traffic entries.
    pub fn traffic_len(&self) -> usize {
        self.traffic.lock().len()
    }
}

impl NetworkRouter for InstanceNetworkRouter {
    fn profile(&self) -> NetworkProfile {
        self.profile.read().clone()
    }

    fn update_profile(&self, profile: NetworkProfile) -> ZydraResult<()> {
        validate_network_profile(&profile)?;
        *self.profile.write() = profile;
        Ok(())
    }

    fn is_offline(&self) -> bool {
        self.profile.read().offline
    }

    fn ssl_pinning_bypass_enabled(&self) -> bool {
        self.profile.read().ssl_pinning_bypass
    }

    fn mitm_ca_cert_pem(&self) -> ZydraResult<String> {
        let ca = self.mitm_ca()?;
        Ok(ca.ca_cert_pem().to_string())
    }

    fn record_traffic(&self, entry: HttpTrafficEntry) {
        let mut buf = self.traffic.lock();
        if buf.len() >= self.traffic_capacity {
            buf.pop_front();
        }
        buf.push_back(entry);
    }

    fn recent_traffic(&self, limit: usize) -> Vec<HttpTrafficEntry> {
        if limit == 0 {
            return Vec::new();
        }
        let buf = self.traffic.lock();
        let skip = buf.len().saturating_sub(limit);
        buf.iter().skip(skip).cloned().collect()
    }
}

fn validate_network_profile(profile: &NetworkProfile) -> ZydraResult<()> {
    if profile.proxy_kind != ProxyKind::None {
        let host_ok = profile
            .proxy_host
            .as_deref()
            .map(|h| !h.trim().is_empty())
            .unwrap_or(false);
        let port_ok = profile.proxy_port.map(|p| p > 0).unwrap_or(false);
        if !host_ok || !port_ok {
            return Err(ZydraError::Usage(
                "proxy_host and non-zero proxy_port are required when proxy_kind != none"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn mitm_ca_and_leaf_cert_pem_generation_with_rcgen() {
        let router = InstanceNetworkRouter::new(NetworkProfile {
            mitm_enabled: true,
            ssl_pinning_bypass: true,
            ..NetworkProfile::default()
        });

        assert!(router.ssl_pinning_bypass_enabled());
        assert!(!router.is_offline());

        let ca_pem = router.mitm_ca_cert_pem().expect("generate MITM Root CA");
        assert!(ca_pem.contains("-----BEGIN CERTIFICATE-----"));
        assert!(ca_pem.contains("-----END CERTIFICATE-----"));

        // Calling again returns the exact same instance Root CA.
        assert_eq!(ca_pem, router.mitm_ca_cert_pem().expect("stable CA"));

        // Issue leaf cert for DNS hostname and IP literal.
        let leaf_dns = router
            .issue_leaf_cert("api.zydra.test")
            .expect("issue DNS leaf cert");
        assert_eq!(leaf_dns.hostname, "api.zydra.test");
        assert!(leaf_dns.cert_pem.contains("-----BEGIN CERTIFICATE-----"));
        assert!(leaf_dns.key_pem.contains("-----BEGIN PRIVATE KEY-----"));
        assert_ne!(leaf_dns.cert_pem, ca_pem);

        // Cached lookup returns identical leaf cert.
        let leaf_dns_cached = router
            .issue_leaf_cert("API.ZYDRA.TEST")
            .expect("cached lookup");
        assert_eq!(leaf_dns.cert_pem, leaf_dns_cached.cert_pem);

        // Also build a valid rustls ServerConfig from the signed leaf + CA chain.
        let ca = router.mitm_ca().expect("mitm ca");
        let _tls_cfg = ca
            .server_tls_config_for_host("127.0.0.1")
            .expect("build rustls ServerConfig for IP leaf");
    }

    #[test]
    fn http_traffic_ring_buffer_bounds_and_tail_order() {
        let router = InstanceNetworkRouter::with_traffic_capacity(NetworkProfile::default(), 5);

        for i in 0..12u64 {
            router.record_traffic(HttpTrafficEntry {
                id: format!("req-{i}"),
                timestamp_ms: i as i64 * 100,
                method: "GET".to_string(),
                url: format!("https://example.test/item/{i}"),
                status_code: 200,
                request_headers: BTreeMap::new(),
                response_headers: BTreeMap::new(),
                request_size: 64,
                response_size: 256,
                duration_ms: 12,
                tls_intercepted: true,
            });
        }

        assert_eq!(router.traffic_len(), 5);
        let all = router.recent_traffic(50);
        let ids: Vec<&str> = all.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["req-7", "req-8", "req-9", "req-10", "req-11"]);

        let tail2 = router.recent_traffic(2);
        let tail_ids: Vec<&str> = tail2.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(tail_ids, vec!["req-10", "req-11"]);
        assert!(router.recent_traffic(0).is_empty());
    }

    #[tokio::test]
    async fn offline_mode_blocks_dialing_immediately() {
        let router = InstanceNetworkRouter::new(NetworkProfile {
            offline: true,
            ..NetworkProfile::default()
        });
        assert!(router.is_offline());

        let err = router
            .dial_tcp("127.0.0.1", 80)
            .await
            .expect_err("offline profile must reject connections");
        assert!(matches!(err, ZydraError::Network(_)));
    }

    #[tokio::test]
    async fn http_connect_mock_proxy_handshake_with_basic_auth() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock HTTP proxy");
        let proxy_addr = listener.local_addr().expect("proxy local_addr");

        let expected_auth = format!(
            "Proxy-Authorization: Basic {}",
            proxy::encode_base64(b"zydra:secret123")
        );

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept proxy client");
            let mut req_buf = Vec::new();
            let mut b = [0u8; 1];
            while !req_buf.ends_with(b"\r\n\r\n") {
                sock.read_exact(&mut b).await.expect("read proxy req");
                req_buf.push(b[0]);
            }
            let req_str = String::from_utf8(req_buf).expect("utf8 CONNECT request");
            assert!(req_str.starts_with("CONNECT app.internal:443 HTTP/1.1\r\n"));
            assert!(
                req_str.contains(&expected_auth),
                "expected Basic auth header in:\n{req_str}"
            );

            // Establish tunnel and immediately send payload after `\r\n\r\n` to verify zero over-read.
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nTUNNEL-READY")
                .await
                .expect("send 200 + payload");

            let mut echo = [0u8; 4];
            sock.read_exact(&mut echo).await.expect("read client ping");
            assert_eq!(&echo, b"PING");
            sock.write_all(b"PONG").await.expect("write pong");
        });

        let profile = NetworkProfile {
            proxy_kind: ProxyKind::Http,
            proxy_host: Some(proxy_addr.ip().to_string()),
            proxy_port: Some(proxy_addr.port()),
            proxy_username: Some("zydra".to_string()),
            proxy_password: Some("secret123".to_string()),
            latency_ms: 5,
            ..NetworkProfile::default()
        };

        let mut tunnel = dial_tcp_via_proxy(&profile, "app.internal", 443)
            .await
            .expect("HTTP CONNECT handshake");

        let mut banner = [0u8; 12];
        tunnel.read_exact(&mut banner).await.expect("read banner");
        assert_eq!(&banner, b"TUNNEL-READY");

        tunnel.write_all(b"PING").await.expect("write ping");
        let mut reply = [0u8; 4];
        tunnel.read_exact(&mut reply).await.expect("read pong");
        assert_eq!(&reply, b"PONG");

        server.await.expect("mock HTTP proxy task");
    }

    #[tokio::test]
    async fn socks5_mock_proxy_handshake_with_username_password_auth() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock SOCKS5 proxy");
        let proxy_addr = listener.local_addr().expect("socks5 local_addr");

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept socks5 client");

            // 1. Read greeting [0x05, nmethods, methods...]
            let mut hdr = [0u8; 2];
            sock.read_exact(&mut hdr).await.expect("read greeting hdr");
            assert_eq!(hdr[0], 0x05);
            let mut methods = vec![0u8; usize::from(hdr[1])];
            sock.read_exact(&mut methods).await.expect("read methods");
            assert!(methods.contains(&0x02));

            // Select username/password auth (0x02).
            sock.write_all(&[0x05, 0x02]).await.expect("select auth");

            // 2. Verify RFC 1929 auth.
            let mut ver_ulen = [0u8; 2];
            sock.read_exact(&mut ver_ulen).await.expect("read auth ver/ulen");
            assert_eq!(ver_ulen[0], 0x01);
            let mut user = vec![0u8; usize::from(ver_ulen[1])];
            sock.read_exact(&mut user).await.expect("read user");
            let mut plen = [0u8; 1];
            sock.read_exact(&mut plen).await.expect("read plen");
            let mut pass = vec![0u8; usize::from(plen[0])];
            sock.read_exact(&mut pass).await.expect("read pass");
            assert_eq!(user, b"alice");
            assert_eq!(pass, b"wonderland");

            sock.write_all(&[0x01, 0x00]).await.expect("auth ok");

            // 3. Read CONNECT request.
            let mut req_hdr = [0u8; 4];
            sock.read_exact(&mut req_hdr).await.expect("read connect hdr");
            assert_eq!(req_hdr, [0x05, 0x01, 0x00, 0x03]); // domain
            let mut dlen = [0u8; 1];
            sock.read_exact(&mut dlen).await.expect("read dlen");
            let mut domain = vec![0u8; usize::from(dlen[0])];
            sock.read_exact(&mut domain).await.expect("read domain");
            let mut port_be = [0u8; 2];
            sock.read_exact(&mut port_be).await.expect("read port");
            assert_eq!(domain, b"api.android.test");
            assert_eq!(u16::from_be_bytes(port_be), 8443);

            // Send success reply with IPv4 127.0.0.1:0.
            sock.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
                .await
                .expect("write connect ok");

            // Exchange payload over tunnel.
            let mut buf = [0u8; 5];
            sock.read_exact(&mut buf).await.expect("read payload");
            assert_eq!(&buf, b"HELLO");
            sock.write_all(b"WORLD").await.expect("write reply");
        });

        let router = InstanceNetworkRouter::new(NetworkProfile {
            proxy_kind: ProxyKind::Socks5,
            proxy_host: Some(proxy_addr.ip().to_string()),
            proxy_port: Some(proxy_addr.port()),
            proxy_username: Some("alice".to_string()),
            proxy_password: Some("wonderland".to_string()),
            ..NetworkProfile::default()
        });

        let mut tunnel = router
            .dial_tcp("api.android.test", 8443)
            .await
            .expect("SOCKS5 handshake");
        tunnel.write_all(b"HELLO").await.expect("write HELLO");
        let mut resp = [0u8; 5];
        tunnel.read_exact(&mut resp).await.expect("read WORLD");
        assert_eq!(&resp, b"WORLD");

        server.await.expect("mock SOCKS5 proxy task");
    }

    #[tokio::test]
    async fn direct_tcp_dial_profile_validation_and_bandwidth_throttle_math() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind direct echo server");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.expect("accept direct");
            let mut buf = [0u8; 4];
            s.read_exact(&mut buf).await.expect("read");
            s.write_all(&buf).await.expect("echo");
        });

        let router = InstanceNetworkRouter::default();

        // Invalid proxy profile (proxy_kind != None without host/port) is rejected.
        let bad = NetworkProfile {
            proxy_kind: ProxyKind::Socks5,
            proxy_host: None,
            proxy_port: None,
            ..NetworkProfile::default()
        };
        assert!(matches!(router.update_profile(bad), Err(ZydraError::Usage(_))));

        // Direct dial succeeds.
        let mut client = router
            .dial_tcp(&addr.ip().to_string(), addr.port())
            .await
            .expect("direct dial");
        client.write_all(b"ZYDR").await.expect("write");
        let mut echoed = [0u8; 4];
        client.read_exact(&mut echoed).await.expect("read");
        assert_eq!(&echoed, b"ZYDR");
        server.await.expect("echo server");

        // Bandwidth throttling math: 1000 kbps = 125,000 bytes/sec => 125,000 bytes takes 1.0s.
        let delay = throttle_delay_for_bytes(125_000, Some(1000));
        assert!((delay.as_secs_f64() - 1.0).abs() < 1e-6);
        assert_eq!(throttle_delay_for_bytes(1024, None), std::time::Duration::ZERO);
    }
}
