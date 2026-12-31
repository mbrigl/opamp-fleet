//! Server-offered packages (PKG-signed-packages-and-delivery): resolving a download URL,
//! downloading the artifact from this Client's own Server origin over TLS 1.3
//! (PKG-signed-packages-and-delivery), and **verifying it before it is applied** — the content hash
//! and the Ed25519 signature, both always. What protects an installed binary is verification; what
//! the origin rule protects is what a download exposes — the offered headers and this Client's
//! certificate — and that a host never reaches past its Server for software.

pub mod floors;
pub mod install;
pub mod update;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hivevm_opamp::proto::PackageDownloadDetails;
use sha2::{Digest, Sha256};
use tracing::{info, Instrument as _};

use crate::config::ClientConfig;
use crate::supervisor::agent::PackageDownload;

/// Resolves an offered `download_url` to an absolute URL. An absolute `http(s)://` URL is used as
/// given — and then held to [`ServerOrigin::permit`]; a path (the Server's zero-config default) is
/// resolved against the Client's own OpAMP endpoint host, `ws(s)://` mapped to `http(s)://`.
pub fn resolve_url(download_url: &str, endpoint: &str) -> Result<String, String> {
    if download_url.starts_with("http://") || download_url.starts_with("https://") {
        return Ok(download_url.to_string());
    }
    let (scheme, rest) = endpoint
        .split_once("://")
        .ok_or_else(|| format!("cannot resolve {download_url} against endpoint {endpoint}"))?;
    let http_scheme = match scheme {
        "ws" | "http" => "http",
        "wss" | "https" => "https",
        other => return Err(format!("unexpected endpoint scheme {other}")),
    };
    let host_port = rest.split(['/', '?']).next().unwrap_or("");
    let path = if download_url.starts_with('/') {
        download_url.to_string()
    } else {
        format!("/{download_url}")
    };
    Ok(format!("{http_scheme}://{host_port}{path}"))
}

/// Refuses an offered package name that is not a safe file-name token, before it is ever joined
/// into the staging path. The Server validates a package name to letters, digits, `.`, `_`, `+`,
/// and `-` (`validate_identity_token`) before it stores one, so a name outside that set is not a
/// package the Server would legitimately offer — it is a malicious or non-conforming peer steering
/// the staged file out of this Agent's own directory: a `/`, a `\`, or a lone `..` in the name
/// would make `staging_dir.join(format!("{name}.staged"))` land somewhere else, with bytes the
/// offering peer controls and *before* verification. Refused rather than sanitized: rewriting a bad
/// name could collide two distinct packages onto one staged file, and a name this shape is a signal
/// something is wrong, not a typo to paper over.
fn ensure_safe_package_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 {
        return Err(format!(
            "the package name must be 1–64 characters, not {name:?}"
        ));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
    {
        return Err(format!(
            "the package name {name:?} may hold only letters, digits, '.', '_', '+', and '-'"
        ));
    }
    Ok(())
}

/// Downloads the artifact to a file and verifies it (PKG-signed-packages-and-delivery). Returns the
/// path of the verified artifact, ready for the Supervisor to swap over the Managed Process's
/// binary.
///
/// The artifact is a program — tens or hundreds of megabytes — so it is streamed to `staging_dir`
/// and hashed as it arrives, never assembled in memory or read back: the signature covers the
/// Agent type, the version and that hash, not the bytes themselves. `staging_dir` is the
/// receiving Agent's own (CLT-plugins-act-through-the-core), so the install that follows is a
/// rename inside one filesystem.
/// Verifies: PKG-signed-packages-and-delivery
pub async fn download_and_verify(
    package: &PackageDownload,
    config: &ClientConfig,
    staging_dir: &Path,
    progress: &Progress,
) -> Result<PathBuf, String> {
    download_and_verify_patiently(package, config, staging_dir, progress, Patience::default()).await
}

/// How long a download waits when its own Server origin answers `429` or `503` with
/// `Retry-After` (PKG-signed-packages-and-delivery §47): each wait the `Retry-After`, capped, and
/// the waits of one download together bounded.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// The longest single wait, whatever `Retry-After` asks.
    pub per_wait: std::time::Duration,
    /// The most the asking of one download adds up to: its waits, and each request until the
    /// first byte of its answer (PKG-resume-bound-counts-waits §7).
    pub total: std::time::Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Patience {
            per_wait: std::time::Duration::from_secs(60),
            total: std::time::Duration::from_secs(30 * 60),
        }
    }
}

/// [`download_and_verify`] with the waits on `Retry-After` stated — what a test drives short.
///
/// # Errors
/// As [`download_and_verify`].
pub async fn download_and_verify_patiently(
    package: &PackageDownload,
    config: &ClientConfig,
    staging_dir: &Path,
    progress: &Progress,
    patience: Patience,
) -> Result<PathBuf, String> {
    // First, before any URL is resolved or a byte is written: the staged path is built from this
    // name, and a name that could escape the staging directory is refused outright.
    let refusals = Refusals::new(&config.state_dir, &agent_of(config, staging_dir));
    ensure_safe_package_name(&package.name).map_err(|e| refusals.refuse(package, "name", e))?;
    // Refused before a byte is fetched: no key, or no signature to check with it
    // (PKG-signed-packages-and-delivery).
    let key = signature_policy(&package.signature, config.package_key())
        .map_err(|e| refusals.refuse(package, "signature", e))?;
    // With both keys, an offer that is not a pair is refused before a byte too: an Ed25519
    // signature alone is what a stripped pair looks like (SEC-post-quantum-hybrid §23).
    let ml_dsa_key = pair_policy(&package.signature, config.package_key_ml_dsa())
        .map_err(|e| refusals.refuse(package, "signature", e))?;
    let url = resolve_url(&package.download_url, &config.endpoint)?;
    let origin = ServerOrigin::new(config)?;
    // Every request goes to this Client's own Server origin (PKG-signed-packages-and-delivery),
    // which is where its certificate belongs: the download route sits behind the Agent plane's
    // handshake.
    let identified = download_client(
        crate::connection::tls::client_tls(config)?,
        config.http_proxy(),
    )?;
    // A count, never a key and never a value — and the source without whatever authorises reaching
    // it. This line goes to the log file, and through the bridge to the destination the Server
    // named (CLT-client-measures), which is the same reason the span below carries the redacted
    // form: a pre-signed URL puts its signature in the query, and a log line is a poor place to
    // keep one.
    let source = source_of(&url);
    info!(package = %package.name, url = %source, headers = package.headers.len(), "downloading package");
    let download = tracing::info_span!("download", source = %source);
    let path = staging_dir.join(format!("{}.staged", package.name));
    // Stream to disk: peak memory is one chunk, whatever the artifact weighs. A broken body resumes
    // by range within this attempt (PKG-resume-bound-counts-waits §1). A failure leaves
    // no half-written file behind for the next attempt to trip over.
    let mut staging = Staging {
        dir: staging_dir,
        progress,
        max_bytes: config.max_artifact_size_bytes,
        received: 0,
        prepared: false,
    };
    let fetched = Resuming {
        origin: &origin,
        client: &identified,
        url: &url,
        headers: &package.headers,
        patience,
    }
    .fetch(&path, &mut staging)
    .instrument(download.clone())
    .await;
    // The hash is of the whole staging file, resumed bytes included
    // (PKG-resume-bound-counts-waits §3).
    let staged = match fetched {
        Ok(()) => hash_file(&path).await,
        Err(e) => Err(e),
    };
    let staged = match staged {
        Ok(staged) => staged,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
    };
    // The bytes are in; what remains is deciding whether they are the right ones. Its own phase of
    // the trace (CLT-client-measures), because the hash and the signature are what a package's
    // security rests on and "it failed to install" must be able to say which of the two.
    drop(download);
    let verify = tracing::info_span!("verify", bytes = staged.len).entered();
    if let Err(e) = verify_staged_with(&refusals, &staged, package, key, ml_dsa_key) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    drop(verify);
    info!(package = %package.name, version = %package.version, bytes = staged.len, "package verified");
    Ok(path)
}

/// How many redirects an artifact download will follow.
const MAX_REDIRECTS: usize = 5;

/// A download client over `tls`: TLS 1.3, no redirect of its own — every hop is checked here
/// (`send_download`) — and per-operation timeouts rather than one for the whole transfer, since a
/// large artifact over a modest link legitimately takes minutes. It goes through `proxy` where the
/// proxy's decision carries a URL, and the `CONNECT` falls within the bound on connecting
/// (CLT-proxy-tunnel-in-fleet-transport §2, §6).
pub(crate) fn download_client(
    tls: hivevm_tls::client::ClientTls,
    proxy: Option<&hivevm_transport::proxy::Proxy>,
) -> Result<reqwest::Client, String> {
    hivevm_transport::client::https::client(
        &tls,
        hivevm_tls::client::Timeouts::PerOperation {
            connect: std::time::Duration::from_secs(30),
            read: std::time::Duration::from_secs(60),
        },
        proxy,
    )
    .map_err(|e| format!("the download client: {}", crate::error::with_causes(&e)))
}

/// Where a download may go (PKG-signed-packages-and-delivery §51): this Client's own Server origin
/// — the scheme, host and port of its OpAMP endpoint, `wss` mapped to `https` (and `ws` to `http`,
/// which the endpoint may only be on the loopback) — and nowhere else. Every URL is held to the
/// transport rule first.
pub struct ServerOrigin {
    server: reqwest::Url,
}

impl ServerOrigin {
    /// # Errors
    /// Returns an error when the endpoint cannot be parsed.
    pub fn new(config: &ClientConfig) -> Result<Self, String> {
        let server = resolve_url("/", &config.endpoint)?;
        let server =
            reqwest::Url::parse(&server).map_err(|e| format!("cannot parse {server}: {e}"))?;
        Ok(ServerOrigin { server })
    }

    fn is_server(&self, url: &reqwest::Url) -> bool {
        same_origin(&self.server, url)
    }

    /// Whether a download may go to `url`, and why not when it may not: the message names the
    /// origin it pointed at, and is what the Client reports `InstallFailed` with.
    fn permit(&self, url: &reqwest::Url) -> Result<(), String> {
        hivevm_transport::loopback::check_url(url.as_str())
            .map_err(|e| format!("refusing {}: {e}", source_of(url.as_str())))?;
        if self.is_server(url) {
            return Ok(());
        }
        Err(format!(
            "refusing a download from {}: a package is fetched only from this Client's own \
             Server origin, {} (PKG-signed-packages-and-delivery)",
            origin_label(url),
            origin_label(&self.server)
        ))
    }
}

/// The scheme, host and port of a URL, for a message.
fn origin_label(url: &reqwest::Url) -> String {
    url.origin().ascii_serialization()
}

