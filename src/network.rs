//! Outbound clients. The host grants each HTTP origin or socket explicitly.
use crate::engine::{Budget, runtime};
use crate::{Error, MAX_BYTES, Result};
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use ureq::http::{HeaderName, HeaderValue, Request, Uri};

const TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const MAX_CALLS: usize = 16;

fn origin(uri: &Uri) -> Option<String> {
    let scheme = uri.scheme_str()?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let authority = uri.authority()?.as_str();
    let host = uri.host()?;
    if host.is_empty()
        || authority.contains('@')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b))
    {
        return None;
    }
    let tail = authority.strip_prefix(host)?;
    if !tail.is_empty() {
        let port = tail.strip_prefix(':')?;
        if port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok()? == 0
        {
            return None;
        }
    }
    Some(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

fn socket(value: &str, udp: bool) -> Option<SocketAddr> {
    let scheme = if udp { "udp://" } else { "tcp://" };
    value
        .strip_prefix(scheme)?
        .parse::<SocketAddr>()
        .ok()
        .filter(|addr| addr.port() != 0)
}

pub(crate) fn grant(value: &str) -> Result<String> {
    let invalid = || {
        Error::new(
            "network_origin",
            "",
            "Use an exact HTTP(S) origin or tcp://IP:PORT or udp://IP:PORT.",
        )
    };
    for udp in [false, true] {
        if let Some(addr) = socket(value, udp) {
            return Ok(format!("{}://{addr}", if udp { "udp" } else { "tcp" }));
        }
    }
    let uri = value.parse::<Uri>().map_err(|_| invalid())?;
    let key = origin(&uri).ok_or_else(invalid)?;
    if value.to_ascii_lowercase() != key && value.to_ascii_lowercase() != format!("{key}/") {
        return Err(invalid());
    }
    Ok(key)
}

fn net_error(pc: usize) -> Error {
    runtime(
        pc,
        "network",
        "Connection failed, timed out or returned an invalid response.",
    )
}
fn too_big(pc: usize) -> Error {
    runtime(pc, "size_limit", "Network payload exceeds 1 MiB.")
}
fn decode(pc: usize, bytes: Vec<u8>) -> Result<String> {
    if bytes.len() > MAX_BYTES {
        return Err(too_big(pc));
    }
    String::from_utf8(bytes).map_err(|_| runtime(pc, "encoding", "Expected a UTF-8 response."))
}

impl Budget {
    fn permit(&mut self, key: &str, pc: usize) -> Result<()> {
        if !self.access.network.contains(key) {
            return Err(runtime(
                pc,
                "network_denied",
                "The host must grant this exact destination with --net.",
            ));
        }
        if self.net_ops >= MAX_CALLS {
            return Err(runtime(
                pc,
                "network_limit",
                "At most 16 network calls per run.",
            ));
        }
        self.net_ops += 1;
        Ok(())
    }

    pub fn exchange(&mut self, endpoint: &str, msg: &str, udp: bool, pc: usize) -> Result<String> {
        let peer = socket(endpoint, udp).ok_or_else(|| {
            runtime(
                pc,
                "address",
                "Expected the matching protocol, numeric IP and port.",
            )
        })?;
        self.permit(&format!("{}://{peer}", if udp { "udp" } else { "tcp" }), pc)?;
        if msg.len() > MAX_BYTES {
            return Err(too_big(pc));
        }
        self.text(pc, msg.len())?;
        let err = |_| net_error(pc);
        let bytes = if udp {
            if msg.len() > 65507 {
                return Err(runtime(
                    pc,
                    "size_limit",
                    "UDP payload exceeds 65,507 bytes.",
                ));
            }
            let local = if peer.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            };
            let sock = UdpSocket::bind(local).map_err(err)?;
            sock.set_read_timeout(Some(TIMEOUT)).map_err(err)?;
            sock.set_write_timeout(Some(TIMEOUT)).map_err(err)?;
            sock.connect(peer).map_err(err)?;
            sock.send(msg.as_bytes()).map_err(err)?;
            let mut data = vec![0; 65536];
            let n = sock.recv(&mut data).map_err(err)?;
            data.truncate(n);
            data
        } else {
            let deadline = Instant::now() + TIMEOUT;
            let remaining = || {
                deadline
                    .checked_duration_since(Instant::now())
                    .ok_or_else(|| net_error(pc))
            };
            let mut stream = TcpStream::connect_timeout(&peer, TIMEOUT).map_err(err)?;
            stream.set_write_timeout(Some(remaining()?)).map_err(err)?;
            stream.write_all(msg.as_bytes()).map_err(err)?;
            stream.shutdown(Shutdown::Write).map_err(err)?;
            let mut data = Vec::new();
            let mut chunk = [0; 8192];
            while data.len() <= MAX_BYTES {
                stream.set_read_timeout(Some(remaining()?)).map_err(err)?;
                let n = stream.read(&mut chunk).map_err(err)?;
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&chunk[..n]);
            }
            data
        };
        self.text(pc, bytes.len())?;
        decode(pc, bytes)
    }

    pub fn http(&mut self, target: &str, mut options: Value, pc: usize) -> Result<Value> {
        let bad_url = || {
            runtime(
                pc,
                "url",
                "Expected an absolute HTTP(S) URL without credentials or fragments.",
            )
        };
        if target.len() > 8192 || target.contains(['#', '\\']) {
            return Err(bad_url());
        }
        let uri = target.parse::<Uri>().map_err(|_| bad_url())?;
        self.permit(&origin(&uri).ok_or_else(bad_url)?, pc)?;
        let invalid = || {
            runtime(
                pc,
                "http_options",
                "Use method, headers and either body (text) or json.",
            )
        };
        let opts = options.as_object_mut().ok_or_else(invalid)?;
        if opts
            .keys()
            .any(|k| !matches!(k.as_str(), "method" | "headers" | "body" | "json"))
            || (opts.contains_key("body") && opts.contains_key("json"))
        {
            return Err(invalid());
        }
        let method = opts.remove("method").unwrap_or(json!("GET"));
        let method = method.as_str().ok_or_else(invalid)?;
        if !matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD") {
            return Err(invalid());
        }
        let mut request = Request::builder().uri(uri).method(method);
        let mut content_type = false;
        if let Some(headers) = opts.remove("headers") {
            let headers = headers.as_object().ok_or_else(invalid)?;
            if headers.len() > 64
                || headers
                    .iter()
                    .map(|(k, v)| k.len() + v.as_str().map_or(0, str::len))
                    .sum::<usize>()
                    > 32768
            {
                return Err(invalid());
            }
            let mut seen = std::collections::HashSet::new();
            for (k, v) in headers {
                let key = HeaderName::from_bytes(k.as_bytes()).map_err(|_| invalid())?;
                // JSON keys are case-sensitive. HTTP field names are not.
                if !seen.insert(key.clone())
                    || matches!(
                        key.as_str(),
                        "host"
                            | "connection"
                            | "transfer-encoding"
                            | "content-length"
                            | "upgrade"
                            | "te"
                            | "trailer"
                            | "expect"
                            | "accept-encoding"
                    )
                    || key.as_str().starts_with("proxy-")
                {
                    return Err(invalid());
                }
                content_type |= key.as_str() == "content-type";
                let val = HeaderValue::from_str(v.as_str().ok_or_else(invalid)?)
                    .map_err(|_| invalid())?;
                request = request.header(key, val);
            }
        }
        let body = if let Some(v) = opts.remove("json") {
            if !content_type {
                request = request.header("content-type", "application/json");
            }
            Some(v.to_string())
        } else if let Some(v) = opts.remove("body") {
            Some(v.as_str().ok_or_else(invalid)?.to_owned())
        } else {
            None
        };
        if let Some(data) = &body {
            if matches!(method, "GET" | "HEAD") {
                return Err(invalid());
            }
            if data.len() > MAX_BYTES {
                return Err(too_big(pc));
            }
            self.text(pc, data.len())?;
        }
        // Keep the same provider as the MySQL driver on Windows GNU.
        #[allow(
            deprecated,
            reason = "rustls 0.23 flags ring for lacking post-quantum support"
        )]
        let provider = rustls::crypto::ring::default_provider();
        let mut tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(provider));
        if let Some(roots) = &self.access.https_roots {
            tls = tls.root_certs(ureq::tls::RootCerts::Specific(roots.clone()));
        }
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .tls_config(tls.build())
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .max_response_header_size(32768)
            .timeout_global(Some(TIMEOUT))
            .build()
            .new_agent();
        let mut response = match body {
            Some(text) => agent.run(request.body(text).map_err(|_| invalid())?),
            None => agent.run(request.body(()).map_err(|_| invalid())?),
        }
        .map_err(|_| net_error(pc))?;
        let status = response.status().as_u16();
        let mut headers = Map::new();
        for (name, value) in response.headers() {
            if let Ok(value) = value.to_str() {
                headers.insert(name.as_str().to_owned(), Value::from(value));
            }
        }
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| net_error(pc))?;
        Ok(json!({"status":status,"headers":headers,"body":decode(pc,bytes)?}))
    }
}
