//! Async upstream TCP dialer supporting direct connections, HTTP/HTTPS `CONNECT` proxies
//! (with optional Basic auth), SOCKS5 proxies (RFC 1928 + RFC 1929 auth), offline mode,
//! simulated latency, and bandwidth throttling calculation.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use zydra_types::{NetworkProfile, ProxyKind, ZydraError, ZydraResult};

const MAX_HTTP_PROXY_HEADER_BYTES: usize = 16 * 1024;

/// Compute the simulated pacing delay for transmitting `bytes` under an optional `bandwidth_kbps` cap.
pub fn throttle_delay_for_bytes(bytes: usize, bandwidth_kbps: Option<u32>) -> Duration {
    let Some(kbps) = bandwidth_kbps else {
        return Duration::ZERO;
    };
    if kbps == 0 || bytes == 0 {
        return Duration::ZERO;
    }
    // kbps = kilobits per second => bytes_per_sec = kbps * 1000 / 8 = kbps * 125.
    let bytes_per_sec = f64::from(kbps) * 125.0;
    let secs = (bytes as f64) / bytes_per_sec;
    Duration::from_secs_f64(secs)
}

/// Dial an upstream TCP connection to `(target_host, target_port)` obeying `profile`:
/// - Rejects immediately when `profile.offline == true`.
/// - Applies `profile.latency_ms` artificial delay before connecting.
/// - Connects directly (`ProxyKind::None`), through an HTTP `CONNECT` tunnel (`ProxyKind::Http` /
///   `ProxyKind::Https`), or through a SOCKS5 proxy (`ProxyKind::Socks5`).
pub async fn dial_tcp_via_proxy(
    profile: &NetworkProfile,
    target_host: &str,
    target_port: u16,
) -> ZydraResult<TcpStream> {
    if profile.offline {
        return Err(ZydraError::Network(
            "network access blocked: instance is in offline mode".to_string(),
        ));
    }
    if target_host.trim().is_empty() {
        return Err(ZydraError::Usage(
            "target_host must not be empty".to_string(),
        ));
    }
    if target_port == 0 {
        return Err(ZydraError::Usage(
            "target_port must be greater than zero".to_string(),
        ));
    }

    if profile.latency_ms > 0 {
        tokio::time::sleep(Duration::from_millis(u64::from(profile.latency_ms))).await;
    }

    match profile.proxy_kind {
        ProxyKind::None => TcpStream::connect((target_host, target_port))
            .await
            .map_err(|e| {
                ZydraError::Network(format!(
                    "direct TCP connect to {target_host}:{target_port} failed: {e}"
                ))
            }),
        ProxyKind::Http | ProxyKind::Https => {
            dial_via_http_connect(profile, target_host, target_port).await
        }
        ProxyKind::Socks5 => dial_via_socks5(profile, target_host, target_port).await,
    }
}

fn require_proxy_endpoint(profile: &NetworkProfile) -> ZydraResult<(&str, u16)> {
    let host = profile
        .proxy_host
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| {
            ZydraError::Network("proxy enabled but proxy_host is not configured".to_string())
        })?;
    let port = profile
        .proxy_port
        .filter(|&p| p > 0)
        .ok_or_else(|| {
            ZydraError::Network("proxy enabled but proxy_port is not configured".to_string())
        })?;
    Ok((host, port))
}