/// Sends the download request, walking every redirect by hand. A `range` asks for the bytes from
/// that offset on, as `Range: bytes=<offset>-` (PKG-resume-bound-counts-waits §1).
///
/// Each hop is checked against [`ServerOrigin`] before it is requested, so nothing — not the offer,
/// not a redirect — takes the download to another host or onto plaintext, and nothing is fetched
/// from a refused one. Every hop is therefore the Server's own origin, the one the offered headers
/// and this Client's certificate (the `client`) are for.
pub(crate) async fn send_download(
    origin: &ServerOrigin,
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    range: Option<u64>,
) -> Result<reqwest::Response, Unsent> {
    let mut current = reqwest::Url::parse(url)
        .map_err(|e| Unsent::Refused(format!("cannot parse {}: {e}", source_of(url))))?;
    for _ in 0..=MAX_REDIRECTS {
        origin.permit(&current).map_err(Unsent::Refused)?;
        let mut request =
            with_headers(client.get(current.clone()), headers).map_err(Unsent::Refused)?;
        if let Some(offset) = range {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let response = request.send().await.map_err(|e| {
            Unsent::Unreached(format!(
                "cannot download {}: {e}",
                source_of(current.as_str())
            ))
        })?;
        let Some(location) = redirect_target(&response) else {
            return Ok(response);
        };
        current = current.join(&location).map_err(|e| {
            Unsent::Refused(format!(
                "{} redirected to an unusable location: {e}",
                source_of(current.as_str())
            ))
        })?;
    }
    Err(Unsent::Refused(format!(
        "{} redirected more than {MAX_REDIRECTS} times",
        source_of(url)
    )))
}

/// Why a download request brought no answer to read. Only an [`Unsent::Unreached`] request is the
/// broken link a resume retries; a refusal ends the attempt with its own reason
/// (PKG-resume-bound-counts-waits §2).
#[derive(Debug)]
pub(crate) enum Unsent {
    /// The request did not reach the origin, or its connection failed.
    Unreached(String),
    /// The request was refused before it was sent, or its answer ends the download: a redirect
    /// off the Server's origin or past [`MAX_REDIRECTS`], or a wait past the bound.
    Refused(String),
}

impl From<Unsent> for String {
    fn from(unsent: Unsent) -> Self {
        match unsent {
            Unsent::Unreached(e) | Unsent::Refused(e) => e,
        }
    }
}

/// [`send_download`], waiting out a `429` or `503` with `Retry-After` in seconds from the Server's
/// own origin — a Gateway behind one, whose cache is still fetching, or the Server's rate limit —
/// within `patience` (PKG-signed-packages-and-delivery §47). Anything else is returned as it came,
/// for the caller to fail on. What the tests of the waits drive; a download sends through
/// [`send_waiting`].
#[cfg(test)]
pub(crate) async fn send_patiently(
    origin: &ServerOrigin,
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    patience: Patience,
) -> Result<reqwest::Response, String> {
    let slot = || std::future::ready(Ok::<(), String>(()));
    send_waiting(
        origin,
        client,
        url,
        headers,
        &mut Waits::new(patience),
        None,
        slot,
    )
    .await
    .map(|(response, ())| response)
    .map_err(String::from)
}

/// [`send_patiently`] within the bound `waits` keeps for the whole download, its resumes included,
/// asking for the bytes from `range` on where one is given. Each request takes a `slot` first and
/// returns it with the answer; a wait on `Retry-After` gives it back until the next request.
async fn send_waiting<S, F>(
    origin: &ServerOrigin,
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    waits: &mut Waits,
    range: Option<u64>,
    slot: impl Fn() -> F,
) -> Result<(reqwest::Response, S), Unsent>
where
    F: std::future::Future<Output = Result<S, String>>,
{
    loop {
        let held = slot().await.map_err(Unsent::Refused)?;
        // A request counts until the first byte of its answer; the wait for the slot does not
        // (PKG-resume-bound-counts-waits §7).
        let sent = tokio::time::Instant::now();
        let response = send_download(origin, client, url, headers, range).await;
        waits.spent += sent.elapsed();
        let response = response?;
        match waits.asked(url, &response).map_err(Unsent::Refused)? {
            Some(wait) => {
                drop(held);
                tokio::time::sleep(wait).await;
            }
            None => return Ok((response, held)),
        }
    }
}

/// The waits of one download on `Retry-After` (PKG-signed-packages-and-delivery §47): each one at
/// least a second and at most [`Patience::per_wait`]. None is begun that would bring the asking of
/// the download past its bound. The asking is the waits and the requests until the first byte of
/// each answer, and not the receipt of a body (PKG-resume-bound-counts-waits §7).
pub(crate) struct Waits {
    /// The asking so far.
    spent: std::time::Duration,
    per_wait: std::time::Duration,
    total: std::time::Duration,
}

impl Waits {
    pub(crate) fn new(patience: Patience) -> Self {
        Waits {
            spent: std::time::Duration::ZERO,
            per_wait: patience.per_wait,
            total: patience.total,
        }
    }

    /// Counts `wait` against the bound, unless it would pass it.
    fn begin(&mut self, wait: std::time::Duration) -> bool {
        if self.spent + wait > self.total {
            return false;
        }
        self.spent += wait;
        true
    }

    /// How long `response` — from the Server's own origin, the only one [`send_download`] reaches
    /// — asks the download to wait before it asks again: `None` when it is not a `429` or `503`
    /// with `Retry-After` in seconds, which the caller takes as it is.
    ///
    /// # Errors
    /// Returns the failure once a wait would bring the asking past the bound.
    pub(crate) fn asked(
        &mut self,
        url: &str,
        response: &reqwest::Response,
    ) -> Result<Option<std::time::Duration>, String> {
        let status = response.status();
        let busy = status == reqwest::StatusCode::TOO_MANY_REQUESTS
            || status == reqwest::StatusCode::SERVICE_UNAVAILABLE;
        if !busy {
            return Ok(None);
        }
        let Some(after) = hivevm_transport::response::retry_after(response.headers()) else {
            return Ok(None);
        };
        let wait = after
            .max(std::time::Duration::from_secs(1))
            .min(self.per_wait);
        if !self.begin(wait) {
            return Err(format!(
                "{} answered {status} for longer than this Client waits ({} s)",
                source_of(url),
                self.total.as_secs()
            ));
        }
        info!(url = %source_of(url), %status, wait_secs = wait.as_secs_f64(), "the download is asked to wait");
        Ok(Some(wait))
    }

    /// The wait before a broken download resumes: the next step of a reconnect's backoff, at most
    /// [`Patience::per_wait`], and none begun that would bring the asking past the bound
    /// (PKG-resume-bound-counts-waits §1 and §7).
    ///
    /// # Errors
    /// Returns the failure once the wait would bring the asking past the bound.
    pub(crate) fn resume_wait(
        &mut self,
        url: &str,
        backoff: &mut hivevm_transport::client::Backoff,
    ) -> Result<std::time::Duration, String> {
        let wait = backoff.advance().min(self.per_wait);
        if !self.begin(wait) {
            return Err(format!(
                "{} broke off for longer than this Client waits ({} s)",
                source_of(url),
                self.total.as_secs()
            ));
        }
        Ok(wait)
    }
}

/// Attaches the offered headers to a request.
///
/// A header that is not a valid header fails the download loudly rather than being skipped: a
/// silently dropped credential comes back as an opaque `401` that nothing explains. The message
/// names the **key only** — it travels to the Server as `PackageStatuses.error_message` and into
/// the log file, and the value is the secret.
fn with_headers(
    mut request: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> Result<reqwest::RequestBuilder, String> {
    for (key, value) in headers {
        let name = reqwest::header::HeaderName::from_bytes(key.as_bytes()).map_err(|_| {
            format!("the offered download header {key:?} is not a valid header name")
        })?;
        let mut value = reqwest::header::HeaderValue::from_str(value).map_err(|_| {
            format!(
                "the offered download header {key:?} carries a value that is not a valid header"
            )
        })?;
        // As the OpAMP transport marks its own credential
        // (`hivevm_opamp_connect::client::connection`).
        value.set_sensitive(true);
        request = request.header(name, value);
    }
    Ok(request)
}

/// Where an artifact is being fetched from, without whatever authorises the fetch.
///
/// The span this labels leaves the host for a destination the *Server* named
/// (CLT-client-measures §37), and a download URL is one of the few strings here that can carry a
/// credential in plain sight: a pre-signed URL puts its signature in the query. The scheme, host
/// and path answer the question a trace is read for — *which artifact was fetched* — and the query
/// answers none of it.
///
/// A URL that will not parse is reported as nothing rather than as itself: the one case where the
/// query cannot be found is the case where it must not be assumed absent.
pub(crate) fn source_of(url: &str) -> String {
    let Ok(mut parsed) = reqwest::Url::parse(url) else {
        return "an unparseable url".to_string();
    };
    parsed.set_query(None);
    parsed.set_fragment(None);
    // A username or password in the URL itself is the other place a credential hides.
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.to_string()
}

/// Whether two URLs share an origin: same scheme, host, and port.
fn same_origin(a: &reqwest::Url, b: &reqwest::Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// The `Location` of a redirect response, or `None` when the response is the artifact itself.
fn redirect_target(response: &reqwest::Response) -> Option<String> {
    if !response.status().is_redirection() {
        return None;
    }
    response
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()
        .map(str::to_string)
}

/// What streaming the download to disk produced: its size and its content hash.
pub(crate) struct Staged {
    pub(crate) len: u64,
    pub(crate) content_hash: Vec<u8>,
}

/// How far an artifact download has got, shared with whoever reports it.
///
/// The download is a plain `await` inside the transport loop; this is how that loop learns the
/// progress of the future it is polling without the download having to know anything about
/// reporting. Cheap enough to update per chunk.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes written so far.
    downloaded: AtomicU64,
    /// The artifact's total size, from `Content-Length`; `0` when the Server did not say.
    total: AtomicU64,
}

impl Progress {
    /// The bytes received so far (CLT-client-measures §20).
    #[must_use]
    pub fn downloaded(&self) -> u64 {
        self.downloaded.load(Ordering::Relaxed)
    }

    /// The Baseline's `PackageDownloadDetails` as of now: how far along, and how fast since
    /// `started`. Percent stays `0` while the total is unknown — a made-up percentage would be
    /// worse than none.
    pub fn details(&self, started: std::time::Instant) -> PackageDownloadDetails {
        let downloaded = self.downloaded.load(Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        let seconds = started.elapsed().as_secs_f64();
        PackageDownloadDetails {
            download_percent: if total > 0 {
                ((downloaded as f64 / total as f64) * 100.0).min(100.0)
            } else {
                0.0
            },
            download_bytes_per_second: if seconds > 0.0 {
                downloaded as f64 / seconds
            } else {
                0.0
            },
        }
    }
}

/// The message for a download that has reached `max_bytes`, or `None` while it is within the
/// ceiling. `max_bytes == 0` is never passed — the loader refuses it (a bound, not a switch).
fn over_cap(len: u64, max_bytes: u64) -> Option<String> {
    (len > max_bytes).then(|| {
        format!("the artifact exceeds the {max_bytes}-byte limit (max_artifact_size_bytes)")
    })
}

/// How many times one download attempt resumes a broken body
/// (PKG-resume-bound-counts-waits §1).
pub(crate) const MAX_RESUMES: u32 = 5;

/// What the answer to a resume request lets the download do with the bytes it holds
/// (PKG-resume-bound-counts-waits §2).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Resumed {
    /// A `206` that continues the file: append its body. Carries the artifact's size.
    Append(u64),
    /// A `200`: truncate the file and take the whole body.
    Restart,
}

/// Reads the answer to `Range: bytes=<held>-`. Only a `206` whose `Content-Range` starts at `held`
/// and ends at the artifact's size continues the file; a `200` restarts it; anything else fails
/// the attempt (PKG-resume-bound-counts-waits §2). `size` is the artifact's size where
/// an earlier answer named it.
///
/// # Errors
/// Returns the failure for any other answer.
pub(crate) fn resumed(
    status: reqwest::StatusCode,
    content_range: Option<&reqwest::header::HeaderValue>,
    held: u64,
    size: Option<u64>,
) -> Result<Resumed, String> {
    if status == reqwest::StatusCode::OK {
        return Ok(Resumed::Restart);
    }
    if status != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(format!("a resumed download was answered {status}"));
    }
    let range = content_range.and_then(|value| value.to_str().ok());
    match range.and_then(content_range_of) {
        Some((start, end, total))
            if start == held && end + 1 == total && size.is_none_or(|size| size == total) =>
        {
            Ok(Resumed::Append(total))
        }
        _ => Err(format!(
            "a resumed download was answered 206 with a Content-Range that does not continue \
             the {held} bytes held: {}",
            range.unwrap_or("none")
        )),
    }
}

/// `bytes <start>-<end>/<total>`, digits only, `start <= end < total`; `None` for anything else.
fn content_range_of(value: &str) -> Option<(u64, u64, u64)> {
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let number = |text: &str| {
        (!text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<u64>().ok())
            .flatten()
    };
    let (start, end, total) = (number(start)?, number(end)?, number(total)?);
    (start <= end && end < total).then_some((start, end, total))
}

/// The pace each answer's body keeps up after its grace, or it is cut: the one pair the Client's
/// download and the Gateway's fetch both read (PKG-signed-packages-and-delivery §41,
/// PKG-resume-bound-counts-waits §8).
const PACE_FLOOR_BYTES_PER_SEC: u64 = 64 * 1024;
const PACE_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether a body that has brought `bytes` in `elapsed` has fallen below the pace floor: after
/// the grace, at least 64 KiB for every second past it (PKG-signed-packages-and-delivery §41).
pub(crate) fn below_pace(bytes: u64, elapsed: std::time::Duration) -> bool {
    let Some(past) = elapsed.checked_sub(PACE_GRACE) else {
        return false;
    };
    u128::from(bytes) < past.as_millis() * u128::from(PACE_FLOOR_BYTES_PER_SEC) / 1000
}

/// What a download does with its answers besides resuming: the part the Client and the Gateway
/// each do their own way. [`Resuming::fetch`] runs it, and alone decides when a broken body
/// resumes and what an answer does to the file (PKG-resume-bound-counts-waits §1, §2
/// and §6).
pub(crate) trait Receiver {
    /// What the download fails with.
    type Error;
    /// What a request holds while it is sent and its body read. It is given back while a
    /// `Retry-After` is waited out, and before a resume waits.
    type Slot;

    /// Takes the slot for the next request.
    fn slot(&self) -> impl std::future::Future<Output = Result<Self::Slot, String>> + Send;

    /// The failure for a first answer that is not a success.
    fn refused(&self, url: &str, status: reqwest::StatusCode) -> Self::Error;

    /// The failure for what the loop itself ends the download with: an origin it cannot reach, an
    /// answer to a resume it refuses, a file it cannot write, a pace or a bound it keeps.
    fn failed(&self, why: String) -> Self::Error;

    /// Takes an answer whose body is to be written: `size` is the artifact's size where an answer
    /// named it. Runs before the staging file is created or appended to.
    fn answered(
        &mut self,
        size: Option<u64>,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// Takes `len` bytes of a body before they are written, with what the staging file will then
    /// hold.
    ///
    /// # Errors
    /// Returns the failure that ends the download here.
    fn received(&mut self, len: u64, held: u64) -> Result<(), Self::Error>;
}

/// One download attempt from the Client's own Server origin, resumed by range while its body
/// breaks (PKG-resume-bound-counts-waits §1 and §2). The Client's download and the
/// Gateway's fetch both run it, each with its own [`Receiver`].
pub(crate) struct Resuming<'a> {
    pub(crate) origin: &'a ServerOrigin,
    pub(crate) client: &'a reqwest::Client,
    pub(crate) url: &'a str,
    pub(crate) headers: &'a [(String, String)],
    /// The bound of PKG-signed-packages-and-delivery §47, which the resumes count against.
    pub(crate) patience: Patience,
}

impl Resuming<'_> {
    /// Fetches the artifact into `path` and returns once the whole body is in. The caller deletes
    /// `path` on a failure.
    pub(crate) async fn fetch<R: Receiver>(
        &self,
        path: &Path,
        receiver: &mut R,
    ) -> Result<(), R::Error> {
        use tokio::io::AsyncWriteExt as _;

        let mut waits = Waits::new(self.patience);
        let mut backoff = hivevm_transport::client::Backoff::new();
        let mut resumes = 0u32;
        // The bytes in the staging file, and the artifact's size once an answer named it.
        let (mut held, mut size) = (0u64, None::<u64>);
        let mut file: Option<tokio::fs::File> = None;
        loop {
            let range = (held > 0).then_some(held);
            let sent = send_waiting(
                self.origin,
                self.client,
                self.url,
                self.headers,
                &mut waits,
                range,
                || receiver.slot(),
            )
            .await;
            let broken = match sent {
                // A resume request that cannot reach the origin is the same broken link; a
                // refusal ends the attempt (PKG-resume-bound-counts-waits §2).
                Err(Unsent::Unreached(e)) if resumes > 0 => e,
                Err(e) => return Err(receiver.failed(String::from(e))),
                Ok((mut response, _slot)) => {
                    let append = match range {
                        None if response.status().is_success() => false,
                        None => return Err(receiver.refused(self.url, response.status())),
                        Some(held) => match resumed(
                            response.status(),
                            response.headers().get(reqwest::header::CONTENT_RANGE),
                            held,
                            size,
                        )
                        .map_err(|e| receiver.failed(e))?
                        {
                            Resumed::Append(total) => {
                                size = Some(total);
                                true
                            }
                            Resumed::Restart => false,
                        },
                    };
                    if !append {
                        held = 0;
                        size = response.content_length();
                    }
                    receiver.answered(size).await?;
                    let target = match file.take() {
                        Some(open) if append => open,
                        _ => tokio::fs::File::create(path).await.map_err(|e| {
                            receiver.failed(format!("cannot create {}: {e}", path.display()))
                        })?,
                    };
                    let target = file.insert(target);
                    // The pace floor, per answer: a body that trickles cannot hold the download
                    // for ever; the read timeout cuts a silent one. A cut for the pace fails the
                    // attempt and earns no resume (PKG-resume-bound-counts-waits §8).
                    let started = tokio::time::Instant::now();
                    let mut paced = 0u64;
                    loop {
                        let chunk = match response.chunk().await {
                            Ok(Some(chunk)) => chunk,
                            Ok(None) if size.is_some_and(|size| held < size) => {
                                break format!(
                                    "the download ended after {held} of {} bytes",
                                    size.unwrap_or(0)
                                );
                            }
                            Ok(None) => {
                                target.flush().await.map_err(|e| {
                                    receiver.failed(format!("cannot write {}: {e}", path.display()))
                                })?;
                                return Ok(());
                            }
                            Err(e) => break format!("cannot read the download: {e}"),
                        };
                        held += chunk.len() as u64;
                        paced += chunk.len() as u64;
                        receiver.received(chunk.len() as u64, held)?;
                        if below_pace(paced, started.elapsed()) {
                            return Err(receiver.failed(format!(
                                "{} sent the download slower than {} KiB/s after its first \
                                 minute",
                                source_of(self.url),
                                PACE_FLOOR_BYTES_PER_SEC / 1024
                            )));
                        }
                        target.write_all(&chunk).await.map_err(|e| {
                            receiver.failed(format!("cannot write {}: {e}", path.display()))
                        })?;
                    }
                }
            };
            if resumes == MAX_RESUMES {
                return Err(receiver.failed(format!("{broken}, after {MAX_RESUMES} resumes")));
            }
            resumes += 1;
            if let Some(open) = file.as_mut() {
                open.flush().await.map_err(|e| {
                    receiver.failed(format!("cannot write {}: {e}", path.display()))
                })?;
            }
            let wait = waits
                .resume_wait(self.url, &mut backoff)
                .map_err(|e| receiver.failed(e))?;
            info!(
                url = %source_of(self.url), error = %broken, held, resume = resumes,
                wait_secs = wait.as_secs_f64(), "the download broke and resumes"
            );
            tokio::time::sleep(wait).await;
        }
    }
}

