//! What the compositor sockets have in common: connecting, asking once, and reading a
//! stream of messages.

use super::REQUERY_INTERVAL;
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

fn connect(socket: &Path) -> Result<UnixStream, String> {
    let open = || {
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
        stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
        Ok(stream)
    };
    open().map_err(|error: std::io::Error| format!("connect {}: {error}", socket.display()))
}

/// Sends one request on its own connection and reads the JSON reply up to the end.
pub(super) fn request_json(socket: &Path, request: &[u8]) -> Result<Value, String> {
    let mut stream = connect(socket)?;
    let mut reply = Vec::new();
    stream
        .write_all(request)
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .and_then(|()| {
            stream
                .take(MAX_MESSAGE_BYTES as u64 + 1)
                .read_to_end(&mut reply)
        })
        .map_err(|error| format!("IPC request: {error}"))?;
    if reply.len() > MAX_MESSAGE_BYTES {
        return Err("IPC reply is too large".to_string());
    }
    serde_json::from_slice(&reply).map_err(|error| format!("invalid IPC reply: {error}"))
}

/// Length of the first message in the bytes, or `None` while it is incomplete.
pub(super) type MessageLen = fn(&[u8]) -> Result<Option<usize>, String>;

/// Messages that end with a newline.
pub(super) fn line_len(bytes: &[u8]) -> Result<Option<usize>, String> {
    Ok(bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .map(|end| end + 1))
}

/// A connection that carries many messages.
pub(super) struct MessageStream {
    stream: UnixStream,
    message_len: MessageLen,
    pending: Vec<u8>,
}

impl MessageStream {
    pub(super) fn connect(socket: &Path, message_len: MessageLen) -> Result<Self, String> {
        Ok(Self::new(connect(socket)?, message_len))
    }

    fn new(stream: UnixStream, message_len: MessageLen) -> Self {
        Self {
            stream,
            message_len,
            pending: Vec::new(),
        }
    }

    /// Sends a request and returns the next message.
    pub(super) fn request(&mut self, request: &[u8]) -> Result<Vec<u8>, String> {
        self.stream
            .write_all(request)
            .map_err(|error| format!("IPC request: {error}"))?;
        self.next_within(SOCKET_TIMEOUT)?
            .ok_or_else(|| "no IPC reply".to_string())
    }

    /// The next event, or `None` when nothing complete arrived within `REQUERY_INTERVAL`.
    pub(super) fn next_event(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.next_within(REQUERY_INTERVAL)
    }

    /// A message that is cut off by the timeout is kept and completed by a later call.
    fn next_within(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        self.stream
            .set_read_timeout(Some(timeout))
            .map_err(|error| error.to_string())?;
        loop {
            if let Some(len) = (self.message_len)(&self.pending)? {
                return Ok(Some(self.pending.drain(..len).collect()));
            }
            if self.pending.len() > MAX_MESSAGE_BYTES {
                return Err("IPC message is too large".to_string());
            }
            let mut chunk = [0; 16 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("IPC connection closed".to_string()),
                Ok(len) => self.pending.extend_from_slice(&chunk[..len]),
                Err(error) => match error.kind() {
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => return Ok(None),
                    ErrorKind::Interrupted => {}
                    _ => return Err(format!("read IPC: {error}")),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_cut_off_by_the_timeout_is_completed_later() {
        let (mut writer, reader) = UnixStream::pair().unwrap();
        let mut events = MessageStream::new(reader, line_len);
        let wait = Duration::from_millis(20);

        // The cut is inside a three-byte character.
        let line = "windowtitle>>가\n".as_bytes();
        writer.write_all(&line[..14]).unwrap();
        assert_eq!(events.next_within(wait), Ok(None));
        writer.write_all(&line[14..]).unwrap();
        writer.write_all(b"a\nb\nc").unwrap();
        let mut next = || events.next_within(Duration::from_secs(3));
        assert_eq!(next(), Ok(Some(line.to_vec())));
        assert_eq!(next(), Ok(Some(b"a\n".to_vec())));
        assert_eq!(next(), Ok(Some(b"b\n".to_vec())));
        drop(writer);
        assert!(next().is_err());
    }
}
