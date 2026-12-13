//! The plain-HTTP(S) transport: one POST per exchange, polling at the interval the application
//! sets, with an immediate follow-up while something is owed — so an outcome is acknowledged now,
//! not a poll later.
//!
//! Every Agent of the session is polled each cycle — one exchange per Agent, since a plain-HTTP
//! exchange carries exactly one `AgentToServer`; the HTTP client's connection pool is the one
//! connection here.

use std::time::Duration;

use hivevm_opamp::endpoint::PROTOBUF_CONTENT_TYPE;
use hivevm_opamp::proto::{AgentToServer, ServerToAgent};
use hivevm_opamp::uid::InstanceUid;
use hivevm_transport::client::Backoff;
use prost::Message;
use tracing::{info, warn};

use hivevm_opamp::client::{AfterReply, Ended, ReportSink, Session, StopSignal};

use super::ConnectionError;

/// One plain-HTTP connection's material, built by the application.
pub struct Settings {
    /// `http://` or `https://`.
    pub endpoint: String,
    /// The client every exchange goes through — trust, identity and default headers (the
    /// `Authorization` header, typically) are the application's to configure on it.
    pub client: reqwest::Client,
    /// How long to wait between cycles once nothing is owed.
    pub poll: Duration,
    /// The largest request and response body, after decompression.
    pub max_message_size: usize,
}

/// Runs the session by polling until it is stopped or asks to end.
///
/// # Errors
/// None today; the `Result` keeps the drivers' signatures alike.
pub async fn run<S: Session, X: StopSignal>(
    settings: &Settings,
    session: &mut S,
    stop: &mut X,
) -> Result<Ended, ConnectionError> {
    let client = &settings.client;
    let endpoint = settings.endpoint.as_str();
    let limit = settings.max_message_size;
    info!(%endpoint, interval = ?settings.poll, "polling");

    // A Server that has never heard of these Agents needs full snapshots first.
    let mut reports = session.connected();
    let mut ended = Ended::Stopped;
    // Refusals in a row, `Unavailable` and throttling alike, wait at least the next step, so a
    // Server that names no wait, or zero, is not polled at once (SEC-tls13-bounded-input-capped-waits §4); an exchange
    // that is answered starts the steps again.
    let mut refused = Backoff::new();
    'poll: loop {
        // The routine cycle, then immediate follow-ups until no Agent owes a report — an outcome
        // is acknowledged now, not a poll later.
        loop {
            for report in reports {
                match exchange(client, endpoint, report, limit).await {
                    Ok(reply) => {
                        if let Some(named) = session.on_reply(&reply) {
                            let delay = refused.at_least_a_step(named);
                            tokio::select! {
                                () = tokio::time::sleep(delay) => {}
                                () = stop.requested() => break 'poll,
                            }
                            reports = session.routine();
                            continue 'poll;
                        }
                        refused.reset();
                    }
                    // The Server is overloaded, not out of step: wait as it asked and come back
                    // with the same reports. Nothing was processed, so nothing has to be rebuilt.
                    Err(Exchange::Throttled { after, status }) => {
                        let after = refused.at_least_a_step(after);
                        warn!(%status, delay = ?after, "the server is throttling; waiting");
                        tokio::select! {
                            () = tokio::time::sleep(after) => {}
                            () = stop.requested() => break 'poll,
                        }
                        reports = session.routine();
                        continue 'poll;
                    }
                    // Refused on its own terms — retrying it unchanged is what the specification
                    // forbids for a `413`, and a full snapshot would make the retry larger still.
                    Err(e @ Exchange::Refused(_)) => warn!(error = %e, "report refused"),
                    Err(e) => {
                        warn!(error = %e, "exchange failed");
                        // A report was lost; full snapshots so the Server can rebuild.
                        session.exchange_failed();
                    }
                }
            }
            let mut sink = PollSink {
                client,
                endpoint,
                limit,
            };
            let after = session.after_reply(&mut sink).await;
            reports = session.owed();
            match after {
                AfterReply::Reconnect => return Ok(Ended::Reconnect),
                AfterReply::End => {
                    // Send what is owed, then leave through the goodbyes below, as a stop does.
                    if !reports.is_empty() {
                        let _ = sink.send(reports).await;
                    }
                    ended = Ended::End;
                    break 'poll;
                }
                // The polling sink leaves owed reports to this loop, so none is lost on the way.
                AfterReply::Continue | AfterReply::ConnectionLost => {}
            }
            if reports.is_empty() {
                break;
            }
        }
        tokio::select! {
            () = tokio::time::sleep(settings.poll) => {}
            // Something changed: exchange now, not at the next poll.
            () = session.changed() => {}
            () = stop.requested() => break,
        }
        reports = session.routine();
    }

    // What the Agents run stops first; then the specification's final messages, one per Agent —
    // which it asks the plain-HTTP transport for too, so the Server marks the Agents disconnected
    // now instead of after a missed poll.
    session.stop().await;
    for goodbye in session.goodbyes() {
        let _ = exchange(client, endpoint, goodbye, limit).await;
    }
    info!("disconnected");
    Ok(ended)
}