/// The Client's side of a download: the staging directory, made on the first answer, the
/// progress it reports, and the ceiling on the artifact's size.
struct Staging<'a> {
    dir: &'a Path,
    progress: &'a Progress,
    max_bytes: u64,
    /// What this attempt received in all (CLT-client-measures §20).
    received: u64,
    prepared: bool,
}

impl Receiver for Staging<'_> {
    type Error = String;
    type Slot = ();

    async fn slot(&self) -> Result<(), String> {
        Ok(())
    }

    fn refused(&self, url: &str, status: reqwest::StatusCode) -> String {
        format!("{url} answered {status}")
    }

    fn failed(&self, why: String) -> String {
        why
    }

    async fn answered(&mut self, size: Option<u64>) -> Result<(), String> {
        // What the Server advertises, so a percentage is possible at all, and a body that says up
        // front it is too large is refused before a byte is written.
        self.progress
            .total
            .store(size.unwrap_or(0), Ordering::Relaxed);
        if let Some(e) = over_cap(size.unwrap_or(0), self.max_bytes) {
            return Err(e);
        }
        if !self.prepared {
            prepare_staging(self.dir)?;
            self.prepared = true;
        }
        Ok(())
    }

    fn received(&mut self, len: u64, held: u64) -> Result<(), String> {
        self.received += len;
        // Received, whether or not it is kept (CLT-client-measures §20).
        self.progress
            .downloaded
            .store(self.received, Ordering::Relaxed);
        // Stop the moment the body crosses the ceiling — a chunked response carries no
        // Content-Length, so this running check is what bounds it.
        match over_cap(held, self.max_bytes) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Creates the staging directory, owner-only.
///
/// The artifact is verified here and then re-opened by the installer (`install::write_program`,
/// the Supervisor's swap). If another local user could write into this directory they could swap
/// the file in that window and defeat the hash and signature check it already passed (TOCTOU).
/// Owner-only closes it — the predictable `<name>.staged` filename is then harmless, since no other
/// user can reach the directory to race it.
fn prepare_staging(staging_dir: &Path) -> Result<(), String> {
    hivevm_nofollow::create_private_dir(staging_dir, hivevm_nofollow::Existing::Narrow)
        .map_err(|e| private_dir_error(staging_dir, e))
}

/// Why the owner-only directory `dir` could not be made, as the Client prints it: a parent that
/// cannot be created is reported as `dir`, and the system's error follows the message.
pub(crate) fn private_dir_error(dir: &Path, error: hivevm_nofollow::PrivateDirError) -> String {
    match error {
        hivevm_nofollow::PrivateDirError::Create { error, .. } => {
            format!("cannot create {}: {error}", dir.display())
        }
        other => crate::error::with_causes(&other),
    }
}

/// The size and the SHA-256 of the whole file at `path`, read off the async workers
/// (PKG-resume-bound-counts-waits §3).
///
/// # Errors
/// Returns an error when the file cannot be read.
pub(crate) async fn hash_file(path: &Path) -> Result<Staged, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        use std::io::Read as _;
        let mut file = std::fs::File::open(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut len = 0u64;
        loop {
            let read = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
            };
            hasher.update(&buffer[..read]);
            len += read as u64;
        }
        Ok(Staged {
            len,
            content_hash: hasher.finalize().to_vec(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Verifies the streamed artifact: the content hash from the stream, then the signature over what
/// the offer says the artifact is — its Agent type (the package's name), its version and that
/// hash (PKG-signed-packages-and-delivery). A signed artifact offered as another type's program, or
/// under another version, does not verify.
/// A refusal is on the audit record of `refusals`, with the check that refused
/// (SEC-audit-records-chained §18).
#[cfg(test)]
fn verify_staged(
    refusals: &Refusals<'_>,
    staged: &Staged,
    package: &PackageDownload,
    key: &[u8],
) -> Result<(), String> {
    verify_staged_with(refusals, staged, package, key, None)
}

/// [`verify_staged`], and with an ML-DSA-65 key the pair: both signatures must verify over the
/// same statement (SEC-post-quantum-hybrid §18 and §23).
fn verify_staged_with(
    refusals: &Refusals<'_>,
    staged: &Staged,
    package: &PackageDownload,
    key: &[u8],
    ml_dsa_key: Option<&[u8]>,
) -> Result<(), String> {
    if staged.content_hash != package.content_hash {
        return Err(refusals.refuse(
            package,
            "content_hash",
            "the downloaded artifact does not match its content hash".to_string(),
        ));
    }
    let statement =
        fleet_core::package::statement(&package.name, &package.version, &package.content_hash);
    match ml_dsa_key {
        Some(ml_dsa_key) => check_pair(&statement, &package.signature, key, ml_dsa_key),
        None => check_signature(&statement, &package.signature, key),
    }
    .map_err(|e| refusals.refuse(package, "signature", e))
}

/// Where the refusals of a download are recorded: the state directory's audit record, under the
/// Agent the package is for (SEC-audit-records-chained §18).
struct Refusals<'a> {
    state_dir: &'a Path,
    agent: String,
}

impl<'a> Refusals<'a> {
    fn new(state_dir: &'a Path, agent: &str) -> Self {
        Refusals {
            state_dir,
            agent: agent.to_string(),
        }
    }

    /// Records the refusal of `package` by `check`, and hands `reason` back.
    fn refuse(&self, package: &PackageDownload, check: &str, reason: String) -> String {
        crate::observability::audit::record(
            self.state_dir,
            crate::observability::audit::Entry::new("package.refused", "refused")
                .agent(&self.agent)
                .text("check", check)
                .text("package", &package.name)
                .text("version", &package.version)
                .text("reason", &reason),
        );
        reason
    }
}

/// The Agent a download into `staging_dir` is for: the Supervisor whose directory holds it, or
/// the Client, whose own packages stage in its state directory
/// ([`ClientConfig::staging_dir_for`]).
fn agent_of(config: &ClientConfig, staging_dir: &Path) -> String {
    if staging_dir == config.staging_dir_for(None) {
        return crate::observability::audit::CLIENT.to_string();
    }
    staging_dir.parent().and_then(Path::file_name).map_or_else(
        || crate::observability::audit::CLIENT.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The signature policy (PKG-signed-packages-and-delivery): there is no unsigned posture. An offer
/// is refused before anything is downloaded when this Client holds no verification key, or when the
/// offer carries no signature to check with it. `Ok` is the key the signature is then checked
/// against.
fn signature_policy<'a>(signature: &[u8], key: Option<&'a [u8]>) -> Result<&'a [u8], String> {
    let Some(key) = key else {
        return Err(
            "refusing the package: [packages] verification_key is not set, and nothing is \
             installed without a signature"
                .to_string(),
        );
    };
    if signature.is_empty() {
        return Err("refusing the package: the offer carries no signature".to_string());
    }
    Ok(key)
}

/// The pair policy (SEC-post-quantum-hybrid §23): a Client holding an ML-DSA-65 key takes an
/// offer only when its signature is the 3 373 bytes of a pair, the Ed25519 signature first. Any
/// other length, an Ed25519 signature alone included, is refused before anything is downloaded.
/// `Ok` is the key the ML-DSA-65 half is then checked against, `None` without one.
fn pair_policy<'a>(signature: &[u8], key: Option<&'a [u8]>) -> Result<Option<&'a [u8]>, String> {
    let Some(key) = key else {
        return Ok(None);
    };
    if signature.len() != fleet_core::package::PAIR_LEN {
        return Err(format!(
            "refusing the package: [packages] verification_key_ml_dsa is set, so a package must \
             carry an Ed25519 and an ML-DSA-65 signature ({} bytes), and the offer carries {} — \
             sign the entry with both keys (opamp-fleetctl package sign --ml-dsa-key …)",
            fleet_core::package::PAIR_LEN,
            signature.len()
        ));
    }
    Ok(Some(key))
}

/// Checks both halves of a pair over `statement`, and names each that fails.
fn check_pair(statement: &[u8], pair: &[u8], key: &[u8], ml_dsa_key: &[u8]) -> Result<(), String> {
    use fleet_core::package::pair::{verify_pair, MlDsa65Key, PairRefusal};
    let ml_dsa_key = MlDsa65Key::from_bytes(ml_dsa_key)
        .map_err(|e| format!("[packages] verification_key_ml_dsa: {e}"))?;
    match verify_pair(statement, pair, key, &ml_dsa_key) {
        Ok(()) => Ok(()),
        Err(PairRefusal::Length(len)) => Err(format!(
            "the artifact's signature is {len} bytes, not the {} of an Ed25519 and an ML-DSA-65 \
             signature",
            fleet_core::package::PAIR_LEN
        )),
        Err(PairRefusal::Invalid { ed25519, ml_dsa_65 }) => {
            let failed = match (ed25519, ml_dsa_65) {
                (true, true) => {
                    "Ed25519 and ML-DSA-65 signatures are invalid against [packages] \
                     verification_key and verification_key_ml_dsa"
                }
                (true, false) => "Ed25519 signature is invalid against [packages] verification_key",
                _ => "ML-DSA-65 signature is invalid against [packages] verification_key_ml_dsa",
            };
            Err(format!(
                "the artifact's {failed} — both signatures must cover the Agent type, the version \
                 and the SHA-256 (opamp-fleetctl package sign --ml-dsa-key …)"
            ))
        }
    }
}

fn check_signature(bytes: &[u8], signature: &[u8], key: &[u8]) -> Result<(), String> {
    hivevm_pki::read::ed25519_verifies(key, bytes, signature)
        .then_some(())
        .ok_or_else(|| {
            "the artifact's signature is invalid — it must cover the Agent type, the version and \
             the SHA-256 (opamp-fleetctl package sign --agent-type … --version …)"
                .to_string()
        })
}

/// A loopback origin whose answers take their time, for the tests of the bound and the pace floor
/// under a paused clock (PKG-resume-bound-counts-waits §7 and §8). The Client's download and the
/// Gateway's fetch are both tested against it, so both meet the one loop alike.
#[cfg(test)]
pub(crate) mod slow_origin {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// How one answer takes its time: its head after `first_byte`, then `per_step` bytes of the
    /// body each `step`. The connection closes after `bytes` bytes of the body, or at its end.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Slow {
        pub(crate) first_byte: Duration,
        pub(crate) per_step: usize,
        pub(crate) step: Duration,
        pub(crate) bytes: usize,
    }

    impl Slow {
        /// The whole body at once.
        pub(crate) const PROMPT: Slow = Slow {
            first_byte: Duration::ZERO,
            per_step: usize::MAX,
            step: Duration::ZERO,
            bytes: usize::MAX,
        };

        /// The head after `first_byte`, then `bytes` of the body at once, and a closed connection.
        pub(crate) fn late(first_byte: Duration, bytes: usize) -> Slow {
            Slow {
                first_byte,
                bytes,
                ..Slow::PROMPT
            }
        }

        /// The head at once, then `per_second` bytes each second, closed after `bytes`.
        pub(crate) fn paced(per_second: usize, bytes: usize) -> Slow {
            Slow {
                per_step: per_second,
                step: Duration::from_secs(1),
                bytes,
                ..Slow::PROMPT
            }
        }
    }

    /// Serves `artifact` on any path, answering the requests in turn by `answers` and promptly once
    /// they run out. A request with `Range: bytes=<n>-` is answered `206` with the rest, any other
    /// `200` with the whole. Each body is announced at its full length, so that a closed
    /// connection breaks it. Returns the address and the `Range` of each request.
    pub(crate) async fn serve(
        artifact: Vec<u8>,
        answers: Vec<Slow>,
    ) -> (std::net::SocketAddr, Arc<Mutex<Vec<Option<String>>>>) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let ranges: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let seen = ranges.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut head = Vec::new();
                let mut buffer = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => head.extend_from_slice(&buffer[..read]),
                    }
                }
                let range = String::from_utf8_lossy(&head).lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("range")
                        .then(|| value.trim().to_string())
                });
                let answer = {
                    let mut seen = seen.lock().expect("ranges");
                    seen.push(range.clone());
                    answers.get(seen.len() - 1).copied().unwrap_or(Slow::PROMPT)
                };
                let size = artifact.len();
                let start: Option<usize> = range.as_deref().and_then(|range| {
                    range
                        .strip_prefix("bytes=")?
                        .strip_suffix('-')?
                        .parse()
                        .ok()
                });
                let head = match start {
                    Some(start) => format!(
                        "206 Partial Content\r\nContent-Range: bytes {start}-{}/{size}",
                        size - 1
                    ),
                    None => "200 OK".to_string(),
                };
                let rest = &artifact[start.unwrap_or(0)..];
                let head = format!(
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    rest.len()
                );
                tokio::time::sleep(answer.first_byte).await;
                let _ = socket.write_all(head.as_bytes()).await;
                let body = &rest[..answer.bytes.min(rest.len())];
                for piece in body.chunks(answer.per_step) {
                    if socket.write_all(piece).await.is_err() {
                        break;
                    }
                    let _ = socket.flush().await;
                    tokio::time::sleep(answer.step).await;
                }
                let _ = socket.shutdown().await;
            }
        });
        (addr, ranges)
    }

    /// Keeps a timer due every 10 ms. A paused clock then advances in small steps while a request
    /// waits on the loopback, and not straight to the next read timeout.
    pub(crate) fn tick() {
        tokio::spawn(async {
            loop {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    /// The fixed example of a `Content-Range` reads as the range it names
    /// (DEV-client-server-own-repositories §16).
    /// Verifies: DEV-client-server-own-repositories, PKG-resume-bound-counts-waits
    #[test]
    fn the_fixed_example_of_a_content_range_reads_as_its_range() {
        let example = include_str!("../../../fleet-protocol/examples/content-range.txt");
        assert_eq!(content_range_of(example), Some((100, 999, 1000)));
    }

    /// A loopback server answering each request with the next of `answers` — a status and an
    /// optional `Retry-After` — and `200 the-bytes` once they run out; returns its address and the
    /// count of requests.
    async fn answering(
        answers: Vec<(u16, Option<&'static str>)>,
    ) -> (std::net::SocketAddr, std::sync::Arc<AtomicU64>) {
        let count = std::sync::Arc::new(AtomicU64::new(0));
        let seen = count.clone();
        let answers = std::sync::Arc::new(answers);
        let app = axum::Router::new().route(
            "/file",
            axum::routing::get(move || {
                let (seen, answers) = (seen.clone(), answers.clone());
                async move {
                    use axum::response::IntoResponse as _;
                    let n = seen.fetch_add(1, Ordering::SeqCst) as usize;
                    match answers.get(n) {
                        Some((status, after)) => {
                            let mut response = axum::http::StatusCode::from_u16(*status)
                                .expect("status")
                                .into_response();
                            if let Some(after) = after {
                                response.headers_mut().insert(
                                    axum::http::header::RETRY_AFTER,
                                    axum::http::HeaderValue::from_static(after),
                                );
                            }
                            response
                        }
                        None => "the-bytes".into_response(),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        (addr, count)
    }

    fn origin_for(endpoint: &str) -> (ServerOrigin, reqwest::Client) {
        hivevm_tls::install_ring_provider();
        let config: ClientConfig =
            toml::from_str(&format!("endpoint = \"{endpoint}\"\n")).expect("config");
        let client = download_client(
            crate::connection::tls::client_tls(&config).expect("tls"),
            None,
        )
        .expect("client");
        (ServerOrigin::new(&config).expect("origin"), client)
    }

    const SHORT: Patience = Patience {
        per_wait: std::time::Duration::from_millis(10),
        total: std::time::Duration::from_secs(5),
    };

    /// A `503` and a `429` with `Retry-After` from the Client's own Server origin are waited out,
    /// and the download goes on.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn a_download_waits_out_retry_after_from_its_server_origin() {
        let (server, count) = answering(vec![(503, Some("30")), (429, Some("30"))]).await;
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let response = send_patiently(
            &origin,
            &client,
            &format!("http://{server}/file"),
            &[],
            SHORT,
        )
        .await
        .expect("waited out");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    /// The waits of one download are bounded: a Server origin that keeps answering `503` makes the
    /// download fail once the next wait would pass the bound. The waits are of seconds, so that the
    /// requests between them, which count against the bound too, take a share of it only a defect
    /// makes large.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn a_download_gives_up_once_its_waits_reach_the_bound() {
        let (server, count) = answering(vec![(503, Some("30")); 100]).await;
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let patience = Patience {
            per_wait: std::time::Duration::from_secs(1),
            total: std::time::Duration::from_millis(3_500),
        };
        let err = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            send_patiently(
                &origin,
                &client,
                &format!("http://{server}/file"),
                &[],
                patience,
            ),
        )
        .await
        .expect("the download kept asking past its 3.5 s bound")
        .expect_err("gave up");
        assert!(err.contains("longer than this Client waits"), "{err}");
        let requests = count.load(Ordering::SeqCst);
        assert!(
            (2..=4).contains(&requests),
            "at most three waits of 1 s fit in 3.5 s: {requests}"
        );
    }

    /// A `Retry-After: 0` does not make the download ask in a tight loop for ever: the asking ends
    /// past the bound, after a bounded number of requests, and each wait is at least a second.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn a_retry_after_of_zero_does_not_loop_without_bound() {
        let (server, count) = answering(vec![(503, Some("0")); 1000]).await;
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let patience = Patience {
            per_wait: std::time::Duration::from_millis(10),
            total: std::time::Duration::from_millis(100),
        };
        let err = send_patiently(
            &origin,
            &client,
            &format!("http://{server}/file"),
            &[],
            patience,
        )
        .await
        .expect_err("gave up");
        assert!(err.contains("longer than this Client waits"), "{err}");
        let requests = count.load(Ordering::SeqCst);
        assert!((1..=11).contains(&requests), "{requests} requests");

        // Under the clause's own cap of 60 s, a `Retry-After: 0` is waited as one second.
        let (server, _) = answering(vec![(503, Some("0"))]).await;
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let url = format!("http://{server}/file");
        let response = send_download(&origin, &client, &url, &[], None)
            .await
            .expect("a response");
        let wait = Waits::new(Patience::default())
            .asked(&url, &response)
            .expect("within the bound");
        assert_eq!(wait, Some(std::time::Duration::from_secs(1)));
    }

    /// The time the requests take counts against the bound, not only the waits: a slow origin
    /// exhausts it although the waits alone would not. Each request takes a second, so that what a
    /// loaded host adds to it is small against the bound.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn request_time_counts_against_the_bound() {
        let count = std::sync::Arc::new(AtomicU64::new(0));
        let seen = count.clone();
        let app = axum::Router::new().route(
            "/file",
            axum::routing::get(move || {
                let seen = seen.clone();
                async move {
                    seen.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    (
                        axum::http::StatusCode::SERVICE_UNAVAILABLE,
                        [(axum::http::header::RETRY_AFTER, "0")],
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let patience = Patience {
            per_wait: std::time::Duration::from_millis(1),
            total: std::time::Duration::from_millis(2_500),
        };
        let err = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            send_patiently(
                &origin,
                &client,
                &format!("http://{server}/file"),
                &[],
                patience,
            ),
        )
        .await
        .expect("the download kept asking past its 2.5 s bound")
        .expect_err("gave up");
        assert!(err.contains("longer than this Client waits"), "{err}");
        let requests = count.load(Ordering::SeqCst);
        assert!(
            (2..=3).contains(&requests),
            "{requests} requests in 2.5 s of 1 s each"
        );
    }

    /// A `503` whose `Retry-After` is an HTTP date, missing or unreadable is not waited out.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn an_unusable_retry_after_is_not_waited_out() {
        for after in [Some("Wed, 21 Oct 2015 07:28:00 GMT"), None, Some("soon")] {
            let (server, count) = answering(vec![(503, after)]).await;
            let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
            let response = send_patiently(
                &origin,
                &client,
                &format!("http://{server}/file"),
                &[],
                SHORT,
            )
            .await
            .expect("a response");
            assert_eq!(
                response.status(),
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                "{after:?}"
            );
            assert_eq!(count.load(Ordering::SeqCst), 1, "{after:?}");
        }
    }

    /// A redirect off the Server's origin is refused before the host it points at is asked: the
    /// download fails naming that origin, and nothing is fetched from it
    /// (PKG-signed-packages-and-delivery §51).
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn a_redirect_off_the_origin_is_refused_without_a_fetch() {
        let (mirror, count) = answering(Vec::new()).await;
        let target = format!("http://{mirror}/file");
        let app = axum::Router::new().route(
            "/file",
            axum::routing::get(move || {
                let target = target.clone();
                async move { axum::response::Redirect::temporary(&target) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let server = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let err = send_patiently(
            &origin,
            &client,
            &format!("http://{server}/file"),
            &[],
            SHORT,
        )
        .await
        .expect_err("refused");
        assert!(err.contains(&format!("http://{mirror}")), "{err}");
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "the other host is never asked"
        );
    }

    /// An absolute `download_url` on another origin is refused without a byte fetched, and the
    /// refusal names that origin (PKG-signed-packages-and-delivery §51) — whatever the offer's
    /// headers would have carried never leaves the host.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn an_absolute_url_on_another_origin_is_refused_without_a_fetch() {
        let (other, count) = answering(Vec::new()).await;
        let (server, _) = answering(Vec::new()).await;
        let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
        let err = send_patiently(
            &origin,
            &client,
            &format!("http://{other}/file"),
            &[("Authorization".to_string(), "Bearer t".to_string())],
            SHORT,
        )
        .await
        .expect_err("refused");
        assert!(
            err.contains(&format!("http://{other}")) && err.contains("own Server origin"),
            "{err}"
        );
        assert_eq!(count.load(Ordering::SeqCst), 0, "nothing was fetched");
    }

    /// What labels the download span must not carry what authorises the download: the span goes to
    /// a destination the Server named (CLT-client-measures §37), and a pre-signed URL is a
    /// credential.
    /// Verifies: PKG-signed-packages-and-delivery, CLT-client-measures
    #[test]
    fn the_download_source_drops_whatever_authorises_it() {
        assert_eq!(
            source_of("https://mirror.example/artifacts/agent.tar.gz?X-Amz-Signature=deadbeef"),
            "https://mirror.example/artifacts/agent.tar.gz"
        );
        assert_eq!(
            source_of("https://user:secret@mirror.example/agent.tar.gz#frag"),
            "https://mirror.example/agent.tar.gz"
        );
        assert_eq!(source_of("not a url"), "an unparseable url");
    }

    #[test]
    fn resolve_url_absolutizes_a_path_against_the_endpoint() {
        assert_eq!(
            resolve_url("/api/v1/packages/otelcol/file", "ws://host:4320/v1/opamp").unwrap(),
            "http://host:4320/api/v1/packages/otelcol/file"
        );
        assert_eq!(
            resolve_url("/api/v1/packages/x/file", "wss://host:4320/v1/opamp").unwrap(),
            "https://host:4320/api/v1/packages/x/file"
        );
        // An absolute URL is used as given.
        assert_eq!(
            resolve_url("https://cdn.example/x.bin", "ws://host/v1/opamp").unwrap(),
            "https://cdn.example/x.bin"
        );
    }

    /// A staged artifact, written where a real download would leave it.
    fn stage(dir: &tempfile::TempDir, bytes: &[u8]) -> (PathBuf, Staged) {
        let path = dir.path().join("otelcol.staged");
        std::fs::write(&path, bytes).expect("write");
        (
            path,
            Staged {
                len: bytes.len() as u64,
                content_hash: Sha256::digest(bytes).to_vec(),
            },
        )
    }

    fn offer(content_hash: Vec<u8>, signature: Vec<u8>) -> PackageDownload {
        PackageDownload {
            name: "otelcol".to_string(),
            version: "1.0.0".to_string(),
            hash: b"pkg".to_vec(),
            download_url: "/x".to_string(),
            content_hash,
            signature,
            headers: Vec::new(),
        }
    }

    /// A header value is a credential, and this struct travels inside a `Debug`-deriving type that
    /// a log line could one day print. The key is diagnosable, the value never appears.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_download_never_debug_prints_its_header_values() {
        let mut package = offer(vec![0u8; 32], Vec::new());
        package.headers = vec![(
            "Authorization".to_string(),
            "Bearer super-secret-value".to_string(),
        )];

        let printed = format!("{package:?}");
        assert!(
            printed.contains("Authorization"),
            "the key stays diagnosable: {printed}"
        );
        assert!(
            !printed.contains("super-secret-value"),
            "the value must never be printed: {printed}"
        );
    }

    /// Only a redirect that stays on the same scheme, host and port may carry the offered headers.
    #[test]
    fn same_origin_compares_scheme_host_and_port() {
        let parse = |url: &str| reqwest::Url::parse(url).expect("url");
        let source = parse("https://mirror.example/artifact.tar.gz");

        assert!(same_origin(&source, &parse("https://mirror.example/else")));
        // The default port is the same port.
        assert!(same_origin(&source, &parse("https://mirror.example:443/x")));
        // A different host, port, or scheme is somewhere else.
        assert!(!same_origin(&source, &parse("https://cdn.example/x")));
        assert!(!same_origin(
            &source,
            &parse("https://mirror.example:8443/x")
        ));
        assert!(!same_origin(&source, &parse("http://mirror.example/x")));
    }

    /// A package name is a file-name token, not a path: the safe set mirrors what the Server
    /// validates before it stores one, and anything that could steer the staged file elsewhere —
    /// a separator, a lone `..`, an empty or over-long name — is refused.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_traversing_package_name_is_refused() {
        assert!(ensure_safe_package_name("otelcol").is_ok());
        assert!(ensure_safe_package_name("otelcol-contrib_1.2.3+build").is_ok());

        for bad in [
            "",
            "../../../../etc/cron.d/x",
            "a/b",
            "a\\b",
            "with space",
            "nul\0byte",
        ] {
            assert!(
                ensure_safe_package_name(bad).is_err(),
                "expected {bad:?} to be refused"
            );
        }
        assert!(
            ensure_safe_package_name(&"x".repeat(65)).is_err(),
            "too long"
        );
        // A lone `..` is within the mirrored charset (only '.' bytes) and cannot traverse: the
        // staged name always gets a `.staged` suffix, so it joins as `...staged`, an ordinary file
        // inside the staging directory — not the parent. A separator is what escapes, and that is
        // refused above.
        assert!(ensure_safe_package_name("..").is_ok());
    }

    /// End to end at the sink: a traversing name is refused by `download_and_verify` before any URL
    /// is resolved or a byte is written, so nothing lands outside the staging directory — and the
    /// error is the one the caller reports as a failed package status.
    /// Verifies: PKG-signed-packages-and-delivery
    #[tokio::test]
    async fn download_refuses_to_stage_a_traversing_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("staging");
        std::fs::create_dir_all(&staging).expect("staging dir");
        let escape_target = dir.path().join("x.staged"); // where `../x` would land

        let config: ClientConfig = toml::from_str("").expect("config");
        let mut package = offer(Sha256::digest(b"x").to_vec(), Vec::new());
        package.name = "../x".to_string();

        let err = download_and_verify(&package, &config, &staging, &Progress::default())
            .await
            .expect_err("a traversing name is refused");
        assert!(err.contains("package name"), "got {err}");
        assert!(
            !escape_target.exists(),
            "nothing was written outside the staging directory"
        );
        assert!(
            std::fs::read_dir(&staging)
                .expect("read staging")
                .next()
                .is_none(),
            "nothing was staged"
        );
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn the_cap_triggers_only_past_the_limit() {
        assert!(over_cap(1000, 1024).is_none(), "within the ceiling is fine");
        assert!(
            over_cap(1024, 1024).is_none(),
            "exactly at the ceiling is fine"
        );
        let err = over_cap(1025, 1024).expect("past the ceiling is refused");
        assert!(err.contains("max_artifact_size_bytes"), "got {err}");
    }

    fn keypair() -> (ring::signature::Ed25519KeyPair, Vec<u8>) {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
        let keypair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
        let public = keypair.public_key().as_ref().to_vec();
        (keypair, public)
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn content_hash_mismatch_is_refused() {
        let (keypair, public) = keypair();
        let dir = tempfile::tempdir().expect("tempdir");
        let (_, staged) = stage(&dir, b"artifact");
        let record = Refusals::new(dir.path(), crate::observability::audit::CLIENT);
        let signature = keypair
            .sign(&fleet_core::package::statement(
                "otelcol",
                "1.0.0",
                &staged.content_hash,
            ))
            .as_ref()
            .to_vec();

        let wrong = offer(Sha256::digest(b"other").to_vec(), signature.clone());
        assert!(verify_staged(&record, &staged, &wrong, &public).is_err());

        let right = offer(staged.content_hash.clone(), signature);
        assert!(verify_staged(&record, &staged, &right, &public).is_ok());
    }

    /// There is no unsigned posture: no key, or no signature, is refused before anything is
    /// downloaded, and a signature that does not verify refuses the artifact. The Client's own
    /// update takes the same path.
    /// Verifies: PKG-signed-packages-and-delivery, CLT-self-update-one-lifecycle
    #[test]
    fn signature_policy_is_enforced() {
        let (keypair, public) = keypair();
        let dir = tempfile::tempdir().expect("tempdir");
        let bytes = b"the-binary";
        let (_, staged) = stage(&dir, bytes);
        let record = Refusals::new(dir.path(), crate::observability::audit::CLIENT);
        let hash = staged.content_hash.clone();
        let signature = keypair
            .sign(&fleet_core::package::statement("otelcol", "1.0.0", &hash))
            .as_ref()
            .to_vec();

        // Before the download: a key and a signature, or nothing at all.
        assert!(signature_policy(&signature, None).is_err(), "no key");
        assert!(
            signature_policy(&[], Some(&public)).is_err(),
            "no signature"
        );
        assert!(signature_policy(&[], None).is_err(), "neither");
        assert_eq!(
            signature_policy(&signature, Some(&public)),
            Ok(public.as_slice())
        );

        // After it: the signature must verify against the key.
        let check = |signature: Vec<u8>| {
            verify_staged(&record, &staged, &offer(hash.clone(), signature), &public)
        };
        assert!(check(signature.clone()).is_ok());
        let mut bad = signature;
        bad[0] ^= 0xff;
        assert!(check(bad).is_err());
    }

    /// A signature that does not verify is on the audit record, naming the check, the Agent, the
    /// package and its version.
    /// Verifies: SEC-audit-records-chained, Q-9
    #[test]
    fn a_refused_signature_is_on_the_audit_record() {
        let (keypair, public) = keypair();
        let dir = tempfile::tempdir().expect("tempdir");
        let (_, staged) = stage(&dir, b"the-binary");
        let hash = staged.content_hash.clone();
        let mut signature = keypair
            .sign(&fleet_core::package::statement("otelcol", "1.0.0", &hash))
            .as_ref()
            .to_vec();
        signature[0] ^= 0xff;
        let record = Refusals::new(dir.path(), "collector");

        let refused = verify_staged(&record, &staged, &offer(hash, signature), &public);

        assert!(refused.is_err(), "{refused:?}");
        let entries = crate::observability::audit::entries(dir.path());
        assert_eq!(entries.len(), 1, "{entries:#?}");
        let entry = &entries[0];
        assert_eq!(entry["event"], "package.refused");
        assert_eq!(entry["check"], "signature");
        assert_eq!(entry["agent"], "collector");
        assert_eq!(entry["package"], "otelcol");
        assert_eq!(entry["version"], "1.0.0");
    }

    /// The signature covers which Agent type the artifact is for and at which version: the same
    /// signed bytes offered as another type's program, or under another version, are refused.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_signature_does_not_carry_over_to_another_type_or_version() {
        let (keypair, public) = keypair();
        let dir = tempfile::tempdir().expect("tempdir");
        let (_, staged) = stage(&dir, b"the-binary");
        let record = Refusals::new(dir.path(), crate::observability::audit::CLIENT);
        let hash = staged.content_hash.clone();
        let signature = keypair
            .sign(&fleet_core::package::statement("otelcol", "1.0.0", &hash))
            .as_ref()
            .to_vec();
        let mut other_type = offer(hash.clone(), signature.clone());
        other_type.name = "otelcol-contrib".to_string();
        assert!(verify_staged(&record, &staged, &other_type, &public).is_err());
        let mut other_version = offer(hash.clone(), signature.clone());
        other_version.version = "0.9.0".to_string();
        assert!(verify_staged(&record, &staged, &other_version, &public).is_err());
        let bare = keypair.sign(b"the-binary").as_ref().to_vec();
        assert!(
            verify_staged(&record, &staged, &offer(hash, bare), &public).is_err(),
            "a signature over the bytes alone no longer verifies"
        );
    }

    /// How the loopback origin of [`flaky`] answers one request.
    #[derive(Clone, Copy)]
    enum Answer {
        /// As [`Answer::Honest`], but the connection closes after this many bytes of the body.
        Cut(usize),
        /// `206` with the rest for a range, `200` with the whole artifact without one.
        Honest,
        /// `200` with the whole artifact, whatever the range.
        Whole,
        /// `206` whose `Content-Range` starts one byte past the range asked for.
        Misplaced,
        /// `302` to this location.
        Redirect(&'static str),
        /// `503` without a `Retry-After`.
        Unavailable,
        /// `416`.
        Unsatisfiable,
    }

    /// A loopback origin serving `artifact` at `/file`, answering the requests in turn by
    /// `answers` and honestly once they run out. Returns its address and the `Range` of each
    /// request. Written on the socket, so a cut body is the bytes written and then a closed
    /// connection, as a broken link leaves it.
    async fn flaky(
        artifact: Vec<u8>,
        answers: Vec<Answer>,
    ) -> (
        std::net::SocketAddr,
        std::sync::Arc<std::sync::Mutex<Vec<Option<String>>>>,
    ) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let ranges = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = ranges.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut head = Vec::new();
                let mut buffer = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => head.extend_from_slice(&buffer[..read]),
                    }
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let range = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("range")
                        .then(|| value.trim().to_string())
                });
                let answer = {
                    let mut seen = seen.lock().expect("ranges");
                    seen.push(range.clone());
                    answers
                        .get(seen.len() - 1)
                        .copied()
                        .unwrap_or(Answer::Honest)
                };
                let start: Option<usize> = range.as_deref().and_then(|range| {
                    range
                        .strip_prefix("bytes=")?
                        .strip_suffix('-')?
                        .parse()
                        .ok()
                });
                let refusal = match answer {
                    Answer::Redirect(location) => {
                        Some(format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\n"))
                    }
                    Answer::Unavailable => Some("HTTP/1.1 503 Service Unavailable\r\n".to_string()),
                    Answer::Unsatisfiable => Some(format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\n",
                        artifact.len()
                    )),
                    _ => None,
                };
                if let Some(head) = refusal {
                    let head = format!("{head}Content-Length: 0\r\nConnection: close\r\n\r\n");
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.shutdown().await;
                    continue;
                }
                let size = artifact.len();
                let (status, from, cut) = match (answer, start) {
                    (Answer::Whole, _) | (_, None) => ("200 OK", 0, None),
                    (Answer::Misplaced, Some(start)) => ("206 Partial Content", start + 1, None),
                    (_, Some(start)) => ("206 Partial Content", start, None),
                };
                let cut = match answer {
                    Answer::Cut(bytes) => Some(bytes),
                    _ => cut,
                };
                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    size - from
                );
                if status.starts_with("206") {
                    response.push_str(&format!(
                        "Content-Range: bytes {from}-{}/{size}\r\n",
                        size - 1
                    ));
                }
                response.push_str("\r\n");
                let body = &artifact[from..];
                let body = &body[..cut.unwrap_or(body.len()).min(body.len())];
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.write_all(body).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
            }
        });
        (addr, ranges)
    }

    /// The artifact the resume tests download: several chunks long.
    fn resumed_artifact() -> Vec<u8> {
        (0..300_000u32).map(|i| (i % 251) as u8).collect()
    }

    /// A Client whose Server origin is `server`, holding the key that signed `artifact`, and the
    /// signed offer of it as `otelcol@1.0.0` at `/file`.
    fn resuming_client(
        server: std::net::SocketAddr,
        state: &Path,
        artifact: &[u8],
    ) -> (ClientConfig, PackageDownload) {
        hivevm_tls::install_ring_provider();
        let (keypair, public) = keypair();
        let mut config: ClientConfig = toml::from_str(&format!(
            "endpoint = \"ws://{server}/v1/opamp\"\nstate_dir = '{}'\n",
            state.display()
        ))
        .expect("config");
        config.package_key = Some(public);
        let content_hash = Sha256::digest(artifact).to_vec();
        let statement = fleet_core::package::statement("otelcol", "1.0.0", &content_hash);
        let mut package = offer(content_hash, keypair.sign(&statement).as_ref().to_vec());
        package.download_url = "/file".to_string();
        (config, package)
    }

    /// Whatever the staging directory holds.
    fn staged_files(staging: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(staging)
            .map(|entries| entries.map(|entry| entry.expect("entry").path()).collect())
            .unwrap_or_default()
    }

    /// A body that breaks part-way keeps the bytes held and asks for the rest with a range; the
    /// rest is appended, and the whole file verifies.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn a_broken_body_resumes_with_a_range_and_verifies() {
        let artifact = resumed_artifact();
        let (server, ranges) = flaky(artifact.clone(), vec![Answer::Cut(100_000)]).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("packages");
        let (config, package) = resuming_client(server, dir.path(), &artifact);
        let progress = Progress::default();
        let path = download_and_verify_patiently(&package, &config, &staging, &progress, SHORT)
            .await
            .expect("resumed and verified");
        assert!(std::fs::read(&path).expect("staged") == artifact);
        assert_eq!(
            *ranges.lock().expect("ranges"),
            vec![None, Some("bytes=100000-".to_string())]
        );
        assert_eq!(progress.downloaded(), artifact.len() as u64);
    }

    /// A fresh ML-DSA-65 key pair: the expanded signing key and the public key a Client holds.
    fn ml_dsa_keypair() -> (ml_dsa::ExpandedSigningKey<ml_dsa::MlDsa65>, Vec<u8>) {
        use ring::rand::SecureRandom as _;
        let mut seed = [0u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut seed)
            .expect("seed");
        let signing = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&seed.into());
        let public = signing.expanded_key().verifying_key().encode().to_vec();
        (signing.expanded_key().clone(), public)
    }

    /// The pair over `statement` as the Server offers it: Ed25519 first, then ML-DSA-65.
    fn pair(
        ed25519: &ring::signature::Ed25519KeyPair,
        ml_dsa: &ml_dsa::ExpandedSigningKey<ml_dsa::MlDsa65>,
        statement: &[u8],
    ) -> Vec<u8> {
        let second = ml_dsa
            .sign_randomized(statement, b"", &mut ml_dsa::common::getrandom::SysRng)
            .expect("sign")
            .encode();
        [ed25519.sign(statement).as_ref(), second.as_slice()].concat()
    }

    /// A Client with both keys takes an artifact whose two signatures verify over its statement,
    /// and refuses one where either fails, naming which; the refusal is on the audit record.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_client_with_both_keys_takes_a_pair_and_refuses_either_half() {
        let (ed25519, public) = keypair();
        let (ml_dsa, ml_dsa_public) = ml_dsa_keypair();
        let dir = tempfile::tempdir().expect("tempdir");
        let (_, staged) = stage(&dir, b"the-binary");
        let record = Refusals::new(dir.path(), crate::observability::audit::CLIENT);
        let hash = staged.content_hash.clone();
        let statement = fleet_core::package::statement("otelcol", "1.0.0", &hash);
        let signed = pair(&ed25519, &ml_dsa, &statement);
        assert_eq!(signed.len(), 3373);
        let check = |signature: Vec<u8>| {
            verify_staged_with(
                &record,
                &staged,
                &offer(hash.clone(), signature),
                &public,
                Some(&ml_dsa_public),
            )
        };
        assert_eq!(check(signed.clone()), Ok(()));

        let mut bad_ed25519 = signed.clone();
        bad_ed25519[0] ^= 0xff;
        let refused = check(bad_ed25519).expect_err("the Ed25519 half fails");
        assert!(
            refused.contains("Ed25519 signature is invalid"),
            "{refused}"
        );

        let mut bad_ml_dsa = signed.clone();
        bad_ml_dsa[100] ^= 0xff;
        let refused = check(bad_ml_dsa).expect_err("the ML-DSA-65 half fails");
        assert!(
            refused.contains("ML-DSA-65 signature is invalid"),
            "{refused}"
        );
        assert!(refused.contains("verification_key_ml_dsa"), "{refused}");

        let other = pair(
            &ed25519,
            &ml_dsa,
            &fleet_core::package::statement("otelcol", "1.0.1", &hash),
        );
        let refused = check(other).expect_err("both cover the version");
        assert!(refused.contains("Ed25519 and ML-DSA-65"), "{refused}");

        let entries = crate::observability::audit::entries(dir.path());
        assert_eq!(entries.len(), 3, "{entries:#?}");
        assert!(entries.iter().all(|entry| entry["check"] == "signature"));
    }

    /// A Client with both keys refuses an Ed25519 signature alone before anything is requested or
    /// staged, and names the ML-DSA key.
    /// Verifies: SEC-post-quantum-hybrid
    #[tokio::test]
    async fn a_client_with_both_keys_refuses_an_ed25519_signature_alone_before_downloading() {
        let artifact = resumed_artifact();
        let (server, requests) = flaky(artifact.clone(), Vec::new()).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("packages");
        let (mut config, alone) = resuming_client(server, dir.path(), &artifact);
        let (_, ml_dsa_public) = ml_dsa_keypair();
        config.package_key_ml_dsa = Some(ml_dsa_public);

        let refused =
            download_and_verify_patiently(&alone, &config, &staging, &Progress::default(), SHORT)
                .await
                .expect_err("an Ed25519 signature alone is refused");
        assert!(refused.contains("verification_key_ml_dsa"), "{refused}");
        assert!(refused.contains("carries 64"), "{refused}");
        assert!(
            requests.lock().expect("requests").is_empty(),
            "nothing was requested"
        );
        assert!(staged_files(&staging).is_empty());
    }

    /// The pair downloads and verifies on the staged bytes for a Client with both keys.
    /// Verifies: SEC-post-quantum-hybrid
    #[tokio::test]
    async fn a_client_with_both_keys_downloads_and_verifies_a_pair() {
        hivevm_tls::install_ring_provider();
        let artifact = resumed_artifact();
        let (server, _) = flaky(artifact.clone(), Vec::new()).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("packages");
        let (ed25519, public) = keypair();
        let (ml_dsa, ml_dsa_public) = ml_dsa_keypair();
        let (mut config, mut package) = resuming_client(server, dir.path(), &artifact);
        config.package_key = Some(public);
        config.package_key_ml_dsa = Some(ml_dsa_public);
        let statement = fleet_core::package::statement("otelcol", "1.0.0", &package.content_hash);
        package.signature = pair(&ed25519, &ml_dsa, &statement);

        let path =
            download_and_verify_patiently(&package, &config, &staging, &Progress::default(), SHORT)
                .await
                .expect("both signatures verify");
        assert!(std::fs::read(&path).expect("staged") == artifact);
    }

    /// A `200` to a range is the whole artifact again: the file restarts rather than taking it as
    /// the rest.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn a_200_to_a_range_restarts_the_file() {
        let artifact = resumed_artifact();
        let (server, ranges) =
            flaky(artifact.clone(), vec![Answer::Cut(100_000), Answer::Whole]).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("packages");
        let (config, package) = resuming_client(server, dir.path(), &artifact);
        let path =
            download_and_verify_patiently(&package, &config, &staging, &Progress::default(), SHORT)
                .await
                .expect("restarted and verified");
        assert!(std::fs::read(&path).expect("staged") == artifact);
        assert_eq!(
            *ranges.lock().expect("ranges"),
            vec![None, Some("bytes=100000-".to_string())]
        );
    }

    /// An attempt whose body breaks again after its five resumes fails and leaves no staging file;
    /// so does one answered by a `206` that does not continue the bytes held.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn an_attempt_that_fails_after_its_resumes_leaves_no_file() {
        let artifact = resumed_artifact();
        let (server, ranges) = flaky(artifact.clone(), vec![Answer::Cut(10_000); 10]).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("packages");
        let (config, package) = resuming_client(server, dir.path(), &artifact);
        let err =
            download_and_verify_patiently(&package, &config, &staging, &Progress::default(), SHORT)
                .await
                .expect_err("broken past its resumes");
        assert!(err.contains("after 5 resumes"), "{err}");
        let asked: Vec<Option<String>> = (0..6u32)
            .map(|n| (n > 0).then(|| format!("bytes={}-", n * 10_000)))
            .collect();
        assert_eq!(*ranges.lock().expect("ranges"), asked);
        assert_eq!(staged_files(&staging), Vec::<PathBuf>::new());

        let (server, _) = flaky(
            artifact.clone(),
            vec![Answer::Cut(10_000), Answer::Misplaced],
        )
        .await;
        let (config, package) = resuming_client(server, dir.path(), &artifact);
        let err =
            download_and_verify_patiently(&package, &config, &staging, &Progress::default(), SHORT)
                .await
                .expect_err("a 206 that does not continue the file");
        assert!(err.contains("does not continue"), "{err}");
        assert_eq!(staged_files(&staging), Vec::<PathBuf>::new());
    }

    /// A resume answered by a refusal ends the attempt at once with the refusal's own reason, not
    /// as one more broken link: a redirect off the Server's origin, a redirect past the limit, a
    /// `503` without a `Retry-After`. No staging file is left.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn a_refused_resume_ends_the_attempt_with_its_reason() {
        let artifact = resumed_artifact();
        for (answer, requests, reason) in [
            (
                Answer::Redirect("http://127.0.0.1:1/file"),
                2,
                "refusing a download from",
            ),
            (Answer::Redirect("/file"), 7, "redirected more than 5 times"),
            (Answer::Unavailable, 2, "answered 503"),
        ] {
            let (server, ranges) = flaky(
                artifact.clone(),
                std::iter::once(Answer::Cut(100_000))
                    .chain(std::iter::repeat_n(answer, 20))
                    .collect(),
            )
            .await;
            let dir = tempfile::tempdir().expect("tempdir");
            let staging = dir.path().join("packages");
            let (config, package) = resuming_client(server, dir.path(), &artifact);
            let err = download_and_verify_patiently(
                &package,
                &config,
                &staging,
                &Progress::default(),
                SHORT,
            )
            .await
            .expect_err("a refused resume");
            assert!(err.contains(reason), "{reason}: {err}");
            assert!(!err.contains("resumes"), "{reason}: {err}");
            assert_eq!(ranges.lock().expect("ranges").len(), requests, "{reason}");
            assert_eq!(staged_files(&staging), Vec::<PathBuf>::new());
        }
    }

    /// A [`Receiver`] that keeps no rule of its own, and records the sizes its answers named.
    #[derive(Default)]
    struct Recorded {
        sizes: Vec<Option<u64>>,
    }

    impl Receiver for Recorded {
        type Error = String;
        type Slot = ();

        async fn slot(&self) -> Result<(), String> {
            Ok(())
        }

        fn refused(&self, url: &str, status: reqwest::StatusCode) -> String {
            format!("{url} answered {status}")
        }

        fn failed(&self, why: String) -> String {
            why
        }

        async fn answered(&mut self, size: Option<u64>) -> Result<(), String> {
            self.sizes.push(size);
            Ok(())
        }

        fn received(&mut self, _len: u64, _held: u64) -> Result<(), String> {
            Ok(())
        }
    }

    /// The one loop that the Client's download and the Gateway's fetch both run ends each answer
    /// to a resume as decided. A refusal, a `206` that does not continue the bytes held, and a
    /// `416` end the attempt with their own reason and ask nothing more. A `200` restarts the
    /// file, which then ends whole.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test]
    async fn the_one_loop_ends_each_answer_to_a_resume_as_decided() {
        let artifact = resumed_artifact();
        let size = Some(artifact.len() as u64);
        for (answer, ended) in [
            (
                Answer::Redirect("http://127.0.0.1:1/file"),
                Err("refusing a download from"),
            ),
            (Answer::Misplaced, Err("does not continue")),
            (Answer::Unsatisfiable, Err("answered 416")),
            (Answer::Whole, Ok(vec![size, size])),
        ] {
            let (server, ranges) =
                flaky(artifact.clone(), vec![Answer::Cut(100_000), answer]).await;
            let (origin, client) = origin_for(&format!("ws://{server}/v1/opamp"));
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("staged");
            let mut recorded = Recorded::default();
            let fetched = Resuming {
                origin: &origin,
                client: &client,
                url: &format!("http://{server}/file"),
                headers: &[],
                patience: SHORT,
            }
            .fetch(&path, &mut recorded)
            .await;
            assert_eq!(
                *ranges.lock().expect("ranges"),
                vec![None, Some("bytes=100000-".to_string())],
                "{ended:?}"
            );
            match ended {
                Err(reason) => {
                    let err = fetched.expect_err(reason);
                    assert!(err.contains(reason), "{reason}: {err}");
                    assert!(!err.contains("resumes"), "{reason}: {err}");
                    assert_eq!(
                        recorded.sizes,
                        vec![size],
                        "{reason}: the receiver never took the answer that ended the attempt"
                    );
                }
                Ok(sizes) => {
                    fetched.expect("restarted");
                    assert_eq!(recorded.sizes, sizes);
                    assert!(std::fs::read(&path).expect("staged") == artifact);
                }
            }
        }
    }

    /// The bound of the slow-origin tests: 30 s of asking, and waits of a second at most.
    const BOUND: Patience = Patience {
        per_wait: std::time::Duration::from_secs(1),
        total: std::time::Duration::from_secs(30),
    };

    /// An artifact of `len` bytes, offered signed to a Client whose Server origin is the slow
    /// origin answering by `answers`. Returns what the download ended with, the `Range` of each
    /// request, and whatever the staging directory holds after it.
    async fn download_slowly(
        len: u32,
        answers: Vec<super::slow_origin::Slow>,
    ) -> (Result<Vec<u8>, String>, Vec<Option<String>>, Vec<PathBuf>) {
        super::slow_origin::tick();
        let artifact: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let (server, ranges) = super::slow_origin::serve(artifact.clone(), answers).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let staging = dir.path().join("packages");
        let (config, package) = resuming_client(server, dir.path(), &artifact);
        let ended =
            download_and_verify_patiently(&package, &config, &staging, &Progress::default(), BOUND)
                .await
                .map(|path| std::fs::read(path).expect("staged"));
        if let Ok(bytes) = &ended {
            assert!(*bytes == artifact, "the staged file is the artifact");
        }
        let ranges = ranges.lock().expect("ranges").clone();
        (ended, ranges, staged_files(&staging))
    }

    /// A body that keeps the pace for longer than the bound and then breaks still resumes, and the
    /// download completes: the receipt of a body does not count against the bound.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test(start_paused = true)]
    async fn a_download_that_transfers_past_the_bound_and_breaks_still_resumes() {
        use super::slow_origin::Slow;
        // 70 s of 96 KiB a second: past the 30 s bound and the 60 s grace, above the pace floor.
        let (ended, ranges, _) =
            download_slowly(8_000_000, vec![Slow::paced(96 * 1024, 70 * 96 * 1024)]).await;
        ended.expect("resumed past the bound and verified");
        assert_eq!(
            ranges,
            vec![None, Some(format!("bytes={}-", 70 * 96 * 1024))]
        );
    }

    /// The answers' first bytes and the backoffs add up past the bound: the next resume is not
    /// begun, and the attempt fails and leaves no file.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test(start_paused = true)]
    async fn waits_and_requests_past_the_bound_end_the_attempt() {
        use super::slow_origin::Slow;
        let late = Slow::late(std::time::Duration::from_secs(12), 10_000);
        let (ended, ranges, files) = download_slowly(300_000, vec![late; 10]).await;
        let err = ended.expect_err("asked past the bound");
        assert!(
            err.contains("broke off for longer than this Client waits"),
            "{err}"
        );
        assert_eq!(
            ranges.len(),
            3,
            "three answers of 12 s pass 30 s: {ranges:?}"
        );
        assert_eq!(files, Vec::<PathBuf>::new());
    }

    /// A body that stays below the pace floor past its grace is cut. The attempt fails without a
    /// resume and leaves no file.
    /// Verifies: PKG-resume-bound-counts-waits
    #[tokio::test(start_paused = true)]
    async fn a_download_below_the_pace_floor_fails_the_attempt_without_a_resume() {
        use super::slow_origin::Slow;
        // 16 KiB a second falls below 64 KiB a second past the grace at about 80 s.
        let (ended, ranges, files) =
            download_slowly(2_000_000, vec![Slow::paced(16 * 1024, usize::MAX)]).await;
        let err = ended.expect_err("cut for the pace");
        assert!(
            err.contains("sent the download slower than 64 KiB/s after its first minute"),
            "{err}"
        );
        assert!(!err.contains("resumes"), "{err}");
        assert_eq!(ranges, vec![None], "no resume was asked");
        assert_eq!(files, Vec::<PathBuf>::new());
    }

    /// A download goes to the Server's own origin and nowhere else — not another port, not
    /// plaintext, not another host (PKG-signed-packages-and-delivery §51).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_download_goes_only_to_the_servers_own_origin() {
        let config = ClientConfig {
            endpoint: "wss://fleet.example:4320/v1/opamp".to_string(),
            ..ClientConfig::default()
        };
        let origin = ServerOrigin::new(&config).expect("origin");
        let url = |u: &str| reqwest::Url::parse(u).expect("url");
        assert_eq!(
            origin.permit(&url(
                "https://fleet.example:4320/api/v1/packages/x/1/file?os=linux"
            )),
            Ok(())
        );
        for refused in [
            "https://fleet.example:4321/api/v1/packages/x/1/file",
            "http://fleet.example:4320/api/v1/packages/x/1/file",
            "https://mirror.example/releases/agent.tar.gz",
            "https://evil.example:4320/api/v1/packages/x/1/file",
        ] {
            assert!(origin.permit(&url(refused)).is_err(), "{refused}");
        }
    }

    /// A directory that cannot be narrowed is named with the system's error after it, as before
    /// `hivevm-nofollow` left that error to `source()`.
    #[test]
    fn a_private_dir_error_names_the_system_error() {
        let dir = Path::new("/staging");
        let restrict = hivevm_nofollow::PrivateDirError::Restrict {
            path: dir.to_path_buf(),
            error: std::io::Error::from_raw_os_error(1),
        };
        let system = std::io::Error::from_raw_os_error(1);
        assert_eq!(
            private_dir_error(dir, restrict),
            format!("cannot restrict /staging: {system}")
        );
        let create = hivevm_nofollow::PrivateDirError::Create {
            path: PathBuf::from("/"),
            error: std::io::Error::from_raw_os_error(1),
        };
        assert_eq!(
            private_dir_error(dir, create),
            format!("cannot create /staging: {system}")
        );
    }

    /// A CA that is no PEM names the client, the part and the PEM's own complaint.
    #[test]
    fn the_download_client_names_the_cause() {
        let tls = hivevm_tls::client::ClientTls {
            ca_pem: Some(b"not pem".to_vec()),
            identity: None,
            exempt: false,
        };
        let error = download_client(tls.clone(), None).expect_err("no CA in it");
        let pem = tls.rustls_config().expect_err("no CA in it");
        let pem = std::error::Error::source(&pem).expect("the PEM's error");
        let expected = match pem.source() {
            Some(cause) => format!("the download client: the CA: {pem}: {cause}"),
            None => format!("the download client: the CA: {pem}"),
        };
        assert_eq!(error, expected);
    }
}
