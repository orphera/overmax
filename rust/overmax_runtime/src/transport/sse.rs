//! Server-Sent Events connections.
//!
//! Whoever publishes an event puts it straight into the queue of each connection.
//! One thread per connection writes its queue out, so publishing never waits.

use overmax_core::lock_or_recover;
use serde_json::Value;
use std::io::Write;
use std::net::TcpStream;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

const MAX_CLIENTS: usize = 16;
/// A client that falls this many events behind is dropped.
const QUEUE_LEN: usize = 32;
const HEARTBEAT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug)]
pub struct SseEvent {
    pub name: &'static str,
    pub payload: Value,
}

struct Client {
    queue: SyncSender<SseEvent>,
    /// Gone once the writer thread has ended.
    writer: Weak<()>,
}

#[derive(Default)]
pub struct SseClients(Mutex<Vec<Client>>);

impl SseClients {
    pub fn send(&self, event: &SseEvent) {
        lock_or_recover(&self.0).retain(|c| c.queue.try_send(event.clone()).is_ok());
    }

    /// Adds a connection, or closes it when there are too many.
    /// `first` is sent before any later event; `format` gets the event and its number.
    pub fn add(
        &self,
        stream: TcpStream,
        first: impl FnOnce() -> Option<SseEvent>,
        format: impl Fn(&SseEvent, u64) -> String + Send + 'static,
    ) {
        let mut clients = lock_or_recover(&self.0);
        clients.retain(|c| c.writer.strong_count() > 0);
        if clients.len() >= MAX_CLIENTS {
            return;
        }
        let (queue, events) = sync_channel(QUEUE_LEN);
        if let Some(event) = first() {
            let _ = queue.try_send(event);
        }
        let alive = Arc::new(());
        clients.push(Client {
            queue,
            writer: Arc::downgrade(&alive),
        });
        let _ = std::thread::Builder::new()
            .name("sse-writer".into())
            .spawn(move || {
                let _alive = alive;
                let _ = write_events(stream, &events, format);
            });
    }

    pub fn close_all(&self) {
        lock_or_recover(&self.0).clear();
    }
}

fn write_events(
    mut stream: TcpStream,
    events: &Receiver<SseEvent>,
    format: impl Fn(&SseEvent, u64) -> String,
) -> std::io::Result<()> {
    let mut seq = 0;
    loop {
        match events.recv_timeout(HEARTBEAT) {
            Ok(event) => {
                stream.write_all(format(&event, seq).as_bytes())?;
                seq += 1;
            }
            Err(RecvTimeoutError::Timeout) => stream.write_all(b": ping\n\n")?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}