/// This transport's way of putting reports on the wire — one exchange each — for jobs that report
/// while they run. The Server's replies are discarded: an interim progress report asks nothing, and
/// anything the Server wants to say is picked up by the polling loop that resumes right after.
struct PollSink<'a> {
    client: &'a reqwest::Client,
    endpoint: &'a str,
    limit: usize,
}

impl ReportSink for PollSink<'_> {
    async fn send(&mut self, reports: Vec<AgentToServer>) -> Result<(), ()> {
        for report in reports {
            exchange(self.client, self.endpoint, report, self.limit)
                .await
                .map_err(|_| ())?;
        }
        Ok(())
    }

    /// Owed reports stay owed: the poll loop sends them next, as exchanges whose replies it
    /// handles — sent from here, a reply carrying the next offer would be dropped.
    fn sends_owed_now(&self) -> bool {
        false
    }
}

/// One exchange: `AgentToServer` out, `ServerToAgent` back — both under `limit`, the size limit
/// the Baseline requires on this transport in either direction.
async fn exchange(
    client: &reqwest::Client,
    endpoint: &str,
    report: AgentToServer,
    limit: usize,
) -> Result<ServerToAgent, Exchange> {
    // The send side: a request past the limit is not made at all.
    let body = report.encode_to_vec();
    if body.len() > limit {
        // Refused rather than failed, for the same reason a `413` is: re-arming a full snapshot
        // would only make the next attempt bigger.
        return Err(Exchange::Refused(format!(
            "discarding a report of {} bytes: it exceeds the {limit}-byte message size limit",
            body.len()
        )));
    }
    let mut request = client
        .post(endpoint)
        .header(reqwest::header::CONTENT_TYPE, PROTOBUF_CONTENT_TYPE)
        .body(body);
    // The Baseline's SHOULD: the instance_uid of the message this request carries, in the canonical
    // UUID string form. It lets a proxy or a log route by Agent without parsing the protobuf body —
    // which is the whole reason it is a header and not only a field.
    if let Some(uid) = InstanceUid::from_wire(&report.instance_uid) {
        request = request.header(INSTANCE_UID_HEADER, uid.to_string());
    }
    let response = request.send().await.map_err(|e| {
        // An exchange carries text alone, so the request's failure, which the error leaves to
        // `source()`, is written after its message.
        let error = super::connection::unreached(endpoint, e);
        let cause = std::error::Error::source(&error)
            .map(|cause| format!(": {cause}"))
            .unwrap_or_default();
        Exchange::failed(&format!("{error}{cause}"))
    })?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Exchange::failed(
            "admission failed: the server refused this client (HTTP 401)",
        ));
    }
    // Throttling (the Baseline, *Throttling*, plain HTTP): the Server may answer 503 or 429 and
    // *"MAY optionally set Retry-After … The Client SHOULD honour the corresponding requirements of
    // HTTP specification."* Answered by waiting rather than by polling on regardless.
    if status == reqwest::StatusCode::SERVICE_UNAVAILABLE
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        // `Retry-After` as delta-seconds, the form a throttling Server sends. The header's other
        // form — an HTTP date — is deliberately not parsed: doing so means an IMF-fixdate parser,
        // and pulling a dependency in for it is an architecture-relevant decision (`AGENTS.md`
        // §3.1) that a fallback answers just as well. An unparsable value waits the Baseline's
        // *"minimum recommended retry interval"* of 30 seconds — which for a Server that is
        // overloaded is the conservative reading of a header it sent to be given room.
        let after = hivevm_transport::response::retry_after(response.headers())
            .unwrap_or(MIN_RETRY_INTERVAL);
        return Err(Exchange::Throttled { status, after });
    }
    // `413` is the size limit the Baseline puts on the Server's receiving side, and it adds: *"after
    // which the Client MUST NOT retry the same request."* So it is reported as a refusal of *this*
    // report rather than as a lost exchange — the difference matters, because a lost exchange arms
    // a full snapshot, which would make the next request larger than the one just refused.
    if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
        return Err(Exchange::Refused(format!(
            "the server refused the report as too large ({status}); not retrying it"
        )));
    }
    if !status.is_success() {
        return Err(Exchange::failed(&format!("the server answered {status}")));
    }
    let body = hivevm_transport::response::read_within(response, limit)
        .await
        .map_err(|e| Exchange::failed(&unreadable(&e)))?;
    ServerToAgent::decode(body.as_slice())
        .map_err(|e| Exchange::failed(&format!("undecodable response: {e}")))
}

