//! The little of an HTTP/1.1 server that «Compartir esta carpeta» and
//! LocalSend need: one request for each connection, with limits on
//! everything that comes from outside.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// The longest request line and headers taken.
const MAX_HEAD: usize = 16 * 1024;
/// How long a client may take to send them.
const HEAD_TIME: Duration = Duration::from_secs(10);

/// What was asked for. The path and the query are as they came, encoded.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub length: Option<u64>,
    pub range: Option<String>,
    pub if_range: Option<String>,
    /// What of the body came with the headers.
    pub rest: Vec<u8>,
}

/// Reads a request up to its body. An error is a client that does not
/// speak HTTP, says too much or takes too long: it gets no answer.
pub(crate) fn read_request(stream: &mut impl Read) -> io::Result<Request> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
    let start = Instant::now();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        if start.elapsed() > HEAD_TIME {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&chunk[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut parsed = httparse::Request::new(&mut headers);
        let done = parsed.parse(&buf).map_err(|_| bad("not HTTP"))?;
        let httparse::Status::Complete(head) = done else {
            if buf.len() > MAX_HEAD {
                return Err(bad("headers too long"));
            }
            continue;
        };
        if head > MAX_HEAD {
            return Err(bad("headers too long"));
        }
        let target = parsed.path.unwrap_or_default();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let mut request = Request {
            method: parsed.method.unwrap_or_default().to_string(),
            path: path.to_string(),
            query: query.to_string(),
            ..Request::default()
        };
        for h in parsed.headers.iter() {
            let value = std::str::from_utf8(h.value).unwrap_or_default().trim();
            if h.name.eq_ignore_ascii_case("content-length") {
                // Two that differ are how one request is hidden in another.
                let n = value.parse().map_err(|_| bad("bad length"))?;
                if request.length.is_some_and(|before| before != n) {
                    return Err(bad("two lengths"));
                }
                request.length = Some(n);
            } else if h.name.eq_ignore_ascii_case("transfer-encoding") {
                return Err(bad("no chunked requests"));
            } else if h.name.eq_ignore_ascii_case("range") {
                request.range = Some(value.to_string());
            } else if h.name.eq_ignore_ascii_case("if-range") {
                request.if_range = Some(value.to_string());
            }
        }
        request.rest = buf.split_off(head);
        return Ok(request);
    }
}

/// The status line and headers; the connection closes after the answer.
pub(crate) fn write_head(to: &mut impl Write, status: u16, headers: &[(&str, &str)]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Content Too Large",
        416 => "Range Not Satisfiable",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    for (name, value) in headers {
        debug_assert!(!value.contains(['\r', '\n']));
        head.push_str(name);
        head.push_str(": ");
        head.extend(value.chars().filter(|c| !c.is_control()));
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    to.write_all(head.as_bytes())
}

/// `%41` to its byte; `None` when what follows a `%` is not hexadecimal.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let digit = |b: u8| (b as char).to_digit(16);
            let (high, low) = (digit(*bytes.get(i + 1)?)?, digit(*bytes.get(i + 2)?)?);
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

/// Every byte that is not plainly safe in a path, encoded.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `count` random bytes of the system's, in hexadecimal.
pub(crate) fn secret(count: usize) -> io::Result<String> {
    let mut bytes = vec![0u8; count];
    rustls::crypto::aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("no random numbers"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Equal, without telling by the time it takes how much of it is.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shr_requests_are_read_and_limited() {
        let text = b"POST /a%20b?x=1 HTTP/1.1\r\nHost: h\r\nContent-Length: 5\r\nRange: bytes=1-2\r\n\r\nhel";
        let r = read_request(&mut &text[..]).unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.query.as_str()), ("POST", "/a%20b", "x=1"));
        assert_eq!((r.length, r.range.as_deref(), r.rest.as_slice()), (Some(5), Some("bytes=1-2"), &b"hel"[..]));
        for bad in [
            &b"hello there\r\n\r\n"[..],
            b"GET / HTTP/1.1\r\nHost: h\r\n",
            b"POST / HTTP/1.1\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n",
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        ] {
            assert!(read_request(&mut &bad[..]).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(20_000));
        assert!(read_request(&mut long.as_bytes()).is_err());
    }

    #[test]
    fn shr_names_go_and_come_back() {
        for name in ["a b.txt", "ñ%2F?#&\"<>.txt", "100%"] {
            assert_eq!(decode(&encode(name.as_bytes())).unwrap(), name.as_bytes());
        }
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("%4"), None);
        let (a, b) = (secret(16).unwrap(), secret(16).unwrap());
        assert!(a.len() == 32 && a != b && same(&a, &a.clone()) && !same(&a, &b) && !same(&a, &a[1..]));
    }
}
