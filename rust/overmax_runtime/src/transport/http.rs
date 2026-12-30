//! The little HTTP that the IPC server needs, on std only.

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::RangeInclusive;
use std::time::Duration;

/// How long a client may keep us waiting.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Opens `preferred`, or else the first free port of `band`.
pub fn bind(preferred: u16, band: RangeInclusive<u16>) -> Option<(TcpListener, u16)> {
    std::iter::once(preferred).chain(band).find_map(|port| {
        let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
        listener.set_nonblocking(true).ok()?;
        Some((listener, port))
    })
}

pub struct Request<'a> {
    pub method: String,
    pub path: String,
    host: String,
    pub content_type: String,
    pub content_length: usize,
    reader: BufReader<&'a TcpStream>,
}

impl<'a> Request<'a> {
    pub fn read(stream: &'a TcpStream) -> std::io::Result<Self> {
        // On Windows an accepted socket does not wait either when its listener does not.
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut reader = BufReader::new(stream);

        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut words = line.split_whitespace();
        let method = words.next().unwrap_or_default().to_ascii_uppercase();
        let target = words.next().unwrap_or("/");
        let path = target.split('?').next().unwrap_or("/").to_string();
        let mut request = Self {
            method,
            path,
            host: String::new(),
            content_type: String::new(),
            content_length: 0,
            reader,
        };
        loop {
            let mut line = String::new();
            request.reader.read_line(&mut line)?;
            let Some((name, value)) = line.trim_end().split_once(':') else {
                return Ok(request);
            };
            let value = value.trim().to_ascii_lowercase();
            match name.to_ascii_lowercase().as_str() {
                "host" => request.host = value,
                "content-type" => request.content_type = value,
                "content-length" => request.content_length = value.parse().unwrap_or(0),
                _ => {}
            }
        }
    }

    /// A web page can point its own name at this PC, but it cannot change the name it sends.
    pub fn is_for_this_pc(&self) -> bool {
        let is_port = |port: &str| port.bytes().all(|b| b.is_ascii_digit());
        let name = match self.host.rsplit_once(":") {
            Some((name, port)) if is_port(port) => name,
            _ => &self.host,
        };
        ["127.0.0.1", "localhost", "[::1]"].contains(&name)
    }

    pub fn body(&mut self) -> std::io::Result<String> {
        let mut body = vec![0; self.content_length];
        self.reader.read_exact(&mut body)?;
        Ok(String::from_utf8_lossy(&body).into_owned())
    }
}

/// `headers` are extra header lines, each ending in `\r\n`.
pub fn respond_json(
    mut stream: &TcpStream,
    status: &str,
    headers: &str,
    body: &Value,
) -> std::io::Result<()> {
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

pub fn respond_event_stream(mut stream: &TcpStream) -> std::io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\n\
        Content-Type: text/event-stream\r\n\
        Cache-Control: no-cache\r\n\
        Connection: keep-alive\r\n\r\n",
    )
}
