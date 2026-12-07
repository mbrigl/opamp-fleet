//! A recording HTTP `CONNECT` proxy for tests, written once and included by `#[path]` wherever a
//! test puts a proxy between a client and its server (CLT-proxy-tunnel-in-fleet-transport).
//!
//! It listens on `127.0.0.1`, records the target of every `CONNECT` it reads, and answers as the
//! test asks: it opens the tunnel and relays both ways, answers a fixed head, or never answers.
//! It names nothing but `tokio`, so every crate's tests can include it.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

/// How the proxy answers a `CONNECT`.
#[derive(Debug, Clone)]
pub enum Answer {
    /// It connects to the target, answers 200, and relays both ways.
    Tunnel,
    /// It sends these bytes, the answer head and whatever follows it, and holds the connection.
    Raw(Vec<u8>),
    /// It accepts the connection and never reads or answers.
    Silent,
}

/// A running proxy. It stops when it is dropped.
pub struct RecordingProxy {
    addr: SocketAddr,
    targets: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for RecordingProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl RecordingProxy {
    /// A proxy on `127.0.0.1` that gives every `CONNECT` the answer `answer`.
    pub async fn start(answer: Answer) -> RecordingProxy {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind the proxy");
        let addr = listener.local_addr().expect("the proxy's address");
        let targets = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&targets);
        let task = tokio::spawn(async move {
            // Every connection ends with the proxy: dropping the set aborts its tasks.
            let mut connections = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                connections.spawn(serve(stream, answer.clone(), Arc::clone(&recorded)));
            }
        });
        RecordingProxy {
            addr,
            targets,
            task,
        }
    }

    /// Where the proxy listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Its URL, as `[proxy] url` writes it.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The target of every `CONNECT` read so far, in order, as the request line writes it.
    pub fn targets(&self) -> Vec<String> {
        self.targets.lock().expect("the targets").clone()
    }
}

async fn serve(mut stream: TcpStream, answer: Answer, recorded: Arc<Mutex<Vec<String>>>) {
    if matches!(answer, Answer::Silent) {
        let _held = stream;
        std::future::pending::<()>().await;
        return;
    }
    let mut head = Vec::new();
    let mut buffer = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => head.extend_from_slice(&buffer[..read]),
        }
    }
    let line = String::from_utf8_lossy(&head);
    let target = line
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("CONNECT "))
        .and_then(|rest| rest.split(' ').next())
        .map(str::to_string);
    let Some(target) = target else {
        let _ = stream
            .write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n")
            .await;
        return;
    };
    recorded.lock().expect("the targets").push(target.clone());
    match answer {
        Answer::Tunnel => {
            let host = target
                .rsplit_once(':')
                .map_or(target.as_str(), |(host, _)| host);
            let port = target
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse::<u16>().ok())
                .unwrap_or(443);
            let host = host.trim_start_matches('[').trim_end_matches(']');
            let Ok(mut upstream) = TcpStream::connect((host, port)).await else {
                let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                return;
            };
            if stream
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .is_err()
            {
                return;
            }
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
        }
        Answer::Raw(bytes) => {
            let _ = stream.write_all(&bytes).await;
            std::future::pending::<()>().await;
        }
        Answer::Silent => {}
    }
}