async fn dial_via_http_connect(
    profile: &NetworkProfile,
    target_host: &str,
    target_port: u16,
) -> ZydraResult<TcpStream> {
    let (proxy_host, proxy_port) = require_proxy_endpoint(profile)?;
    let mut stream = TcpStream::connect((proxy_host, proxy_port))
        .await
        .map_err(|e| {
            ZydraError::Network(format!(
                "failed to connect to HTTP proxy {proxy_host}:{proxy_port}: {e}"
            ))
        })?;

    let authority = if target_host.contains(':') && !target_host.starts_with('[') {
        format!("[{target_host}]:{target_port}")
    } else {
        format!("{target_host}:{target_port}")
    };

    let mut req = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(username) = profile.proxy_username.as_deref() {
        let password = profile.proxy_password.as_deref().unwrap_or("");
        let encoded = encode_base64(format!("{username}:{password}").as_bytes());
        req.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
    }
    req.push_str("\r\n");

    stream.write_all(req.as_bytes()).await.map_err(|e| {
        ZydraError::Network(format!("failed writing HTTP CONNECT request: {e}"))
    })?;
    stream.flush().await.map_err(|e| {
        ZydraError::Network(format!("failed flushing HTTP CONNECT request: {e}"))
    })?;

    // Read response headers byte-by-byte until `\r\n\r\n` so zero post-tunnel bytes are consumed.
    let mut response = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).await.map_err(|e| {
            ZydraError::Network(format!("HTTP proxy closed before completing CONNECT: {e}"))
        })?;
        response.push(byte[0]);
        if response.len() > MAX_HTTP_PROXY_HEADER_BYTES {
            return Err(ZydraError::Network(
                "HTTP proxy CONNECT response header exceeded 16 KiB limit".to_string(),
            ));
        }
        if response.ends_with(b"\r\n\r\n") {
            break;
        }
    }

    let header_str = String::from_utf8_lossy(&response);
    let status_line = header_str.lines().next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let http_ver = parts.next().unwrap_or("");
    let status_code = parts.next().and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);

    if !http_ver.starts_with("HTTP/1.") || !(200..300).contains(&status_code) {
        return Err(ZydraError::Network(format!(
            "HTTP proxy rejected CONNECT to {authority}: '{status_line}'"
        )));
    }

    Ok(stream)
}

