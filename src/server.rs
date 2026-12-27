//! Loopback development transport. One bounded HTTP/1.1 request per connection.
//! Application code receives data, never socket handles or raw response headers.
use super::{io_error, report};
use aicode::{
    Access, MAX_BYTES, Result, parse_json,
    web::{App, Response},
};
use http::StatusCode;
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::{Duration, Instant},
};

const MAX_HEAD: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

pub fn serve(app: App, port: u16, access: Access, out: &mut impl Write) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(io_error)?;
    let addr = listener.local_addr().map_err(io_error)?;
    report(
        out,
        json!({"ok":true,"url":format!("http://{addr}"),"port":addr.port()}),
    )?;
    out.flush().map_err(io_error)?;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    match listener.accept() {
                        Ok((mut socket, _)) => {
                            let _ = handle(&mut socket, addr.port(), &app, &access);
                        }
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            });
        }
    });
    Err(aicode::Error::new("server", "", "Listener closed."))
}

fn handle(socket: &mut TcpStream, port: u16, app: &App, access: &Access) -> io::Result<()> {
    let mut head_only = false;
    let reply = match request(socket, port, app, access, &mut head_only) {
        Ok(reply) => reply,
        Err(status) => Response {
            status: status.as_u16(),
            body: json!({"error":status.canonical_reason().unwrap_or("Request failed")}),
            allow: vec![],
        },
    };
    let status = StatusCode::from_u16(reply.status).expect("checked HTTP status");
    let mut head = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/json; charset=utf-8\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\n"
    );
    if !reply.allow.is_empty() {
        head.push_str(&format!("Allow: {}\r\n", reply.allow.join(", ")))
    }
    let body = if matches!(reply.status, 204 | 205 | 304) {
        String::new()
    } else {
        reply.body.to_string()
    };
    if !matches!(reply.status, 204 | 304) {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()))
    }
    head.push_str("\r\n");
    socket.set_write_timeout(Some(TIMEOUT))?;
    socket.write_all(head.as_bytes())?;
    if !head_only {
        socket.write_all(body.as_bytes())?
    }
    Ok(())
}

type HttpResult<T> = std::result::Result<T, StatusCode>;
const BAD: StatusCode = StatusCode::BAD_REQUEST;

fn receive(socket: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> HttpResult<usize> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(StatusCode::REQUEST_TIMEOUT);
    }
    socket.set_read_timeout(Some(left)).map_err(|_| BAD)?;
    match socket.read(buf) {
        Ok(0) => Err(BAD),
        Ok(n) => Ok(n),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Err(StatusCode::REQUEST_TIMEOUT)
        }
        Err(_) => Err(BAD),
    }
}

fn request(
    socket: &mut TcpStream,
    port: u16,
    app: &App,
    access: &Access,
    head_only: &mut bool,
) -> HttpResult<Response> {
    let deadline = Instant::now() + TIMEOUT;
    let mut buf = [0u8; MAX_HEAD];
    let mut used: usize = 0;
    let end = loop {
        let start = used.saturating_sub(3);
        used += receive(socket, &mut buf[used..], deadline)?;
        if let Some(offset) = buf[start..used].windows(4).position(|w| w == b"\r\n\r\n") {
            break start + offset + 4;
        }
        if used == MAX_HEAD {
            return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
        }
    };
    // Accept CRLF framing only, even if the parser tolerates a bare LF.
    if buf[..end]
        .windows(2)
        .any(|w| (w[0] == b'\r' && w[1] != b'\n') || (w[0] != b'\r' && w[1] == b'\n'))
        || buf[0].is_ascii_whitespace()
    {
        return Err(BAD);
    }
    let mut slots = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut slots);
    let status = parsed.parse(&buf[..end]).map_err(|e| match e {
        httparse::Error::TooManyHeaders => StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
        _ => BAD,
    })?;
    if status != httparse::Status::Complete(end) || parsed.version != Some(1) {
        return Err(BAD);
    }
    let method = parsed.method.ok_or(BAD)?;
    *head_only = method == "HEAD";
    let target = parsed.path.ok_or(BAD)?;
    let mut headers = BTreeMap::new();
    for h in parsed.headers.iter() {
        let value = std::str::from_utf8(h.value)
            .map_err(|_| BAD)?
            .trim_matches([' ', '\t']);
        if headers
            .insert(h.name.to_ascii_lowercase(), value.to_owned())
            .is_some()
        {
            return Err(BAD);
        }
    }
    let host = headers.get("host").ok_or(BAD)?;
    let suffix = if port == 80 {
        String::new()
    } else {
        format!(":{port}")
    };
    if (host != &format!("127.0.0.1{suffix}") && host != &format!("localhost{suffix}"))
        || headers
            .get("origin")
            .is_some_and(|origin| origin != &format!("http://{host}"))
        || headers
            .get("sec-fetch-site")
            .is_some_and(|site| !matches!(site.as_str(), "none" | "same-origin"))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if headers.contains_key("transfer-encoding") || headers.contains_key("content-encoding") {
        return Err(BAD);
    }
    if headers.contains_key("expect") {
        return Err(StatusCode::EXPECTATION_FAILED);
    }
    let length = match headers.get("content-length") {
        Some(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s
            .parse::<usize>()
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?,
        Some(_) => return Err(BAD),
        None => 0,
    };
    if length > MAX_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    if used - end > length {
        return Err(BAD);
    }
    let body = if length == 0 {
        None
    } else {
        if !headers.get("content-type").is_some_and(|s| {
            s.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        }) {
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let mut bytes = vec![0; length];
        let mut n = used - end;
        bytes[..n].copy_from_slice(&buf[end..used]);
        while n < length {
            n += receive(socket, &mut bytes[n..], deadline)?
        }
        Some(parse_json(std::str::from_utf8(&bytes).map_err(|_| BAD)?).map_err(|_| BAD)?)
    };
    // Keep unrelated browser cookies out of local applications.
    headers.remove("cookie");
    app.dispatch(method, target, &headers, body, access)
        .map_err(|e| {
            let _ = writeln!(io::stderr(), "AICode request failed ({})", e.code);
            StatusCode::INTERNAL_SERVER_ERROR
        })
}