/// The header the Baseline asks a plain-HTTP Client to set, alongside the body's own field.
const INSTANCE_UID_HEADER: &str = "OpAMP-Instance-UID";

/// The Baseline's *"minimum recommended retry interval"* when the Server throttles without saying
/// for how long.
const MIN_RETRY_INTERVAL: Duration = Duration::from_secs(30);

/// How an exchange failed, because the three cases are answered differently.
pub enum Exchange {
    /// The exchange was lost — the Server may be missing state, so the next report is a full one.
    Failed(String),
    /// The Server is throttling: wait, then carry on. Not a lost exchange; nothing was processed,
    /// and nothing about the Agent's state changed.
    Throttled {
        status: reqwest::StatusCode,
        after: Duration,
    },
    /// The Server refused this report and it must not be sent again as it stands.
    Refused(String),
}

impl Exchange {
    fn failed(message: &str) -> Self {
        Exchange::Failed(message.to_string())
    }
}

impl std::fmt::Display for Exchange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Exchange::Failed(message) | Exchange::Refused(message) => f.write_str(message),
            Exchange::Throttled { status, after } => {
                write!(f, "the server is throttling ({status}); waiting {after:?}")
            }
        }
    }
}

/// The refusal of a body past `limit`, stated or grown, in the driver's words.
///
/// The Baseline requires the Client to enforce the limit on what it *receives*, after any
/// decompression — so `hivevm_transport::response::read_within` takes the body chunk by chunk
/// (reqwest has already inflated gzip by then) and abandons it the moment it grows too big, rather
/// than buffering it whole and measuring it afterwards, which is the allocation the limit exists
/// to prevent. A body whose `Content-Length` states more is refused before it is read.
fn unreadable(error: &hivevm_transport::response::ReadError) -> String {
    use hivevm_transport::response::ReadError;
    match error {
        ReadError::StatedPastLimit { limit, .. } | ReadError::PastLimit { limit, .. } => {
            format!("discarding the response: it exceeds the {limit}-byte message size limit")
        }
        ReadError::Failed(e) => format!("cannot read the response: {e}"),
        _ => format!("cannot read the response: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// The workspace builds reqwest without a TLS provider of its own (SEC-tls13-bounded-input-capped-waits); install the one
    /// every binary installs, even though these exchanges are plaintext.
    fn install_ring_provider() {
        hivevm_tls::install_ring_provider();
    }

    /// The Baseline: the Client MUST NOT make a request whose body exceeds the size limit — it
    /// never reaches the network, so no server has to refuse it.
    #[tokio::test]
    async fn an_oversized_report_is_never_sent() {
        install_ring_provider();
        let report = AgentToServer {
            instance_uid: vec![9; 512],
            ..Default::default()
        };
        // Port 1 is unreachable: if the check did not fire first, this would fail as a connection
        // error instead — which is exactly what the assertion tells apart.
        let err = exchange(
            &reqwest::Client::new(),
            "http://127.0.0.1:1/v1/opamp",
            report,
            64,
        )
        .await
        .expect_err("the report exceeds the limit");
        assert!(err.to_string().contains("exceeds"), "{err}");
    }

    /// An exchange that reaches no server names the endpoint and the request's failure after it.
    #[tokio::test]
    async fn an_unreached_exchange_names_its_cause() {
        install_ring_provider();
        let endpoint = "http://127.0.0.1:1/v1/opamp";
        let err = exchange(
            &reqwest::Client::new(),
            endpoint,
            AgentToServer::default(),
            1024,
        )
        .await
        .expect_err("port 1 is unreachable");
        let Exchange::Failed(message) = err else {
            panic!("not a lost exchange: {err}");
        };
        let request = reqwest::Client::new()
            .post(endpoint)
            .send()
            .await
            .expect_err("port 1 is unreachable");
        assert_eq!(message, format!("cannot reach {endpoint}: {request}"));
    }

    /// A stub that answers every request with one canned response and records what it was sent, so
    /// a test can assert on the request as well as on how the answer was handled.
    async fn stub(response: &'static str) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recorder = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut scratch = [0u8; 2048];
                let read = stream.read(&mut scratch).await.unwrap_or(0);
                recorder
                    .lock()
                    .expect("lock")
                    .push(String::from_utf8_lossy(&scratch[..read]).to_string());
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });
        (addr, seen)
    }

    fn report_for(uid: &InstanceUid) -> AgentToServer {
        AgentToServer {
            instance_uid: uid.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    /// The Baseline: *"The Client SHOULD set 'OpAMP-Instance-UID' request header to the value of the
    /// instance_uid field encoded in canonical string representation of the UUID."* It is what lets
    /// an intermediary route by Agent without decoding the body.
    #[tokio::test]
    async fn the_instance_uid_rides_as_a_header() {
        install_ring_provider();
        let (addr, seen) =
            stub("HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        let uid = InstanceUid::default();

        let _ = exchange(
            &reqwest::Client::new(),
            &format!("http://{addr}/v1/opamp"),
            report_for(&uid),
            8192,
        )
        .await;

        let requests = seen.lock().expect("lock");
        let request = requests.first().expect("a request reached the stub");
        let expected = format!("{INSTANCE_UID_HEADER}: {uid}").to_lowercase();
        assert!(
            request.to_lowercase().contains(&expected),
            "expected {expected:?} in:\n{request}"
        );
    }

    /// A Session that reports one empty message every cycle and asks nothing of the replies.
    struct Polling;

    impl Session for Polling {
        fn connected(&mut self) -> Vec<AgentToServer> {
            vec![AgentToServer::default()]
        }
        fn routine(&mut self) -> Vec<AgentToServer> {
            vec![AgentToServer::default()]
        }
        fn owed(&mut self) -> Vec<AgentToServer> {
            Vec::new()
        }
        fn on_reply(&mut self, reply: &ServerToAgent) -> Option<Duration> {
            // As the Client's session does: an `Unavailable` names its wait, zero when unset.
            reply.error_response.as_ref().map(|_| Duration::ZERO)
        }
        async fn after_reply<K: ReportSink>(&mut self, _: &mut K) -> AfterReply {
            AfterReply::Continue
        }
        async fn changed(&mut self) {
            std::future::pending::<()>().await;
        }
        fn exchange_failed(&mut self) {}
        async fn stop(&mut self) {}
        fn goodbyes(&mut self) -> Vec<AgentToServer> {
            Vec::new()
        }
    }

    /// Stops the driver once its time is up.
    struct After(tokio::time::Instant);

    impl StopSignal for After {
        fn requested(&mut self) -> impl std::future::Future<Output = ()> + Send {
            tokio::time::sleep_until(self.0)
        }
    }

    /// How many polls the driver sends in 2.5 s to a Server that answers each one with `response`.
    async fn polls_in_two_and_a_half_seconds(response: &'static str) -> usize {
        install_ring_provider();
        let (addr, seen) = stub(response).await;
        let settings = Settings {
            endpoint: format!("http://{addr}/v1/opamp"),
            client: reqwest::Client::new(),
            poll: Duration::from_secs(3600),
            max_message_size: 8192,
        };
        let stop = tokio::time::Instant::now() + Duration::from_millis(2500);
        run(&settings, &mut Polling, &mut After(stop))
            .await
            .expect("run");
        let polls = seen.lock().expect("lock").len();
        polls
    }

    /// A Server that refuses every poll and names no wait is not polled at once: the waits grow
    /// along the backoff, 0.5 to 1 s, then 1 to 2 s, so 2.5 s hold three polls at most, where
    /// polling at once would send hundreds. Likewise after `503` with `Retry-After: 0`.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[tokio::test]
    async fn refusals_that_name_no_wait_are_polled_at_growing_intervals() {
        let unavailable = {
            let reply = ServerToAgent {
                error_response: Some(hivevm_opamp::proto::ServerErrorResponse {
                    r#type: hivevm_opamp::proto::ServerErrorResponseType::Unavailable as i32,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .encode_to_vec();
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/x-protobuf\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                reply.len()
            );
            let mut bytes = head.into_bytes();
            bytes.extend(reply);
            Box::leak(
                String::from_utf8_lossy(&bytes)
                    .into_owned()
                    .into_boxed_str(),
            )
        };
        for (what, response) in [
            ("Unavailable without a wait", &*unavailable),
            (
                "503 with Retry-After: 0",
                "HTTP/1.1 503 Service Unavailable\r\nretry-after: 0\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            ),
        ] {
            let polls = polls_in_two_and_a_half_seconds(response).await;
            assert!((1..=3).contains(&polls), "{what}: {polls} polls in 2.5 s");
        }
    }

    /// Throttling on plain HTTP: a `503` with `Retry-After` is honoured as the Server asked, and
    /// reported as a throttle rather than as a lost exchange — nothing was processed, so nothing
    /// about the Agent's state needs rebuilding.
    #[tokio::test]
    async fn a_throttling_response_is_honoured_for_the_interval_it_names() {
        install_ring_provider();
        let (addr, _) = stub(
            "HTTP/1.1 503 Service Unavailable\r\nretry-after: 2\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        )
        .await;

        let err = exchange(
            &reqwest::Client::new(),
            &format!("http://{addr}/v1/opamp"),
            AgentToServer::default(),
            8192,
        )
        .await
        .expect_err("a throttled exchange does not produce a reply");
        match err {
            Exchange::Throttled { after, status } => {
                assert_eq!(status, reqwest::StatusCode::SERVICE_UNAVAILABLE);
                assert_eq!(after, Duration::from_secs(2));
            }
            other => panic!("expected a throttle, got {other}"),
        }
    }

    /// And `429` without a `Retry-After` falls back to the Baseline's *"minimum recommended retry
    /// interval"* rather than polling straight on.
    #[tokio::test]
    async fn throttling_without_a_hint_waits_the_recommended_minimum() {
        install_ring_provider();
        let (addr, _) = stub(
            "HTTP/1.1 429 Too Many Requests\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        )
        .await;

        let err = exchange(
            &reqwest::Client::new(),
            &format!("http://{addr}/v1/opamp"),
            AgentToServer::default(),
            8192,
        )
        .await
        .expect_err("a throttled exchange does not produce a reply");
        match err {
            Exchange::Throttled { after, .. } => assert_eq!(after, MIN_RETRY_INTERVAL),
            other => panic!("expected a throttle, got {other}"),
        }
    }

    /// The Baseline on the Server's receive limit: *"the Server MUST respond with HTTP 413 …, after
    /// which the Client MUST NOT retry the same request."* Reported as a refusal, which is what
    /// keeps the poll loop from arming a full snapshot — that would make the retry *larger* than the
    /// report just refused.
    #[tokio::test]
    async fn an_oversized_report_is_refused_rather_than_treated_as_a_lost_exchange() {
        install_ring_provider();
        let (addr, _) = stub(
            "HTTP/1.1 413 Content Too Large\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        )
        .await;

        let err = exchange(
            &reqwest::Client::new(),
            &format!("http://{addr}/v1/opamp"),
            AgentToServer::default(),
            8192,
        )
        .await
        .expect_err("413 is not a reply");
        assert!(
            matches!(err, Exchange::Refused(_)),
            "413 must not arm a full snapshot, got {err}"
        );
    }

    /// And the receive side: a response body past the limit is discarded rather than decoded,
    /// with the limit applied as the body arrives instead of after it is buffered whole.
    #[tokio::test]
    async fn an_oversized_response_is_discarded() {
        install_ring_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        // A minimal HTTP server: one response, 4 KiB of body, no protobuf in sight — the limit
        // decides before anything is decoded.
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut scratch = [0u8; 1024];
                let _ = stream.read(&mut scratch).await;
                let body = vec![0u8; 4096];
                // `connection: close` keeps each exchange on a fresh connection: this stub serves
                // one request per connection, so a pooled keep-alive would fail the next one.
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/x-protobuf\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.flush().await;
            }
        });

        let url = format!("http://{addr}/v1/opamp");
        let client = reqwest::Client::new();
        let err = exchange(&client, &url, AgentToServer::default(), 1024)
            .await
            .expect_err("the response exceeds the limit");
        assert!(err.to_string().contains("exceeds"), "{err}");

        // The same exchange with room for the body gets past the limit check and fails only on
        // the payload not being a message — proof the limit, not the transport, refused it above.
        let err = exchange(&client, &url, AgentToServer::default(), 8192)
            .await
            .expect_err("the body is not a valid message");
        assert!(err.to_string().contains("undecodable"), "{err}");
    }

    /// A response whose `Content-Length` states more than the limit is refused before its body
    /// arrives, and one without a length at the first chunk past the limit, though the server
    /// holds the connection open in both: the same words as a body read whole past the limit.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[tokio::test]
    async fn a_response_past_the_limit_is_refused_without_waiting_for_its_end() {
        install_ring_provider();
        for head in [
            "HTTP/1.1 200 OK\r\ncontent-length: 4096\r\n\r\n",
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n400\r\n",
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut scratch = [0u8; 1024];
                let _ = stream.read(&mut scratch).await;
                let _ = stream.write_all(head.as_bytes()).await;
                if head.contains("chunked") {
                    // Two chunks of 1 KiB each: the second takes the body past the limit.
                    let _ = stream.write_all(&[0u8; 1024]).await;
                    let _ = stream.write_all(b"\r\n400\r\n").await;
                    let _ = stream.write_all(&[0u8; 1024]).await;
                    let _ = stream.write_all(b"\r\n").await;
                }
                let _ = stream.flush().await;
                // Held open: a read that waited for the body's end would never return.
                let _ = stream.read(&mut scratch).await;
            });
            let url = format!("http://{addr}/v1/opamp");
            let err = tokio::time::timeout(
                // timed: a deadline only a defect reaches, since the body never ends.
                Duration::from_secs(10),
                exchange(
                    &reqwest::Client::new(),
                    &url,
                    AgentToServer::default(),
                    1500,
                ),
            )
            .await
            .expect("refused without the body's end")
            .expect_err("the response exceeds the limit");
            assert_eq!(
                err.to_string(),
                "discarding the response: it exceeds the 1500-byte message size limit",
                "{head:?}"
            );
        }
    }
}
