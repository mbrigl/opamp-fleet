//! A recording HTTP `CONNECT` proxy for tests, written once and included by `#[path]` wherever a
//! test puts a proxy between a client and its server.
//!
//! It listens on `127.0.0.1`, records the target of every `CONNECT` it reads and the
//! `Proxy-Authorization` it carried, and answers as the test asks: it opens the tunnel and relays
//! both ways, answers a fixed head, or never answers. It names nothing but `tokio`, so every
//! crate's tests can include it.

// CLT-proxy-tunnel-in-fleet-transport.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
    targets: Arc<Mutex<Vec<(String, Instant)>>>,
    /// The `Proxy-Authorization` of every `CONNECT`, in order, `None` where it carried none.
    authorizations: Arc<Mutex<Vec<Option<String>>>>,
    /// How many `CONNECT`s have been read, for a test to wait on.
    count: tokio::sync::watch::Receiver<usize>,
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
        let authorizations = Arc::new(Mutex::new(Vec::new()));
        let carried = Arc::clone(&authorizations);
        let (counted, count) = tokio::sync::watch::channel(0);
        let counted = Arc::new(counted);
        let task = tokio::spawn(async move {
            // Every connection ends with the proxy: dropping the set aborts its tasks.
            let mut connections = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                connections.spawn(serve(
                    stream,
                    answer.clone(),
                    Arc::clone(&recorded),
                    Arc::clone(&carried),
                    Arc::clone(&counted),
                ));
            }
        });
        RecordingProxy {
            addr,
            targets,
            authorizations,
            count,
            task,
        }
    }

    /// Where the proxy listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Its URL, as a client names the proxy.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The target of every `CONNECT` read so far, in order, as the request line writes it.
    pub fn targets(&self) -> Vec<String> {
        let targets = self.targets.lock().expect("the targets");
        targets.iter().map(|(target, _)| target.clone()).collect()
    }

    /// Waits until `n` `CONNECT`s have been read: the event a test waits for, with no time of its
    /// own. The caller bounds the wait.
    pub async fn until(&self, n: usize) {
        let mut count = self.count.clone();
        count
            .wait_for(|count| *count >= n)
            .await
            .expect("the proxy runs");
    }

    /// The `Proxy-Authorization` each `CONNECT` carried, in order, `None` where it carried none.
    pub fn authorizations(&self) -> Vec<Option<String>> {
        self.authorizations
            .lock()
            .expect("the authorizations")
            .clone()
    }

    /// When each `CONNECT` was read, in order.
    pub fn arrivals(&self) -> Vec<Instant> {
        let targets = self.targets.lock().expect("the targets");
        targets.iter().map(|(_, at)| *at).collect()
    }
}

async fn serve(
    mut stream: TcpStream,
    answer: Answer,
    recorded: Arc<Mutex<Vec<(String, Instant)>>>,
    carried: Arc<Mutex<Vec<Option<String>>>>,
    counted: Arc<tokio::sync::watch::Sender<usize>>,
) {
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
    let authorization = line.lines().skip(1).find_map(|header| {
        let (name, value) = header.split_once(':')?;
        name.eq_ignore_ascii_case("proxy-authorization")
            .then(|| value.trim().to_string())
    });
    carried
        .lock()
        .expect("the authorizations")
        .push(authorization);
    recorded
        .lock()
        .expect("the targets")
        .push((target.clone(), Instant::now()));
    counted.send_modify(|count| *count += 1);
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
            // The tests' servers listen on 127.0.0.1, and the tests name them `localhost`, which
            // resolves to ::1 as well, and on Windows to ::1 first. A refused connection takes
            // about two seconds there, as Windows sends its SYN again after a reset. That is
            // longer than the one-second bound a test's Client gives the proxy to answer. So the
            // proxy dials the IPv4 addresses first.
            let mut addresses: Vec<SocketAddr> = match tokio::net::lookup_host((host, port)).await {
                Ok(addresses) => addresses.collect(),
                Err(_) => Vec::new(),
            };
            addresses.sort_by_key(|address| !address.is_ipv4());
            let mut upstream = None;
            for address in addresses {
                if let Ok(connected) = TcpStream::connect(address).await {
                    upstream = Some(connected);
                    break;
                }
            }
            let Some(mut upstream) = upstream else {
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