async fn dial_via_socks5(
    profile: &NetworkProfile,
    target_host: &str,
    target_port: u16,
) -> ZydraResult<TcpStream> {
    let (proxy_host, proxy_port) = require_proxy_endpoint(profile)?;
    let mut stream = TcpStream::connect((proxy_host, proxy_port))
        .await
        .map_err(|e| {
            ZydraError::Network(format!(
                "failed to connect to SOCKS5 proxy {proxy_host}:{proxy_port}: {e}"
            ))
        })?;

    // 1. RFC 1928 method negotiation.
    let has_auth = profile.proxy_username.is_some();
    if has_auth {
        stream
            .write_all(&[0x05, 0x02, 0x00, 0x02])
            .await
            .map_err(|e| ZydraError::Network(format!("SOCKS5 greeting write failed: {e}")))?;
    } else {
        stream
            .write_all(&[0x05, 0x01, 0x00])
            .await
            .map_err(|e| ZydraError::Network(format!("SOCKS5 greeting write failed: {e}")))?;
    }

    let mut method_resp = [0u8; 2];
    stream
        .read_exact(&mut method_resp)
        .await
        .map_err(|e| ZydraError::Network(format!("SOCKS5 greeting read failed: {e}")))?;
    if method_resp[0] != 0x05 {
        return Err(ZydraError::Network(format!(
            "unexpected SOCKS5 version byte: 0x{:02x}",
            method_resp[0]
        )));
    }

    match method_resp[1] {
        0x00 => {}
        0x02 => {
            // RFC 1929 Username/Password sub-negotiation.
            let user = profile.proxy_username.as_deref().ok_or_else(|| {
                ZydraError::Network(
                    "SOCKS5 proxy required username/password auth but none configured".to_string(),
                )
            })?;
            let pass = profile.proxy_password.as_deref().unwrap_or("");
            if user.len() > 255 || pass.len() > 255 {
                return Err(ZydraError::Usage(
                    "SOCKS5 username and password must each be <= 255 bytes".to_string(),
                ));
            }
            let mut auth_buf = Vec::with_capacity(3 + user.len() + pass.len());
            auth_buf.push(0x01); // sub-negotiation version
            auth_buf.push(user.len() as u8);
            auth_buf.extend_from_slice(user.as_bytes());
            auth_buf.push(pass.len() as u8);
            auth_buf.extend_from_slice(pass.as_bytes());

            stream
                .write_all(&auth_buf)
                .await
                .map_err(|e| ZydraError::Network(format!("SOCKS5 auth write failed: {e}")))?;

            let mut auth_resp = [0u8; 2];
            stream
                .read_exact(&mut auth_resp)
                .await
                .map_err(|e| ZydraError::Network(format!("SOCKS5 auth read failed: {e}")))?;
            if auth_resp[1] != 0x00 {
                return Err(ZydraError::Network(format!(
                    "SOCKS5 username/password authentication rejected (status 0x{:02x})",
                    auth_resp[1]
                )));
            }
        }
        0xFF => {
            return Err(ZydraError::Network(
                "SOCKS5 proxy rejected all offered authentication methods".to_string(),
            ));
        }
        other => {
            return Err(ZydraError::Network(format!(
                "SOCKS5 proxy selected unsupported auth method 0x{other:02x}"
            )));
        }
    }

    // 2. RFC 1928 CONNECT request.
    let mut connect_req = Vec::with_capacity(32);
    connect_req.extend_from_slice(&[0x05, 0x01, 0x00]); // VER=5, CMD=CONNECT, RSV=0

    if let Ok(ipv4) = target_host.parse::<Ipv4Addr>() {
        connect_req.push(0x01);
        connect_req.extend_from_slice(&ipv4.octets());
    } else if let Ok(ipv6) = target_host.parse::<Ipv6Addr>() {
        connect_req.push(0x04);
        connect_req.extend_from_slice(&ipv6.octets());
    } else {
        let host_bytes = target_host.as_bytes();
        if host_bytes.len() > 255 {
            return Err(ZydraError::Usage(
                "SOCKS5 target hostname exceeds 255 bytes".to_string(),
            ));
        }
        connect_req.push(0x03);
        connect_req.push(host_bytes.len() as u8);
        connect_req.extend_from_slice(host_bytes);
    }
    connect_req.extend_from_slice(&target_port.to_be_bytes());

    stream
        .write_all(&connect_req)
        .await
        .map_err(|e| ZydraError::Network(format!("SOCKS5 CONNECT write failed: {e}")))?;

    // 3. RFC 1928 CONNECT reply.
    let mut head = [0u8; 4];
    stream
        .read_exact(&mut head)
        .await
        .map_err(|e| ZydraError::Network(format!("SOCKS5 CONNECT reply header read failed: {e}")))?;

    if head[0] != 0x05 {
        return Err(ZydraError::Network(format!(
            "unexpected SOCKS5 reply version: 0x{:02x}",
            head[0]
        )));
    }
    if head[1] != 0x00 {
        return Err(ZydraError::Network(format!(
            "SOCKS5 CONNECT to {target_host}:{target_port} failed: {} (0x{:02x})",
            socks5_reply_reason(head[1]),
            head[1]
        )));
    }

    // Consume BND.ADDR + BND.PORT cleanly.
    let addr_len = match head[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut len_buf = [0u8; 1];
            stream.read_exact(&mut len_buf).await.map_err(|e| {
                ZydraError::Network(format!("SOCKS5 reply domain length read failed: {e}"))
            })?;
            usize::from(len_buf[0])
        }
        other => {
            return Err(ZydraError::Network(format!(
                "SOCKS5 reply contained unknown address type 0x{other:02x}"
            )));
        }
    };
    let mut tail = vec![0u8; addr_len + 2];
    stream
        .read_exact(&mut tail)
        .await
        .map_err(|e| ZydraError::Network(format!("SOCKS5 reply bound address read failed: {e}")))?;

    Ok(stream)
}

fn socks5_reply_reason(code: u8) -> &'static str {
    match code {
        0x01 => "general SOCKS server failure",
        0x02 => "connection not allowed by ruleset",
        0x03 => "network unreachable",
        0x04 => "host unreachable",
        0x05 => "connection refused",
        0x06 => "TTL expired",
        0x07 => "command not supported",
        0x08 => "address type not supported",
        _ => "unknown SOCKS5 error",
    }
}

/// Minimal RFC 4648 standard Base64 encoder for HTTP `Proxy-Authorization: Basic`.
pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
