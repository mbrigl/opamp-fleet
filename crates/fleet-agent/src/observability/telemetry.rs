//! The Agent's own telemetry (CLT-agent-and-gateway-measures): OTLP/HTTP to the destinations the Server names.
//!
//! Three capabilities, one mechanism. `ReportsOwnMetrics`, `ReportsOwnTraces`, and `ReportsOwnLogs`
//! each mean "the Agent can report own <signal> to the destination specified by the Server via
//! `ConnectionSettingsOffers.own_*`" — so nothing here is configured in `supervisor.toml`, and with no
//! destination offered this module builds nothing and costs nothing.
//!
//! What "own" means here is what this Client can honestly observe: its own process, and the
//! Managed Processes it spawned and holds the pids of. It does **not** reach into a Collector's
//! internal telemetry the way upstream's supervisor does — CLT-plugins-act-through-the-core forbids this Client from
//! touching a Managed Process's configuration, and the specification's non-goal forbids inventing
//! an abstraction over it.
//!
//! The wire format is the standard's own implementation rather than a copy of its schema: the
//! exporters come from `opentelemetry-otlp` over HTTP with protobuf bodies, which is what the
//! Baseline's `destination_endpoint` requires, and the names come from
//! `opentelemetry-semantic-conventions` rather than string literals of this project's own.

use std::collections::HashMap;

use std::time::Duration;

use opamp::attributes::{
    string_value, HOST_ARCH, OS_DESCRIPTION, OS_TYPE, SERVICE_INSTANCE_NAME, SERVICE_NAME,
};
use opamp::proto::{AgentDescription, ConnectionSettingsOffers, TelemetryConnectionSettings};
use opentelemetry::metrics::MeterProvider as _;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry::KeyValue;
use opentelemetry_otlp::{
    LogExporter, MetricExporter, SpanExporter, WithExportConfig, WithHttpConfig,
};
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::trace::SdkTracerProvider;
use opentelemetry_sdk::Resource;
use tracing::{info, warn};

use crate::config::ClientConfig;

/// How often process metrics are sampled, and how often the exporter ships them.
///
/// The Baseline's recommendation for own metrics, taken as written: *"The Agent SHOULD periodically
/// report its metrics to the destination offered in the own_metrics field. The recommended
/// reporting interval is 10 seconds."*
///
/// One constant for both halves on purpose. What reaches the backend is only as fresh as the
/// sampling behind it: exporting every 10 s off a 30 s sample would ship each value three times and
/// turn a gauge series into a step function — a reporting interval in name only. The SDK's periodic
/// reader defaults to 60 s and must therefore be told this explicitly; leaving it at the default is
/// how the interval silently became six times the recommendation.
const SAMPLE_INTERVAL: Duration = Duration::from_secs(10);

/// How long one export may take before it is abandoned.
///
/// Nothing else on the export path bounds it. The SDK's `PeriodicReader` says so in its own
/// documentation — *"does **not** enforce a timeout for exports … If an export operation never
/// returns, `PeriodicReader` will **stop exporting new metrics**"* — and the batch processors
/// behind traces and logs block on their export the same way, then drop records once their queue
/// fills. `opentelemetry-otlp` resolves a timeout but applies it only to the HTTP client it builds
/// itself; the one handed to it through `with_http_client` keeps whatever bound it was built with,
/// and `reqwest`'s default is none. A destination that stops answering rather than refusing — a
/// host asleep, a NAT that dropped the mapping, a network gone dark — therefore left the exporter
/// thread blocked on a socket that never closes, and own telemetry stayed dead until this Client
/// was restarted. That is the failure this bound exists for: refusal already recovers by itself,
/// since OTLP/HTTP is a fresh request per interval and the next one simply succeeds.
///
/// Half the reporting interval, so a stalled export gives up in time for the next one to be tried
/// on schedule. A bound at the interval would have every cycle finish late, and the reader answers
/// a late export by running the next one immediately — the stall would turn into a queue.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(SAMPLE_INTERVAL.as_secs() / 2);

/// The instrumentation scope every signal this Client emits is attributed to.
const SCOPE: &str = "opamp-fleet-client";

/// The non-identifying attributes the Resource carries beside what identifies the Agent — named
/// one by one rather than taken as a bag.
///
/// **Why a list and not "everything non-identifying".** That bag also holds `host.ip`, `host.mac`
/// and whatever the operator wrote under `[attributes]` in `supervisor.toml`. CLT-agent-and-gateway-measures says out loud
/// that the Resource is what leaves the host for a destination the *Server* named, so widening this
/// to the whole bag is a decision about what gets sent somewhere else — naming what describes the
/// platform is not.
///
/// - `service.instance.name` is non-identifying only because the Baseline has no key for a human
///   instance name and identity stays `service.instance.id` (CLT-agent-and-gateway-measures) — that is a statement about
///   *identity*, not about what the telemetry is worth carrying. Without it every series at the
///   receiving end is a uuid the operator cannot place against the fleet view they searched by.
/// - `os.type` and `host.arch` are the two halves this project calls a platform (PKG-signed-packages-and-delivery), and
///   `os.description` is the readable form of the first. They sit on the Resource rather than on
///   each sample because they are a property of the *host*: this Client samples its own process and
///   the Managed Processes it holds the pids of, so every Agent in one export runs on the machine
///   this Resource describes. Per-sample they would be a constant repeated on every data point.
///
/// Each is reported only where the description carries it — an absent attribute says "unknown",
/// where one carrying a placeholder would say something false.
const DESCRIPTIVE_ATTRIBUTES: [&str; 4] =
    [SERVICE_INSTANCE_NAME, OS_TYPE, HOST_ARCH, OS_DESCRIPTION];

/// The layer the `tracing` subscriber reserves for the OTLP bridge, so a destination that arrives
/// at runtime has somewhere to go (CLT-agent-and-gateway-measures).
///
/// A global, because the subscriber it belongs to is one: `tracing` has exactly one, installed
/// before anything is configured, and the bridge cannot be added to it afterwards without a slot
/// held open from the start. Nothing else here is global — the providers are owned.
type BridgeLayer = Option<
    opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge<
        SdkLoggerProvider,
        opentelemetry_sdk::logs::SdkLogger,
    >,
>;
static BRIDGE: std::sync::OnceLock<tracing_subscriber::reload::Handle<BridgeLayer, WithSpans>> =
    std::sync::OnceLock::new();

/// The second slot, for the span exporter (CLT-agent-and-gateway-measures). The appender above converts `tracing`
/// *events* and says so in its own documentation; this is what converts `tracing` *spans*, and
/// without it the `own_traces` exporter has nothing to export.
///
/// Two slots rather than one, because the two destinations are independent: an offer may name
/// traces and not logs, or withdraw one and keep the other (CLT-agent-and-gateway-measures).
///
/// Public because `main` builds the slot and has to name what it holds — the subscriber is
/// installed there, long before this module has anything to put in it.
pub type SpanLayer = Option<
    tracing_opentelemetry::OpenTelemetryLayer<
        tracing_subscriber::Registry,
        opentelemetry_sdk::trace::SdkTracer,
    >,
>;

/// The subscriber the *log* slot sits on: the registry with the span slot already added.
///
/// The span slot goes on first so the layer inside it is typed for the bare `Registry` rather than
/// for a stack of layers. The order is otherwise immaterial — the filter that governs both is a
/// layer of the same subscriber, so neither slot filters the other.
pub type WithSpans = tracing_subscriber::layer::Layered<
    tracing_subscriber::reload::Layer<SpanLayer, tracing_subscriber::Registry>,
    tracing_subscriber::Registry,
>;

static SPANS: std::sync::OnceLock<
    tracing_subscriber::reload::Handle<SpanLayer, tracing_subscriber::Registry>,
> = std::sync::OnceLock::new();

/// Hands this module the slot the subscriber reserved. Called once, from the binary's startup.
pub fn hold_log_bridge(handle: tracing_subscriber::reload::Handle<BridgeLayer, WithSpans>) {
    let _ = BRIDGE.set(handle);
}

/// The same, for the span slot (CLT-agent-and-gateway-measures).
pub fn hold_span_layer(
    handle: tracing_subscriber::reload::Handle<SpanLayer, tracing_subscriber::Registry>,
) {
    let _ = SPANS.set(handle);
}

fn set_spans(provider: Option<&SdkTracerProvider>) {
    let Some(handle) = SPANS.get() else {
        return;
    };
    let layer =
        provider.map(|provider| tracing_opentelemetry::layer().with_tracer(provider.tracer(SCOPE)));
    if let Err(e) = handle.modify(|slot| *slot = layer) {
        warn!(error = %e, "cannot install the OTLP span layer");
    }
}

pub use crate::observability::span::{failed, succeeded, STATUS_CODE, STATUS_DESCRIPTION};

/// The trace the operation in force belongs to, as the two hex ids that identify it — or `None`
/// when nothing is being traced, which is every run with no destination offered.
///
/// Exists so a caller can persist a trace across something a span cannot survive: the self-update's
/// restart (CLT-agent-and-gateway-measures §27), where the process that stages a version is not the process that
/// commits or rolls back one. The OpenTelemetry types stay here; what leaves this module is two
/// strings.
#[must_use]
pub fn current_trace() -> Option<(String, String)> {
    use opentelemetry::trace::TraceContextExt as _;
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;
    let context = tracing::Span::current().context();
    let span = context.span();
    let context = span.span_context();
    context.is_valid().then(|| {
        (
            context.trace_id().to_string(),
            context.span_id().to_string(),
        )
    })
}

/// Makes `span` a continuation of the trace [`current_trace`] returned in an earlier process.
///
/// The parent is marked **remote**, which is what it is: the span it names ended with a process
/// that is gone. Ids that do not parse are ignored rather than reported — they come from a file an
/// older version wrote, and a trace is not worth failing an update over.
pub fn continue_trace(span: &tracing::Span, trace_id: &str, span_id: &str) {
    use opentelemetry::trace::{SpanContext, SpanId, TraceContextExt as _, TraceFlags, TraceId};
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;
    let (Ok(trace_id), Ok(span_id)) = (TraceId::from_hex(trace_id), SpanId::from_hex(span_id))
    else {
        return;
    };
    let parent = SpanContext::new(
        trace_id,
        span_id,
        TraceFlags::SAMPLED,
        true,
        opentelemetry::trace::TraceState::default(),
    );
    // The error case is "there is no such span to give a parent to" — a closed span, or a run with
    // no subscriber interested in it. Nothing to report: this whole function is best-effort
    // decoration on an update that proceeds either way.
    let _ = span.set_parent(opentelemetry::Context::new().with_remote_span_context(parent));
}

fn set_bridge(provider: Option<&SdkLoggerProvider>) {
    let Some(handle) = BRIDGE.get() else {
        return;
    };
    let layer = provider.map(|provider| {
        opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge::new(provider)
    });
    if let Err(e) = handle.modify(|slot| *slot = layer) {
        warn!(error = %e, "cannot install the OTLP log bridge");
    }
}

pub use crate::engine::SamplingTarget;

/// The names of the events this Client counts (CLT-agent-and-gateway-measures §15). No semantic
/// convention covers an agent supervisor's events, so they are this project's vocabulary, under a
/// namespace of its own, as the operation span names are.
const RESTARTS: &str = "opamp_fleet.agent.restarts";
const APPLY_DURATION: &str = "opamp_fleet.apply.duration";
const SELF_UPDATE_RESULTS: &str = "opamp_fleet.self_update.results";
const CONNECTION_UP: &str = "opamp_fleet.connection.up";
const CONNECTION_RECONNECTS: &str = "opamp_fleet.connection.reconnects";
/// A panic of the Client, counted by the run after it (CLT-panic-reported-after-restart §2).
const PANICS: &str = "opamp_fleet.client.panics";
/// What a Gateway and a package download count (CLT-agent-and-gateway-measures §16),
/// under the same namespace.
const GATEWAY_CONNECTIONS: &str = "opamp_fleet.gateway.connections";
const GATEWAY_REFUSALS: &str = "opamp_fleet.gateway.refusals";
const GATEWAY_DOWNLOADS: &str = "opamp_fleet.gateway.downloads";
/// The bytes a Gateway's package cache holds, and its bound (CLT-gateway-cache-size-measured).
const GATEWAY_CACHE_SIZE: &str = "opamp_fleet.gateway.cache.size";
const GATEWAY_CACHE_LIMIT: &str = "opamp_fleet.gateway.cache.limit";
const DOWNLOAD_DURATION: &str = "opamp_fleet.package.download.duration";
const DOWNLOAD_SIZE: &str = "opamp_fleet.package.download.size";
/// The seconds left on each certificate the Client presents (CLT-certificate-expiry-measured §1).
const CERTIFICATE_REMAINING: &str = "opamp_fleet.certificate.remaining";

/// Who a per-Agent event is about: the three names a sample carries too, for the same reason
/// (see [`SamplingTarget`]).
#[derive(Debug, Clone, Copy)]
pub struct AgentIds<'a> {
    pub uid: &'a str,
    pub instance_name: &'a str,
    pub service_name: &'a str,
}

impl AgentIds<'_> {
    fn attributes(&self) -> [KeyValue; 3] {
        [
            KeyValue::new(
                opentelemetry_semantic_conventions::attribute::SERVICE_INSTANCE_ID,
                self.uid.to_string(),
            ),
            KeyValue::new(SERVICE_INSTANCE_NAME, self.instance_name.to_string()),
            KeyValue::new(SERVICE_NAME, self.service_name.to_string()),
        ]
    }
}

pub use crate::supervisor::ports::ApplyKind;

/// How a self-update ended, as the process that learns it counts it
/// (CLT-agent-and-gateway-measures §15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateResult {
    /// The new version committed itself.
    Committed,
    /// The new version did not stay up and the previous one is back.
    RolledBack,
    /// The new version never took over.
    Failed,
}

impl UpdateResult {
    fn name(self) -> &'static str {
        match self {
            UpdateResult::Committed => "committed",
            UpdateResult::RolledBack => "rolled_back",
            UpdateResult::Failed => "failed",
        }
    }
}

/// Why a Gateway refused what a downstream peer sent
/// (CLT-agent-and-gateway-measures §18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Past the host's rate limit.
    RateLimit,
    /// A certificate the Server's revocation list names.
    Revoked,
    /// A report for an Agent bound to another host, or past the host's bindings.
    ForeignAgent,
    /// An enrolling peer's message that is not one plain enrolment request.
    Enrolment,
    /// A downstream connection past `[gateway] max_connections`
    /// (CLT-gateway-bounds-answered-downstreams §4).
    ConnectionCap,
    /// A downstream peer whose queue was full, and whose connection was ended
    /// (CLT-gateway-bounds-answered-downstreams §4).
    SlowReader,
}

impl Refusal {
    const ALL: [Refusal; 6] = [
        Refusal::RateLimit,
        Refusal::Revoked,
        Refusal::ForeignAgent,
        Refusal::Enrolment,
        Refusal::ConnectionCap,
        Refusal::SlowReader,
    ];

    /// The value of the `refusal.reason` attribute.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Refusal::RateLimit => "rate_limit",
            Refusal::Revoked => "revoked",
            Refusal::ForeignAgent => "foreign_agent",
            Refusal::Enrolment => "enrolment",
            Refusal::ConnectionCap => "connection_cap",
            Refusal::SlowReader => "slow_reader",
        }
    }
}

/// How a Gateway's download route answered (CLT-agent-and-gateway-measures §19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadAnswer {
    /// A held artifact was sent, whole with `200` or its rest with `206`.
    Served,
    /// `503` while the artifact is fetched.
    Fetching,
    /// Any other answer: a `404` for what was not offered to that host through this Gateway or
    /// for a held artifact it cannot read, and a `416` for a range past the artifact's end.
    Refused,
}

impl DownloadAnswer {
    const ALL: [DownloadAnswer; 3] = [
        DownloadAnswer::Served,
        DownloadAnswer::Fetching,
        DownloadAnswer::Refused,
    ];

    /// The value of the `download.result` attribute.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            DownloadAnswer::Served => "served",
            DownloadAnswer::Fetching => "fetching",
            DownloadAnswer::Refused => "refused",
        }
    }
}

/// How full a Gateway's package cache is, read when the reader collects
/// (CLT-gateway-cache-size-measured).
pub trait CacheFill: Send + Sync {
    /// The bytes of the artifacts the cache holds, summed now.
    fn held_bytes(&self) -> u64;
    /// The cache's bound, `[gateway] package_cache_bytes`.
    fn limit_bytes(&self) -> u64;
}

/// What a Gateway counts (CLT-agent-and-gateway-measures), as running totals.
///
/// Plain atomics, not instruments: the Gateway counts on every connection and message whether a
/// metrics destination is in force or not, and the instruments read the totals when the reader
/// collects. One per process in production, [`GATEWAY`]; a test hands its Gateway one of its own.
/// Nothing is reported for a Client that runs no Gateway, since only [`arm`](Self::arm) makes the
/// totals observable.
#[derive(Debug)]
pub struct GatewayCounts {
    armed: std::sync::atomic::AtomicBool,
    connections: std::sync::atomic::AtomicI64,
    refusals: [std::sync::atomic::AtomicU64; Refusal::ALL.len()],
    answers: [std::sync::atomic::AtomicU64; 3],
    /// The Gateway's package cache, once one is open; weak, so the measure keeps no cache alive.
    cache: std::sync::RwLock<Option<std::sync::Weak<dyn CacheFill>>>,
}

impl GatewayCounts {
    /// Totals at zero, not yet armed.
    #[must_use]
    #[allow(clippy::declare_interior_mutable_const)]
    pub const fn new() -> Self {
        const ZERO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        GatewayCounts {
            armed: std::sync::atomic::AtomicBool::new(false),
            connections: std::sync::atomic::AtomicI64::new(0),
            refusals: [ZERO; Refusal::ALL.len()],
            answers: [ZERO; 3],
            cache: std::sync::RwLock::new(None),
        }
    }

    /// A Gateway runs in this process: its totals are reported from now on.
    pub fn arm(&self) {
        self.armed.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn armed(&self) -> bool {
        self.armed.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The Gateway's package cache is open: its size and bound are reported from now on
    /// (CLT-gateway-cache-size-measured).
    pub fn watch_cache<C: CacheFill + 'static>(&self, cache: &std::sync::Arc<C>) {
        let weak: std::sync::Weak<C> = std::sync::Arc::downgrade(cache);
        *self
            .cache
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(weak);
    }

    /// The cache watched, while it lives.
    fn cache(&self) -> Option<std::sync::Arc<dyn CacheFill>> {
        self.cache
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
    }

    /// A downstream connection was accepted; it counts until the returned guard drops
    /// (CLT-agent-and-gateway-measures §17).
    #[must_use]
    pub fn opened(&'static self) -> OpenConnection {
        self.connections
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        OpenConnection(self)
    }

    /// Counts one refusal by its reason (CLT-agent-and-gateway-measures §18).
    pub fn refused(&self, why: Refusal) {
        self.refusals[why as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Counts one answer of the download route by its result
    /// (CLT-agent-and-gateway-measures §19).
    pub fn answered(&self, answer: DownloadAnswer) {
        self.answers[answer as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// The downstream connections open now.
    #[must_use]
    pub fn connections(&self) -> i64 {
        self.connections.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The refusals counted for `why` so far.
    #[must_use]
    pub fn refusals(&self, why: Refusal) -> u64 {
        self.refusals[why as usize].load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The answers counted for `answer` so far.
    #[must_use]
    pub fn answers(&self, answer: DownloadAnswer) -> u64 {
        self.answers[answer as usize].load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Default for GatewayCounts {
    fn default() -> Self {
        GatewayCounts::new()
    }
}

/// One open downstream connection of a Gateway, counted until it drops, whichever side ended it
/// (CLT-agent-and-gateway-measures §17).
#[derive(Debug)]
pub struct OpenConnection(&'static GatewayCounts);

impl Drop for OpenConnection {
    fn drop(&mut self) {
        self.0
            .connections
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The Gateway's totals of this process (CLT-agent-and-gateway-measures).
pub static GATEWAY: GatewayCounts = GatewayCounts::new();

/// Which certificate a kept validity belongs to (CLT-certificate-expiry-measured §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateRole {
    /// The certificate the Client presents upstream, issued or provisioned.
    Client,
    /// The certificate a Gateway serves downstream.
    Gateway,
}

impl CertificateRole {
    const ALL: [CertificateRole; 2] = [CertificateRole::Client, CertificateRole::Gateway];

    /// The value of the `certificate.role` attribute.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            CertificateRole::Client => "client",
            CertificateRole::Gateway => "gateway",
        }
    }
}

/// A certificate's validity, in seconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Validity {
    pub not_before: i64,
    pub not_after: i64,
}

/// The validity of each certificate the Client presents, read when the certificate is loaded or
/// accepted and kept here, so a reading reads no file (CLT-certificate-expiry-measured §3).
///
/// One per process in production, [`CERTIFICATES`]; a test keeps its own. A role nothing has kept
/// reports no point.
#[derive(Debug)]
pub struct CertificateEnds {
    kept: [std::sync::Mutex<Option<Validity>>; CertificateRole::ALL.len()],
}

impl CertificateEnds {
    /// Nothing kept yet.
    #[must_use]
    pub const fn new() -> Self {
        CertificateEnds {
            kept: [std::sync::Mutex::new(None), std::sync::Mutex::new(None)],
        }
    }

    fn slot(&self, role: CertificateRole) -> std::sync::MutexGuard<'_, Option<Validity>> {
        self.kept[role as usize]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keeps `validity` for `role`, replacing what was kept, and returns what it replaced.
    pub fn keep(&self, role: CertificateRole, validity: Validity) -> Option<Validity> {
        self.slot(role).replace(validity)
    }

    /// Drops what is kept for `role`: a Client that no longer runs a Gateway reports no point for it.
    pub fn forget(&self, role: CertificateRole) {
        self.slot(role).take();
    }

    /// What is kept for `role`.
    #[must_use]
    pub fn kept(&self, role: CertificateRole) -> Option<Validity> {
        *self.slot(role)
    }
}

impl Default for CertificateEnds {
    fn default() -> Self {
        CertificateEnds::new()
    }
}

/// The certificates' validities of this process (CLT-certificate-expiry-measured).
pub static CERTIFICATES: CertificateEnds = CertificateEnds::new();

/// The current time in seconds since the Unix epoch, as a certificate's validity counts it.
#[must_use]
pub fn unix_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// The gauge of the seconds left on each certificate kept in `ends`: its end minus the time of the
/// reading, negative once it has ended (CLT-certificate-expiry-measured §1, §2).
fn certificate_instrument(
    meter: &opentelemetry::metrics::Meter,
    ends: &'static CertificateEnds,
) -> opentelemetry::metrics::ObservableGauge<i64> {
    meter
        .i64_observable_gauge(CERTIFICATE_REMAINING)
        .with_unit("s")
        .with_description("The seconds until the end of a certificate the Client presents")
        .with_callback(move |observer| {
            let now = unix_seconds();
            for role in CertificateRole::ALL {
                if let Some(validity) = ends.kept(role) {
                    observer.observe(
                        validity.not_after.saturating_sub(now),
                        &[KeyValue::new("certificate.role", role.name())],
                    );
                }
            }
        })
        .build()
}

/// The instruments of the counted events, built from the meter provider in force and dropped with
/// it.
struct Instruments {
    restarts: opentelemetry::metrics::Counter<u64>,
    apply: opentelemetry::metrics::Histogram<f64>,
    self_update: opentelemetry::metrics::Counter<u64>,
    up: opentelemetry::metrics::Gauge<u64>,
    reconnects: opentelemetry::metrics::Counter<u64>,
    panics: opentelemetry::metrics::Counter<u64>,
    download_duration: opentelemetry::metrics::Histogram<f64>,
    download_size: opentelemetry::metrics::Counter<u64>,
    /// Observed from [`GATEWAY`] when the reader collects; held so they live as long as the rest.
    _gateway: (
        opentelemetry::metrics::ObservableUpDownCounter<i64>,
        opentelemetry::metrics::ObservableCounter<u64>,
        opentelemetry::metrics::ObservableCounter<u64>,
    ),
    /// Observed from [`GATEWAY`]'s cache when the reader collects (CLT-gateway-cache-size-measured).
    _cache: (
        opentelemetry::metrics::ObservableGauge<u64>,
        opentelemetry::metrics::ObservableGauge<u64>,
    ),
    /// Observed from [`CERTIFICATES`] when the reader collects (CLT-certificate-expiry-measured).
    _certificates: opentelemetry::metrics::ObservableGauge<i64>,
}

impl Instruments {
    fn new(provider: &SdkMeterProvider) -> Self {
        let meter = provider.meter(SCOPE);
        Instruments {
            restarts: meter
                .u64_counter(RESTARTS)
                .with_unit("{restart}")
                .with_description("Starts of a Managed Process after its Supervisor's first")
                .build(),
            apply: meter
                .f64_histogram(APPLY_DURATION)
                .with_unit("s")
                .with_description(
                    "From the hand-over of a configuration or a package to a Supervisor to the \
                     result it reports",
                )
                .build(),
            self_update: meter
                .u64_counter(SELF_UPDATE_RESULTS)
                .with_unit("{update}")
                .with_description("Self-updates of the Client, by how they ended")
                .build(),
            up: meter
                .u64_gauge(CONNECTION_UP)
                .with_unit("1")
                .with_description("1 while the Client hears from the Server, 0 otherwise")
                .build(),
            reconnects: meter
                .u64_counter(CONNECTION_RECONNECTS)
                .with_unit("{connection}")
                .with_description("The connection to the Server coming up again after it was down")
                .build(),
            panics: meter
                .u64_counter(PANICS)
                .with_unit("{panic}")
                .with_description("Panics of the Client, counted by the run after each")
                .build(),
            download_duration: meter
                .f64_histogram(DOWNLOAD_DURATION)
                .with_unit("s")
                .with_description(
                    "From a package download's first request to its verified artifact or its failure",
                )
                .build(),
            download_size: meter
                .u64_counter(DOWNLOAD_SIZE)
                .with_unit("By")
                .with_description("The bytes a package download received")
                .build(),
            _gateway: gateway_instruments(&meter, &GATEWAY),
            _cache: cache_instruments(&meter, &GATEWAY),
            _certificates: certificate_instrument(&meter, &CERTIFICATES),
        }
    }
}

/// The Gateway's three instruments, observing `counts` while a Gateway runs
/// (CLT-agent-and-gateway-measures §16).
fn gateway_instruments(
    meter: &opentelemetry::metrics::Meter,
    counts: &'static GatewayCounts,
) -> (
    opentelemetry::metrics::ObservableUpDownCounter<i64>,
    opentelemetry::metrics::ObservableCounter<u64>,
    opentelemetry::metrics::ObservableCounter<u64>,
) {
    (
        meter
            .i64_observable_up_down_counter(GATEWAY_CONNECTIONS)
            .with_unit("{connection}")
            .with_description("The downstream connections a Gateway holds open")
            .with_callback(move |observer| {
                if counts.armed() {
                    observer.observe(counts.connections(), &[]);
                }
            })
            .build(),
        meter
            .u64_observable_counter(GATEWAY_REFUSALS)
            .with_unit("{refusal}")
            .with_description("What a Gateway refused a downstream peer, by reason")
            .with_callback(move |observer| {
                if counts.armed() {
                    for why in Refusal::ALL {
                        observer.observe(
                            counts.refusals(why),
                            &[KeyValue::new("refusal.reason", why.name())],
                        );
                    }
                }
            })
            .build(),
        meter
            .u64_observable_counter(GATEWAY_DOWNLOADS)
            .with_unit("{request}")
            .with_description("The answers of a Gateway's download route, by result")
            .with_callback(move |observer| {
                if counts.armed() {
                    for answer in DownloadAnswer::ALL {
                        observer.observe(
                            counts.answers(answer),
                            &[KeyValue::new("download.result", answer.name())],
                        );
                    }
                }
            })
            .build(),
    )
}

/// The two gauges of a Gateway's package cache, observing the cache `counts` watches: none while
/// no cache is open (CLT-gateway-cache-size-measured).
fn cache_instruments(
    meter: &opentelemetry::metrics::Meter,
    counts: &'static GatewayCounts,
) -> (
    opentelemetry::metrics::ObservableGauge<u64>,
    opentelemetry::metrics::ObservableGauge<u64>,
) {
    (
        meter
            .u64_observable_gauge(GATEWAY_CACHE_SIZE)
            .with_unit("By")
            .with_description("The bytes a Gateway's package cache holds")
            .with_callback(move |observer| {
                if let Some(cache) = counts.cache() {
                    observer.observe(cache.held_bytes(), &[]);
                }
            })
            .build(),
        meter
            .u64_observable_gauge(GATEWAY_CACHE_LIMIT)
            .with_unit("By")
            .with_description("The bound of a Gateway's package cache")
            .with_callback(move |observer| {
                if let Some(cache) = counts.cache() {
                    observer.observe(cache.limit_bytes(), &[]);
                }
            })
            .build(),
    )
}

/// The counted events' state: the instruments in force, a self-update result that waits for them,
/// and the connection's state, which outlives any one destination.
///
/// One per process, like the `tracing` slots: an event is counted where it happens, deep in the
/// Engine, the transport or the update, and none of them holds the [`Telemetry`]. With no metrics
/// destination, counting one is a look at an empty slot (CLT-agent-and-gateway-measures §15).
struct Counted {
    instruments: std::sync::RwLock<Option<Instruments>>,
    /// A self-update's result is learnt as the process starts, before any destination is in force,
    /// so it waits here for one (CLT-agent-and-gateway-measures §15).
    held: std::sync::Mutex<Vec<UpdateResult>>,
    /// A panic is learnt as the next run starts, so it waits for a destination too
    /// (CLT-panic-reported-after-restart §2).
    held_panics: std::sync::atomic::AtomicU64,
    up: std::sync::atomic::AtomicBool,
    /// Whether the connection has been up yet: coming up again after that is a reconnect.
    ever_up: std::sync::atomic::AtomicBool,
}

impl Counted {
    const fn new() -> Self {
        Counted {
            instruments: std::sync::RwLock::new(None),
            held: std::sync::Mutex::new(Vec::new()),
            held_panics: std::sync::atomic::AtomicU64::new(0),
            up: std::sync::atomic::AtomicBool::new(false),
            ever_up: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn with(&self, record: impl FnOnce(&Instruments)) {
        let instruments = self
            .instruments
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(instruments) = instruments.as_ref() {
            record(instruments);
        }
    }

    /// Puts `instruments` in force, or takes them out, and counts what waited for them.
    fn install(&self, instruments: Option<Instruments>) {
        let mut slot = self
            .instruments
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(instruments) = &instruments {
            let held = std::mem::take(
                &mut *self
                    .held
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            for result in held {
                instruments
                    .self_update
                    .add(1, &[KeyValue::new("update.outcome", result.name())]);
            }
            let panics = self
                .held_panics
                .swap(0, std::sync::atomic::Ordering::Relaxed);
            if panics > 0 {
                instruments.panics.add(panics, &[]);
            }
        }
        *slot = instruments;
    }

    fn restart(&self, agent: AgentIds<'_>, cause: &'static str) {
        self.with(|i| {
            let [a, b, c] = agent.attributes();
            i.restarts
                .add(1, &[a, b, c, KeyValue::new("restart.cause", cause)]);
        });
    }

    fn apply(&self, agent: AgentIds<'_>, kind: ApplyKind, ok: bool, took: Duration) {
        self.with(|i| {
            let [a, b, c] = agent.attributes();
            i.apply.record(
                took.as_secs_f64(),
                &[
                    a,
                    b,
                    c,
                    KeyValue::new("apply.kind", kind.name()),
                    KeyValue::new("apply.outcome", if ok { "ok" } else { "failed" }),
                ],
            );
        });
    }

    fn download(&self, agent: AgentIds<'_>, ok: bool, took: Duration, bytes: u64) {
        self.with(|i| {
            let [a, b, c] = agent.attributes();
            i.download_size
                .add(bytes, &[a.clone(), b.clone(), c.clone()]);
            i.download_duration.record(
                took.as_secs_f64(),
                &[
                    a,
                    b,
                    c,
                    KeyValue::new("download.outcome", if ok { "ok" } else { "failed" }),
                ],
            );
        });
    }

    fn self_update(&self, result: UpdateResult) {
        let instruments = self
            .instruments
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match instruments.as_ref() {
            Some(i) => i
                .self_update
                .add(1, &[KeyValue::new("update.outcome", result.name())]),
            None => self
                .held
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(result),
        }
    }

    /// Counts a panic of an earlier run, held until a destination is in force.
    fn panic(&self) {
        let instruments = self
            .instruments
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match instruments.as_ref() {
            Some(i) => i.panics.add(1, &[]),
            None => {
                self.held_panics
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    /// The connection's state, and a reconnect where it comes up again after it was down: the same
    /// on a WebSocket, whose connection ends, and on plain HTTP, whose exchange fails.
    fn set_up(&self, up: bool) {
        use std::sync::atomic::Ordering;
        let was = self.up.swap(up, Ordering::Relaxed);
        let reconnect = up && !was && self.ever_up.swap(true, Ordering::Relaxed);
        self.with(|i| {
            i.up.record(u64::from(up), &[]);
            if reconnect {
                i.reconnects.add(1, &[]);
            }
        });
    }

    /// Records the connection's state again, so a destination put in force after it changed still
    /// learns it.
    fn sample(&self) {
        let up = self.up.load(std::sync::atomic::Ordering::Relaxed);
        self.with(|i| i.up.record(u64::from(up), &[]));
    }
}

static COUNTED: Counted = Counted::new();

/// Records what was measured of an Agent: a restart by its cause, an apply by its kind, outcome and
/// duration (CLT-agent-and-gateway-measures §15), or a package download by its outcome, duration
/// and size (CLT-agent-and-gateway-measures §20).
pub fn record(measured: &crate::engine::Measured) {
    let agent = AgentIds {
        uid: &measured.uid,
        instance_name: &measured.instance_name,
        service_name: &measured.service_name,
    };
    match measured.measure {
        crate::supervisor::ports::Measure::Restarted(cause) => COUNTED.restart(agent, cause.name()),
        crate::supervisor::ports::Measure::Applied { kind, ok, took } => {
            COUNTED.apply(agent, kind, ok, took);
        }
        crate::supervisor::ports::Measure::Downloaded { ok, took, bytes } => {
            COUNTED.download(agent, ok, took, bytes);
        }
    }
}

/// Counts how a self-update ended, holding the count until a metrics destination is in force
/// (CLT-agent-and-gateway-measures §15).
pub fn count_self_update(result: UpdateResult) {
    COUNTED.self_update(result);
}

/// Counts a panic of an earlier run, holding the count until a metrics destination is in force
/// (CLT-panic-reported-after-restart §2).
pub fn count_panic() {
    COUNTED.panic();
}

/// Whether the Client hears from the Server: up on a reply, down when an exchange fails, a
/// connection ends or the run ends; up again after down is a reconnect
/// (CLT-agent-and-gateway-measures §15).
pub fn connection_up(up: bool) {
    COUNTED.set_up(up);
}

/// The providers currently in force, if any.
///
/// Held rather than left to the SDK's globals because the destination is not a startup decision: it
/// arrives from the Server and can change. Applying a new offer means building fresh providers and
/// shutting these down, which needs a handle on exactly what is running.
///
/// **Interior mutability, deliberately.** The exporters outlive a connection (CLT-agent-and-gateway-measures), so this is
/// owned by the runtime loop — but a destination is put in force from *inside* a transport, where
/// the offer's acknowledgement is composed (SEC-connection-settings-never-plaintext). Both the sampler arm of the runtime's
/// `select!` and the transport future it drives therefore hold this at once, which `&mut self`
/// cannot express. One `Mutex` gives both a shared borrow and costs nothing else: every method
/// under the lock is synchronous, so the guard is never held across an `.await` and no deadlock
/// class is introduced. An `Arc` would buy a clone nobody needs.
///
/// **Replacing a destination never waits on the old one.** Shutting a provider down flushes what it
/// holds, and an export to a destination that has gone silent takes its full timeout. `apply` runs
/// inside the transport, so the providers it replaces are detached at once and shut down on a
/// thread of their own; only [`Telemetry::shutdown`], on the way out, waits for every flush.
#[derive(Default)]
pub struct Telemetry {
    inner: std::sync::Mutex<Providers>,
}

#[derive(Default)]
struct Providers {
    meters: Option<SdkMeterProvider>,
    tracers: Option<SdkTracerProvider>,
    loggers: Option<SdkLoggerProvider>,
    /// What is in force, so an offer that repeats it rebuilds nothing.
    in_force: InForce,
    /// Providers an offer replaced, still flushing on a thread of their own.
    retiring: Vec<std::thread::JoinHandle<()>>,
}

/// Providers taken out of service, detached from `tracing`, waiting to be shut down.
#[derive(Default)]
struct Retired {
    meters: Option<SdkMeterProvider>,
    tracers: Option<SdkTracerProvider>,
    loggers: Option<SdkLoggerProvider>,
}

/// What an offer put in force, per signal: a digest of the whole offered settings. An offer that
/// repeats them rebuilds nothing. One that changes any part, a header or a certificate as well as
/// the endpoint, rebuilds the providers, since the offer is the whole truth about own telemetry
/// (CLT-agent-and-gateway-measures §34). A digest rather than a copy, because a header may carry a
/// token and a certificate a key (SEC-secrets-wiped-client-copies-locked).
///
/// A rebuild starts the cumulative counters again from zero, with a new start time. That holds for
/// a rotated header as it does for a moved endpoint. Rotations are rare, and a receiver reads the
/// new start time as a reset.
#[derive(Default, PartialEq, Eq, Clone)]
struct InForce {
    metrics: Option<[u8; 32]>,
    traces: Option<[u8; 32]>,
    logs: Option<[u8; 32]>,
}

impl Telemetry {
    pub fn new() -> Self {
        Telemetry::default()
    }

    /// The providers, recovering from a poisoned lock rather than propagating the panic: a thread
    /// that died mid-export must not take the Client down with it.
    fn providers(&self) -> std::sync::MutexGuard<'_, Providers> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Puts the offered destinations in force, replacing whatever was running.
    ///
    /// Returns the destinations it refused, if any, so the caller can report them rather than drop
    /// them silently — the same honesty the OpAMP settings get (SEC-admission-bootstrap-ca-optional).
    pub fn apply(
        &self,
        settings: &ConnectionSettingsOffers,
        description: &AgentDescription,
        config: &ClientConfig,
    ) -> Vec<String> {
        let wanted = InForce {
            metrics: digest_of(settings.own_metrics.as_ref()),
            traces: digest_of(settings.own_traces.as_ref()),
            logs: digest_of(settings.own_logs.as_ref()),
        };
        let mut this = self.providers();
        if wanted == this.in_force {
            return Vec::new();
        }

        let mut refused = Vec::new();
        let resource = resource(description);
        let retired = this.take();
        this.retire(retired);

        if let Some(settings) = offered(settings.own_metrics.as_ref()) {
            match check(settings, "own_metrics")
                .and_then(|()| metric_provider(settings, resource.clone(), config))
            {
                Ok(provider) => {
                    COUNTED.install(Some(Instruments::new(&provider)));
                    this.meters = Some(provider);
                }
                Err(e) => refused.push(e),
            }
        }
        if let Some(settings) = offered(settings.own_traces.as_ref()) {
            match check(settings, "own_traces")
                .and_then(|()| trace_provider(settings, resource.clone(), config))
            {
                Ok(provider) => {
                    opentelemetry::global::set_tracer_provider(provider.clone());
                    // The spans themselves come from this Client's `tracing` spans (CLT-agent-and-gateway-measures); the
                    // global provider above is for anything reaching the OpenTelemetry API
                    // directly, which nothing here does.
                    set_spans(Some(&provider));
                    this.tracers = Some(provider);
                }
                Err(e) => refused.push(e),
            }
        }
        if let Some(settings) = offered(settings.own_logs.as_ref()) {
            match check(settings, "own_logs")
                .and_then(|()| log_provider(settings, resource, config))
            {
                Ok(provider) => {
                    set_bridge(Some(&provider));
                    this.loggers = Some(provider);
                }
                Err(e) => refused.push(e),
            }
        }

        this.in_force = wanted;
        if this.any() {
            info!("reporting own telemetry to the destinations the Server offered");
        } else if refused.is_empty() {
            // Only a withdrawal reaches here (CLT-agent-and-gateway-measures): an offer that changes nothing returned
            // above, and one whose destinations were refused has something in `refused` to report.
            // An operator switching telemetry off from the fleet should see it land on the host.
            info!("the Server withdrew every own-telemetry destination; no longer reporting");
        }
        refused
    }

    /// Samples the process behind `target`'s pid and records it against that Agent's meter. A pid
    /// that has gone away records nothing — a Managed Process between restarts is not an error.
    pub fn sample(&self, system: &mut sysinfo::System, target: &SamplingTarget) {
        let this = self.providers();
        let Some(meters) = &this.meters else {
            return;
        };
        let pid = sysinfo::Pid::from_u32(target.pid);
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        let Some(process) = system.process(pid) else {
            return;
        };

        let meter = meters.meter(SCOPE);
        // Per Agent rather than left to the Resource: the Resource is the *Client's* identity
        // (`apply` is handed the self-Agent's description), so a Managed Process's series would
        // otherwise carry the Supervisor's uid, name and type. All three keys are restated here for
        // the same reason — one identifies the series, one makes it readable, and one says what the
        // Agent is. `service.name` in particular means two different things on the two levels: on
        // the Resource it is the Client's type (`supervisor`), here it is the sampled Agent's.
        let attributes = AgentIds {
            uid: &target.uid,
            instance_name: &target.instance_name,
            service_name: &target.service_name,
        }
        .attributes();
        // Gauges rather than counters: what is sampled is a level, and the exporter's periodic
        // reader is what turns a series of levels into a time series.
        meter
            .u64_gauge(opentelemetry_semantic_conventions::metric::PROCESS_MEMORY_USAGE)
            .with_unit("By")
            .build()
            .record(process.memory(), &attributes);
        meter
            .f64_gauge(opentelemetry_semantic_conventions::metric::PROCESS_CPU_UTILIZATION)
            .with_unit("1")
            .build()
            .record(f64::from(process.cpu_usage()) / 100.0, &attributes);
        meter
            .u64_gauge(opentelemetry_semantic_conventions::metric::PROCESS_UPTIME)
            .with_unit("s")
            .build()
            .record(process.run_time(), &attributes);
    }

    /// Records what the Client samples of itself beside its processes: the connection's state
    /// (CLT-agent-and-gateway-measures §15).
    pub fn sample_client(&self) {
        COUNTED.sample();
    }

    /// The interval between samples — the caller owns the timer, this owns the number.
    pub fn sample_interval(&self) -> Duration {
        SAMPLE_INTERVAL
    }

    /// Whether any destination is in force, so a caller can skip the sampling work entirely.
    pub fn reporting(&self) -> bool {
        self.providers().any()
    }

    /// Stops every provider in force and waits for each to flush what it holds — the ones in force
    /// and the ones an earlier offer replaced. Called on the way out; an exporter that cannot flush
    /// is logged, never fatal.
    pub fn shutdown(&self) {
        let (retired, retiring) = {
            let mut this = self.providers();
            (this.take(), std::mem::take(&mut this.retiring))
        };
        retired.shut_down();
        for handle in retiring {
            let _ = handle.join();
        }
    }
}

impl Providers {
    /// Whether any destination is in force.
    fn any(&self) -> bool {
        self.meters.is_some() || self.tracers.is_some() || self.loggers.is_some()
    }

    /// Takes every provider out of service at once. The span layer and the log bridge are detached
    /// here, before anything is shut down: a span opened or an event logged afterwards must not
    /// reach an exporter that is closing, which is how a flush deadlocks.
    fn take(&mut self) -> Retired {
        let retired = Retired {
            meters: self.meters.take(),
            tracers: self.tracers.take(),
            loggers: self.loggers.take(),
        };
        if retired.meters.is_some() {
            COUNTED.install(None);
        }
        if retired.tracers.is_some() {
            set_spans(None);
        }
        if retired.loggers.is_some() {
            set_bridge(None);
        }
        retired
    }

    /// Shuts `retired` down on a thread of its own, so the caller does not wait for its flush.
    /// Should no thread be had, it is shut down here instead: late, but not lost.
    fn retire(&mut self, retired: Retired) {
        self.retiring.retain(|handle| !handle.is_finished());
        if !retired.any() {
            return;
        }
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Some(retired)));
        let on_thread = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("telemetry-retire".to_string())
            .spawn(move || {
                let retired = on_thread
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(retired) = retired {
                    retired.shut_down();
                }
            });
        match spawned {
            Ok(handle) => self.retiring.push(handle),
            Err(e) => {
                warn!(error = %e, "no thread to retire the replaced exporters on; shutting them down here");
                let retired = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(retired) = retired {
                    retired.shut_down();
                }
            }
        }
    }
}

impl Retired {
    fn any(&self) -> bool {
        self.meters.is_some() || self.tracers.is_some() || self.loggers.is_some()
    }

    /// Shuts every provider down, flushing what each holds.
    fn shut_down(self) {
        if let Some(provider) = self.meters {
            if let Err(e) = provider.shutdown() {
                warn!(error = %e, "the metrics exporter did not shut down cleanly");
            }
        }
        if let Some(provider) = self.tracers {
            if let Err(e) = provider.shutdown() {
                warn!(error = %e, "the traces exporter did not shut down cleanly");
            }
        }
        if let Some(provider) = self.loggers {
            if let Err(e) = provider.shutdown() {
                warn!(error = %e, "the logs exporter did not shut down cleanly");
            }
        }
    }
}

/// The destination a field offers, if it offers one.
///
/// An endpoint offered **empty** is a withdrawal (CLT-agent-and-gateway-measures), not a malformed URL: the exporter for
/// that signal is shut down, nothing is built in its place, and nothing is reported about it. The
/// Server is saying stop, and stopping is not a failure to be handed back as one.
fn offered(settings: Option<&TelemetryConnectionSettings>) -> Option<&TelemetryConnectionSettings> {
    settings.filter(|s| !s.destination_endpoint.is_empty())
}

/// The digest of offered settings, over their encoding. The encoding is wiped when it is dropped,
/// as it holds what the settings hold.
fn digest_of(settings: Option<&TelemetryConnectionSettings>) -> Option<[u8; 32]> {
    use prost::Message as _;
    use sha2::Digest as _;
    offered(settings).map(|s| {
        let encoded = zeroize::Zeroizing::new(s.encode_to_vec());
        sha2::Sha256::digest(encoded.as_slice()).into()
    })
}

/// The Baseline's "MAY refuse to send the telemetry if the URL begins with `http://`", taken.
///
/// The Resource carries the Agent's identifying attributes and the log records carry whatever this
/// Client logs, so plaintext is refused anywhere but on the host itself: the loopback literals
/// `127.0.0.1` and `::1` (CLT-agent-and-gateway-measures). A private address is not a private network, and a name is
/// not an address. `tls` and `proxy` are refused for the same reasons they are on the OpAMP
/// settings (SEC-connection-settings-never-plaintext §8).
fn check(settings: &TelemetryConnectionSettings, field: &str) -> Result<(), String> {
    let endpoint = &settings.destination_endpoint;
    if endpoint.starts_with("http://") && fleet_transport::loopback::check_url(endpoint).is_err() {
        return Err(format!(
            "{field}: refusing to send own telemetry to {endpoint} in cleartext — a cleartext \
             destination must be 127.0.0.1 or ::1, otherwise use https://"
        ));
    }
    if !endpoint.starts_with("https://") && !endpoint.starts_with("http://") {
        return Err(format!(
            "{field}: {endpoint} is not an OTLP/HTTP endpoint — the protocol requires a full \
             http(s) URL with path"
        ));
    }
    let mut unhonoured = Vec::new();
    if settings.tls.is_some() {
        unhonoured.push("tls");
    }
    if settings.proxy.is_some() {
        unhonoured.push("proxy");
    }
    // An offered certificate *is* honoured (CLT-agent-and-gateway-measures §39) — but only its `cert`, paired with
    // the key this Client already holds. A `private_key` in the offer is a key the Server generated
    // for us, and SEC-admission-bootstrap-ca-optional's rule is that this Client's private key never leaves its host and is
    // never handed to it: that is the whole point of asking for a certificate through a CSR.
    // Refused by name rather than quietly ignored, so a Server issuing pairs learns why nothing
    // happened.
    if settings
        .certificate
        .as_ref()
        .is_some_and(|certificate| !certificate.private_key.is_empty())
    {
        unhonoured.push("certificate.private_key");
    }
    if !unhonoured.is_empty() {
        return Err(format!(
            "{field}: this Client does not implement the offered {} settings",
            unhonoured.join(" and ")
        ));
    }
    Ok(())
}

/// An OTLP HTTP client bound to the Tokio runtime this process runs on.
///
/// **Why this wrapper exists.** The SDK's exporters do not run on the async runtime. A
/// `BatchLogProcessor` — and the metrics `PeriodicReader`, and the span batch processor — each
/// spawn a **dedicated OS thread** and drive the export with `futures_executor::block_on`. That
/// thread has no Tokio reactor. An asynchronous `reqwest::Client` handed to it panics the moment it
/// resolves a name:
///
/// ```text
/// thread 'OpenTelemetry.Logs.BatchProcessor' panicked at hyper-util .../connect/dns.rs:
/// there is no reactor running, must be called from the context of a Tokio 1.x runtime
/// ```
///
/// This is not a consequence of supplying our own client: with the `reqwest-client` feature
/// `opentelemetry-otlp` builds exactly the same asynchronous client when given none, so the fault
/// comes with the feature CLT-agent-and-gateway-measures chose and shows only once a destination is actually offered.
/// CLT-agent-and-gateway-measures's reasoning — *"this Client is a tokio process"* — is true of the process and false of
/// the thread the export happens on.
///
/// The fix keeps the asynchronous client the ADR chose and puts the work where it belongs: every
/// request is `spawn`ed onto the runtime handle captured when the exporter was built, and the
/// exporter thread merely awaits the join. Awaiting a `JoinHandle` needs no reactor of its own —
/// it is a waker-driven channel — so the blocking executor on that thread is satisfied while the
/// socket work happens on the runtime that owns the reactor.
struct RuntimeBoundClient {
    client: reqwest::Client,
    handle: tokio::runtime::Handle,
}

#[async_trait::async_trait]
impl opentelemetry_http::HttpClient for RuntimeBoundClient {
    async fn send_bytes(
        &self,
        request: opentelemetry_http::Request<opentelemetry_http::Bytes>,
    ) -> Result<
        opentelemetry_http::Response<opentelemetry_http::Bytes>,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        let client = self.client.clone();
        // The request/response translation stays the library's: this delegates to its own
        // `HttpClient for reqwest::Client`, only from inside the runtime.
        self.handle
            .spawn(
                async move { opentelemetry_http::HttpClient::send_bytes(&client, request).await },
            )
            .await
            .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
                format!("the OTLP export task did not complete: {e}").into()
            })?
    }
}

impl std::fmt::Debug for RuntimeBoundClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RuntimeBoundClient")
    }
}

/// The TLS of the OTLP exporters: this Client's trust, and the certificate the offer named with
/// the key on disk. It is the exempt form, which accepts a collector's classical chain whatever
/// ML-DSA anchor the trust holds: telemetry only sends outward
/// (SEC-agent-plane-ml-dsa-chains §11).
fn exporter_tls(
    settings: &TelemetryConnectionSettings,
    config: &ClientConfig,
) -> Result<fleet_tls::client::ClientTls, String> {
    let offered = settings
        .certificate
        .as_ref()
        .map(|certificate| certificate.cert.as_slice())
        .filter(|cert| !cert.is_empty());
    let tls = match offered {
        Some(cert) => crate::connection::tls::client_tls_for(config, Some(cert)),
        None => crate::connection::tls::exempt_trust(config),
    };
    tls.map(|tls| fleet_tls::client::ClientTls {
        exempt: true,
        ..tls
    })
}

/// The HTTP client the OTLP exporters send through: this Client's TLS trust, plus the client
/// certificate the offer named, if it named one. Without an offered certificate it presents none —
/// the fleet identity is for the Server, not for a telemetry destination (CLT-agent-and-gateway-measures) — and it
/// follows no redirect, so a destination cannot steer the export to another host or to plaintext.
/// It goes through `[proxy]` where the proxy's decision carries the destination, as every
/// connection of the Client does (CLT-proxy-tunnel-in-fleet-transport §2).
///
/// The certificate machinery is SEC-admission-bootstrap-ca-optional's, reused as-is (CLT-agent-and-gateway-measures §39): the offered `cert`
/// is paired with the key already on disk — the one the CSR was made for — because that key is what
/// proves the certificate belongs to this host, and it never travels.
///
/// `ca_cert` is deliberately *not* added to the trust store. The Baseline is explicit about it:
/// *"It is not recommended that the Agent accepts this CA as an authority for any purposes."* It
/// exists so a TLS-terminating intermediary can verify the client later, not so the Agent can widen
/// whom it trusts on a Server's say-so — the same reasoning that refuses `tls`.
fn exporter_client(
    settings: &TelemetryConnectionSettings,
    field: &str,
    config: &ClientConfig,
) -> Result<RuntimeBoundClient, String> {
    let tls = exporter_tls(settings, config);
    // The timeout belongs here rather than on the exporter: `opentelemetry-otlp` keeps its own for
    // the client it would have built, and never applies it to this one.
    let client = tls
        .and_then(|tls| {
            fleet_transport::client::https::client(
                &tls,
                fleet_tls::client::Timeouts::Total(EXPORT_TIMEOUT),
                config.http_proxy(),
            )
        })
        .map_err(|e| format!("{field}: {e}"))?;
    // Captured here, on the runtime thread that applies the offer — the exporter thread this is
    // handed to has no runtime of its own to ask.
    let handle = tokio::runtime::Handle::try_current().map_err(|_| {
        format!("{field}: own telemetry can only be started from within the Tokio runtime")
    })?;
    Ok(RuntimeBoundClient { client, handle })
}

/// The OTLP Resource: the Agent's identifying attributes, as the Baseline asks — "the combination
/// of identifying attributes SHOULD be sufficient to uniquely identify the Agent's own telemetry"
/// — plus the one name that makes the result readable.
fn resource(description: &AgentDescription) -> Resource {
    let attributes = description.identifying_attributes.iter().filter_map(|kv| {
        let value = match kv.value.as_ref()?.value.as_ref()? {
            opamp::proto::any_value::Value::StringValue(s) => s.clone(),
            _ => return None,
        };
        Some(KeyValue::new(kv.key.clone(), value))
    });
    let descriptive = DESCRIPTIVE_ATTRIBUTES.iter().filter_map(|key| {
        string_value(&description.non_identifying_attributes, key)
            .map(|value| KeyValue::new(*key, value.to_string()))
    });
    Resource::builder_empty()
        .with_attributes(attributes.chain(descriptive))
        .build()
}

fn headers(settings: &TelemetryConnectionSettings) -> HashMap<String, String> {
    settings
        .headers
        .as_ref()
        .map(|headers| {
            headers
                .headers
                .iter()
                .map(|header| (header.key.clone(), header.value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn metric_provider(
    settings: &TelemetryConnectionSettings,
    resource: Resource,
    config: &ClientConfig,
) -> Result<SdkMeterProvider, String> {
    let exporter = MetricExporter::builder()
        .with_http()
        .with_endpoint(&settings.destination_endpoint)
        .with_headers(headers(settings))
        .with_http_client(exporter_client(settings, "own_metrics", config)?)
        .build()
        .map_err(|e| format!("own_metrics: cannot build the exporter: {e}"))?;
    // The reader is built explicitly rather than through `with_periodic_exporter`, which would take
    // the SDK's 60 s default and quietly miss the Baseline's recommended reporting interval.
    let reader = opentelemetry_sdk::metrics::PeriodicReader::builder(exporter)
        .with_interval(SAMPLE_INTERVAL)
        .build();
    Ok(SdkMeterProvider::builder()
        .with_resource(resource)
        .with_reader(reader)
        .build())
}

fn trace_provider(
    settings: &TelemetryConnectionSettings,
    resource: Resource,
    config: &ClientConfig,
) -> Result<SdkTracerProvider, String> {
    let exporter = SpanExporter::builder()
        .with_http()
        .with_endpoint(&settings.destination_endpoint)
        .with_headers(headers(settings))
        .with_http_client(exporter_client(settings, "own_traces", config)?)
        .build()
        .map_err(|e| format!("own_traces: cannot build the exporter: {e}"))?;
    Ok(SdkTracerProvider::builder()
        .with_resource(resource)
        .with_batch_exporter(exporter)
        .build())
}

fn log_provider(
    settings: &TelemetryConnectionSettings,
    resource: Resource,
    config: &ClientConfig,
) -> Result<SdkLoggerProvider, String> {
    let exporter = LogExporter::builder()
        .with_http()
        .with_endpoint(&settings.destination_endpoint)
        .with_headers(headers(settings))
        .with_http_client(exporter_client(settings, "own_logs", config)?)
        .build()
        .map_err(|e| format!("own_logs: cannot build the exporter: {e}"))?;
    Ok(SdkLoggerProvider::builder()
        .with_resource(resource)
        .with_batch_exporter(exporter)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use opamp::proto::{
        any_value, AnyValue, KeyValue as ProtoKeyValue, TlsCertificate, TlsConnectionSettings,
    };

    fn description() -> AgentDescription {
        AgentDescription {
            identifying_attributes: vec![ProtoKeyValue {
                key: "service.name".to_string(),
                value: Some(AnyValue {
                    value: Some(any_value::Value::StringValue(
                        "opamp-fleet-client".to_string(),
                    )),
                }),
            }],
            non_identifying_attributes: vec![ProtoKeyValue {
                key: "service.instance.name".to_string(),
                value: Some(AnyValue {
                    value: Some(any_value::Value::StringValue("edge-01".to_string())),
                }),
            }],
        }
    }

    fn destination(endpoint: &str) -> TelemetryConnectionSettings {
        TelemetryConnectionSettings {
            destination_endpoint: endpoint.to_string(),
            ..Default::default()
        }
    }

    /// With nothing offered nothing is built — the capability says the Client *can* report, and the
    /// Server's offer is what arms it.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn no_destination_builds_nothing() {
        let telemetry = Telemetry::new();
        let refused = telemetry.apply(
            &ConnectionSettingsOffers::default(),
            &description(),
            &ClientConfig::default(),
        );
        assert!(refused.is_empty());
        assert!(!telemetry.reporting());
    }

    /// The Baseline's "MAY refuse" for cleartext, taken — and refused *loudly*, so the Server is
    /// told rather than left believing the telemetry flows.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn a_cleartext_destination_beyond_the_private_network_is_refused() {
        let telemetry = Telemetry::new();
        let offer = ConnectionSettingsOffers {
            own_metrics: Some(destination("http://collector.example:4318/v1/metrics")),
            ..Default::default()
        };
        let refused = telemetry.apply(&offer, &description(), &ClientConfig::default());
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].contains("cleartext"), "{}", refused[0]);
        assert!(!telemetry.reporting());
    }

    /// The loopback literals are where cleartext is admitted and where it stops (CLT-agent-and-gateway-measures). The
    /// private ranges, the name `localhost`, and the rest of 127.0.0.0/8 are all refused, and so is
    /// a host *name* whose first labels read like an address.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn cleartext_is_admitted_by_address_and_nowhere_else() {
        for allowed in [
            "http://127.0.0.1:4318/v1/metrics",
            "http://[::1]:4318/v1/metrics",
        ] {
            assert!(
                check(&destination(allowed), "own_metrics").is_ok(),
                "{allowed} is a loopback literal"
            );
        }
        for refused in [
            "http://localhost:4318/v1/metrics",
            "http://127.0.0.2:4318/v1/metrics",
            "http://192.168.10.5:4318/v1/metrics",
            "http://10.0.0.5:4318/v1/metrics",
            "http://172.16.0.5:4318/v1/metrics",
            "http://[fd00::5]:4318/v1/metrics",
            "http://collector.example:4318/v1/metrics",
            "http://203.0.113.5:4318/v1/metrics",
            "http://172.32.0.5:4318/v1/metrics",
            "http://[2001:db8::5]:4318/v1/metrics",
            "http://192.168.0.1.example.com:4318/v1/metrics",
        ] {
            let Err(error) = check(&destination(refused), "own_metrics") else {
                panic!("{refused} is not a private address");
            };
            assert!(error.contains("cleartext"), "{error}");
        }
    }

    /// A Collector on the LAN rather than on the host is one hop out, and that hop is a network:
    /// in cleartext it is refused and reported, and nothing is exported (CLT-agent-and-gateway-measures).
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn a_private_network_destination_is_refused_in_cleartext() {
        fleet_tls::install_ring_provider();
        let telemetry = Telemetry::new();
        let offer = ConnectionSettingsOffers {
            own_metrics: Some(destination("http://192.168.10.5:4318/v1/metrics")),
            ..Default::default()
        };
        let refused = telemetry.apply(&offer, &description(), &ClientConfig::default());
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].starts_with("own_metrics:"), "{}", refused[0]);
        assert!(refused[0].contains("127.0.0.1 or ::1"), "{}", refused[0]);
        assert!(!telemetry.reporting());
    }

    /// Loopback is the innermost case: a Collector on the same host over plain HTTP is the ordinary
    /// development and sidecar shape, and nothing leaves the machine at all.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn a_loopback_destination_is_allowed_in_cleartext() {
        fleet_tls::install_ring_provider();
        let telemetry = Telemetry::new();
        let offer = ConnectionSettingsOffers {
            own_metrics: Some(destination("http://127.0.0.1:4318/v1/metrics")),
            ..Default::default()
        };
        let refused = telemetry.apply(&offer, &description(), &ClientConfig::default());
        assert!(refused.is_empty(), "{refused:?}");
        assert!(telemetry.reporting());
        telemetry.shutdown();
    }

    /// A destination offered with an empty endpoint is a withdrawal (CLT-agent-and-gateway-measures §35): the
    /// exporter is shut down and **nothing is refused**. Reporting it back as a malformed URL
    /// would answer "stop" with `FAILED`, which is the one answer the Server cannot act on.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn an_empty_endpoint_stops_reporting_and_refuses_nothing() {
        fleet_tls::install_ring_provider();
        let telemetry = Telemetry::new();
        let running = ConnectionSettingsOffers {
            own_metrics: Some(destination("http://127.0.0.1:4318/v1/metrics")),
            ..Default::default()
        };
        let refused = telemetry.apply(&running, &description(), &ClientConfig::default());
        assert!(refused.is_empty(), "{refused:?}");
        assert!(telemetry.reporting());

        let withdrawal = ConnectionSettingsOffers {
            own_metrics: Some(destination("")),
            ..Default::default()
        };
        let refused = telemetry.apply(&withdrawal, &description(), &ClientConfig::default());

        assert!(
            refused.is_empty(),
            "a withdrawal is not a refusal: {refused:?}"
        );
        assert!(!telemetry.reporting(), "the exporter is shut down");
    }

    /// The same two fields refused on the OpAMP settings are refused here, and for the same
    /// reasons — named, not dropped in silence (SEC-admission-bootstrap-ca-optional, CLT-agent-and-gateway-measures).
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn offered_tls_settings_are_refused_by_name() {
        let telemetry = Telemetry::new();
        let offer = ConnectionSettingsOffers {
            own_logs: Some(TelemetryConnectionSettings {
                destination_endpoint: "https://collector.example:4318/v1/logs".to_string(),
                tls: Some(TlsConnectionSettings {
                    insecure_skip_verify: true,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let refused = telemetry.apply(&offer, &description(), &ClientConfig::default());
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].contains("tls"), "{}", refused[0]);
        assert!(!telemetry.reporting());
    }

    /// An offer that keeps the endpoint and changes anything else is put in force again, since the
    /// offer is the whole truth about own telemetry (CLT-agent-and-gateway-measures §34). A rotated
    /// header would otherwise wait for a restart. The change here is a `tls` block, which the
    /// Client refuses by name, so the test sees that the second offer was judged at all.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn a_changed_offer_on_the_same_endpoint_is_put_in_force_again() {
        fleet_tls::install_ring_provider();
        let telemetry = Telemetry::new();
        let endpoint = "http://127.0.0.1:4318/v1/logs";
        let first = ConnectionSettingsOffers {
            own_logs: Some(destination(endpoint)),
            ..Default::default()
        };
        let refused = telemetry.apply(&first, &description(), &ClientConfig::default());
        assert!(refused.is_empty(), "{refused:?}");
        assert!(telemetry.reporting());

        let changed = ConnectionSettingsOffers {
            own_logs: Some(TelemetryConnectionSettings {
                tls: Some(TlsConnectionSettings {
                    insecure_skip_verify: true,
                    ..Default::default()
                }),
                ..destination(endpoint)
            }),
            ..Default::default()
        };
        let refused = telemetry.apply(&changed, &description(), &ClientConfig::default());

        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].contains("tls"), "{}", refused[0]);
        assert!(!telemetry.reporting());
        telemetry.shutdown();
    }

    /// CLT-agent-and-gateway-measures §39: the offered `certificate` is *honoured*, not refused — the SEC-admission-bootstrap-ca-optional
    /// machinery is reused as-is, which means the offered `cert` is paired with the key this Client
    /// already generated for its CSR. With that key present, an offer naming a certificate builds
    /// an exporter that presents it.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn an_offered_certificate_is_presented_by_the_exporter() {
        fleet_tls::install_ring_provider();
        let dir = tempfile::tempdir().expect("tempdir");
        // What the CSR flow leaves behind: the key the request was made for, and the certificate
        // the Server signed for it. Self-signed here — nothing verifies the chain in this test, the
        // point is that key and certificate pair into a usable identity.
        let key = rcgen::KeyPair::generate().expect("key");
        let params =
            rcgen::CertificateParams::new(vec!["agent.example".to_string()]).expect("params");
        let cert = params.self_signed(&key).expect("cert");
        std::fs::write(
            dir.path().join(crate::connection::tls::ISSUED_KEY_FILE),
            key.serialize_pem(),
        )
        .expect("write key");

        let config = ClientConfig {
            state_dir: dir.path().to_path_buf(),
            ..ClientConfig::default()
        };
        let offer = ConnectionSettingsOffers {
            own_metrics: Some(TelemetryConnectionSettings {
                destination_endpoint: "http://127.0.0.1:4318/v1/metrics".to_string(),
                certificate: Some(TlsCertificate {
                    cert: cert.pem().into_bytes(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };

        let telemetry = Telemetry::new();
        let refused = telemetry.apply(&offer, &description(), &config);
        assert!(refused.is_empty(), "{refused:?}");
        assert!(telemetry.reporting());
        telemetry.shutdown();
    }

    /// And an offered certificate with no key to go with it is refused *by name* rather than
    /// dropped: without the CSR key there is nothing to prove possession with, so an exporter that
    /// silently connected without the certificate would be reporting success it did not have.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn an_offered_certificate_without_its_key_is_refused_and_named() {
        fleet_tls::install_ring_provider();
        let dir = tempfile::tempdir().expect("tempdir");
        let config = ClientConfig {
            state_dir: dir.path().to_path_buf(),
            ..ClientConfig::default()
        };
        let offer = ConnectionSettingsOffers {
            own_metrics: Some(TelemetryConnectionSettings {
                destination_endpoint: "http://127.0.0.1:4318/v1/metrics".to_string(),
                certificate: Some(TlsCertificate {
                    cert: b"-----BEGIN CERTIFICATE-----".to_vec(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };

        let telemetry = Telemetry::new();
        let refused = telemetry.apply(&offer, &description(), &config);
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].contains("own_metrics"), "{}", refused[0]);
        assert!(refused[0].contains("no key"), "{}", refused[0]);
        assert!(!telemetry.reporting());
    }

    /// But a private key *in the offer* is refused by name. SEC-admission-bootstrap-ca-optional's rule is that this Client's
    /// private key never leaves its host and is never handed to it — which is the whole reason the
    /// certificate is obtained through a CSR.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn an_offered_private_key_is_refused_by_name() {
        let telemetry = Telemetry::new();
        let offer = ConnectionSettingsOffers {
            own_traces: Some(TelemetryConnectionSettings {
                destination_endpoint: "https://collector.example:4318/v1/traces".to_string(),
                certificate: Some(TlsCertificate {
                    cert: b"-----BEGIN CERTIFICATE-----".to_vec(),
                    private_key: b"-----BEGIN PRIVATE KEY-----".to_vec(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };

        let refused = telemetry.apply(&offer, &description(), &ClientConfig::default());
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(
            refused[0].contains("certificate.private_key"),
            "{}",
            refused[0]
        );
        assert!(!telemetry.reporting());
    }

    /// The Baseline names a number for own metrics — *"The recommended reporting interval is 10
    /// seconds"* — and this pins it, because the way it drifts is silent: the SDK's periodic reader
    /// defaults to 60 s, so an exporter built without an explicit interval reports six times more
    /// slowly than recommended and nothing says so. Sampling and export share the constant, so this
    /// guards both.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn metrics_are_reported_at_the_interval_the_baseline_recommends() {
        assert_eq!(Telemetry::new().sample_interval(), Duration::from_secs(10));
    }

    /// The Resource carries what identifies the Agent, which is what makes one host's several
    /// Agents distinguishable at the receiving end — and the operator's name for it beside them,
    /// which is what makes the result placeable against the fleet view.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn the_resource_carries_the_agents_identifying_attributes() {
        let resource = resource(&description());
        let attribute = |key: &str| {
            resource
                .iter()
                .find(|(k, _)| k.as_str() == key)
                .map(|(_, value)| value.to_string())
        };
        assert_eq!(
            attribute("service.name").as_deref(),
            Some("opamp-fleet-client")
        );
        assert_eq!(
            attribute("service.instance.name").as_deref(),
            Some("edge-01")
        );
    }

    /// The platform travels with the telemetry, because a series that cannot be placed on an
    /// operating system and an architecture (PKG-signed-packages-and-delivery) cannot be read against a fleet whose Agents
    /// do not all run the same one. It sits on the Resource: every Agent in one export runs on the
    /// host this Resource describes, so per-sample it would be a constant repeated on every point.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn the_resource_carries_the_platform() {
        let mut description = description();
        for (key, value) in [("os.type", "linux"), ("host.arch", "amd64")] {
            description
                .non_identifying_attributes
                .push(opamp::attributes::string_attr(key, value));
        }
        let resource = resource(&description);
        let attribute = |key: &str| {
            resource
                .iter()
                .find(|(k, _)| k.as_str() == key)
                .map(|(_, value)| value.to_string())
        };
        assert_eq!(attribute("os.type").as_deref(), Some("linux"));
        assert_eq!(attribute("host.arch").as_deref(), Some("amd64"));
    }

    /// And nothing else does. The non-identifying attributes are a bag that also holds the host's
    /// addresses and whatever the operator tagged this Agent with (SRV-configurations-compose-one-map) — the Resource is what
    /// leaves the host for a destination the *Server* named, so what goes in it is a named list,
    /// not the bag. This is the test that fails if that list is ever replaced by a filter.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn the_resource_carries_no_other_non_identifying_attribute() {
        let mut description = description();
        for (key, value) in [("host.name", "edge-01.example"), ("team", "platform")] {
            description
                .non_identifying_attributes
                .push(opamp::attributes::string_attr(key, value));
        }
        let resource = resource(&description);
        for key in ["host.name", "team"] {
            assert!(
                resource.iter().all(|(k, _)| k.as_str() != key),
                "{key} reached the Resource"
            );
        }
    }

    /// The instance name is non-identifying, so it is reported where an Agent has one and left out
    /// where it does not — an absent attribute says "unknown" where an empty one says nothing true.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn an_agent_without_an_instance_name_reports_none() {
        let mut description = description();
        description.non_identifying_attributes.clear();
        assert!(resource(&description)
            .iter()
            .all(|(key, _)| key.as_str() != "service.instance.name"));
    }

    /// The bound nothing else on the path supplies. A destination that *refuses* recovers by
    /// itself — the next interval is a fresh request — so what is worth a test is the one that
    /// does not: a socket accepted and then left silent, which without this holds the exporter
    /// thread for good and takes own telemetry down until the process restarts.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn an_export_to_a_destination_that_never_answers_gives_up() {
        fleet_tls::install_ring_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/metrics", listener.local_addr().unwrap());
        let _silent = tokio::spawn(async move {
            // Accepted and held: closing the socket would be an answer, and an answer is the case
            // that was never broken.
            let mut connections = Vec::new();
            while let Ok((connection, _)) = listener.accept().await {
                connections.push(connection);
            }
        });

        let client = exporter_client(
            &destination(&endpoint),
            "own_metrics",
            &ClientConfig::default(),
        )
        .expect("the client builds");
        // Bounded from the outside as well: without the client's own timeout this send never
        // returns, and a regression should fail the test rather than hang it.
        let outcome = tokio::time::timeout(SAMPLE_INTERVAL, client.client.post(&endpoint).send())
            .await
            .expect("the export gives up within the interval that drives it");

        assert!(
            outcome
                .as_ref()
                .err()
                .is_some_and(reqwest::Error::is_timeout),
            "a silent destination must time out, got {outcome:?}"
        );
    }

    /// A destination that accepts a connection and never answers, for as long as the test runs.
    async fn silent_destination() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/metrics", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut connections = Vec::new();
            while let Ok((connection, _)) = listener.accept().await {
                connections.push(connection);
            }
        });
        endpoint
    }

    /// This process as an Agent to sample, so the exporter has something to flush.
    fn this_process() -> SamplingTarget {
        SamplingTarget {
            uid: "0123456789abcdef0123456789abcdef".to_string(),
            instance_name: "edge-01".to_string(),
            service_name: "supervisor".to_string(),
            pid: std::process::id(),
        }
    }

    /// Replacing a destination returns at once even when the old one has gone silent: the flush of
    /// the replaced exporter, which waits out its export timeout, happens off the caller — the
    /// transport that applies the offer — and only `shutdown` on the way out waits for it.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn replacing_a_silent_destination_does_not_wait_for_its_flush() {
        fleet_tls::install_ring_provider();
        let telemetry = Telemetry::new();
        let silent = ConnectionSettingsOffers {
            own_metrics: Some(destination(&silent_destination().await)),
            ..Default::default()
        };
        assert!(telemetry
            .apply(&silent, &description(), &ClientConfig::default())
            .is_empty());
        telemetry.sample(
            &mut sysinfo::System::new().expect("a System"),
            &this_process(),
        );

        let withdrawal = ConnectionSettingsOffers {
            own_metrics: Some(destination("")),
            ..Default::default()
        };
        let started = std::time::Instant::now();
        let refused = telemetry.apply(&withdrawal, &description(), &ClientConfig::default());
        let took = started.elapsed();
        assert!(refused.is_empty(), "{refused:?}");
        assert!(!telemetry.reporting());
        // Only a defect waits out the replaced exporter's export timeout; a loaded host does not
        // come near it.
        assert!(
            took < EXPORT_TIMEOUT,
            "the offer waited {took:?} for the replaced exporter's flush"
        );

        // On the way out the flush is waited for, and it ends: the export gives up on its timeout.
        let flushed = tokio::task::spawn_blocking(move || telemetry.shutdown());
        tokio::time::timeout(Duration::from_secs(30), flushed)
            .await
            .expect("shutdown waits for the flush, and the flush ends")
            .expect("shutdown");
    }

    /// A destination that refuses the connection costs nothing but the failed exports: sampling
    /// goes on, a new offer is applied, and shutting down ends.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_destination_that_refuses_the_connection_stops_nothing() {
        fleet_tls::install_ring_provider();
        // Port 1, where nothing listens, so every connection is refused at once on every system.
        // No test binds it: a test's port is drawn from the ephemeral range. A port bound and
        // never listened on refuses on Linux, but on macOS a connection to it waits instead.
        let port = 1;
        let telemetry = Telemetry::new();
        let refusing = ConnectionSettingsOffers {
            own_metrics: Some(destination(&format!("http://127.0.0.1:{port}/v1/metrics"))),
            ..Default::default()
        };
        assert!(telemetry
            .apply(&refusing, &description(), &ClientConfig::default())
            .is_empty());
        let mut system = sysinfo::System::new().expect("a System");
        for _ in 0..3 {
            telemetry.sample(&mut system, &this_process());
        }
        assert!(telemetry.reporting());

        let elsewhere = ConnectionSettingsOffers {
            own_metrics: Some(destination("http://127.0.0.1:4318/v1/metrics")),
            ..Default::default()
        };
        assert!(telemetry
            .apply(&elsewhere, &description(), &ClientConfig::default())
            .is_empty());
        assert!(telemetry.reporting());

        let stopped = tokio::task::spawn_blocking(move || telemetry.shutdown());
        tokio::time::timeout(Duration::from_secs(30), stopped)
            .await
            .expect("shutdown ends with the destination refusing")
            .expect("shutdown");
    }

    /// An offered destination over `https://` exports through the proxy of `[proxy]`; one the
    /// no-proxy list names, and a plaintext one on the loopback, go directly, so the proxy is asked
    /// for the first alone (CLT-proxy-tunnel-in-fleet-transport §2, §3, §4).
    /// Verifies: CLT-proxy-tunnel-in-fleet-transport
    #[tokio::test]
    async fn an_offered_destination_exports_through_the_proxy_unless_the_list_names_it() {
        use crate::connect_proxy::{Answer, RecordingProxy};

        fleet_tls::install_ring_provider();
        let proxy =
            RecordingProxy::start(Answer::Raw(b"HTTP/1.1 403 Forbidden\r\n\r\n".to_vec())).await;
        let plain = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config: ClientConfig = toml::from_str(&format!(
            "[proxy]\nurl = {:?}\nno_proxy = [\".listed.invalid\"]\n",
            proxy.url()
        ))
        .expect("config");
        config
            .proxy
            .as_mut()
            .expect("the section")
            .resolve()
            .expect("the list");
        for endpoint in [
            "https://collector.invalid:4318/v1/metrics".to_string(),
            "https://otel.listed.invalid:4318/v1/metrics".to_string(),
            format!("http://{}/v1/metrics", plain.local_addr().unwrap()),
        ] {
            let client = exporter_client(&destination(&endpoint), "own_metrics", &config)
                .expect("the client builds");
            // Every send fails: the proxy refuses, the listed name never resolves, and the
            // plaintext listener never answers; where each went is what is asserted.
            // timed: a bound on a send that fails, which only a defect reaches
            let _ =
                tokio::time::timeout(Duration::from_secs(5), client.client.post(&endpoint).send())
                    .await;
        }
        assert_eq!(proxy.targets(), ["collector.invalid:4318"]);
        // timed: a bound on an accept the plaintext send already made
        let dialled = tokio::time::timeout(Duration::from_secs(5), plain.accept()).await;
        assert!(
            dialled.is_ok(),
            "the plaintext destination was reached directly"
        );
    }

    /// The exporter's client offers TLS 1.3 and nothing older, so a destination that speaks only
    /// TLS 1.2 cannot complete a handshake with it. Read off the wire: the ClientHello it sends
    /// names TLS 1.3 alone in `supported_versions` and only the TLS 1.3 suites.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn the_exporter_client_speaks_tls_1_3_alone() {
        use tokio::io::AsyncReadExt as _;

        fleet_tls::install_ring_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("https://{}/v1/metrics", listener.local_addr().unwrap());
        let hello = tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.expect("the exporter connects");
            let mut header = [0u8; 5];
            connection.read_exact(&mut header).await.expect("a record");
            let mut record = vec![0u8; usize::from(u16::from_be_bytes([header[3], header[4]]))];
            connection.read_exact(&mut record).await.expect("the hello");
            record
        });

        let client = exporter_client(
            &destination(&endpoint),
            "own_metrics",
            &ClientConfig::default(),
        )
        .expect("the client builds");
        // Nobody answers the hello; the send fails, and what it offered is what is asserted.
        let _ = tokio::time::timeout(Duration::from_secs(1), client.client.post(&endpoint).send())
            .await;
        let record = tokio::time::timeout(Duration::from_secs(5), hello)
            .await
            .expect("the hello arrives")
            .expect("the reader");

        assert_eq!(record[0], 1, "a ClientHello");
        let length = |at: usize, width: usize| {
            record[at..at + width]
                .iter()
                .fold(0usize, |n, b| n << 8 | usize::from(*b))
        };
        // handshake header (4), legacy version (2), random (32), then the session id.
        let mut at = 4 + 2 + 32;
        at += 1 + length(at, 1);
        let suites: Vec<u16> = record[at + 2..at + 2 + length(at, 2)]
            .chunks(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        at += 2 + length(at, 2);
        at += 1 + length(at, 1);
        let extensions_end = at + 2 + length(at, 2);
        at += 2;
        let mut versions = None;
        while at < extensions_end {
            let (kind, size) = (length(at, 2), length(at + 2, 2));
            if kind == 0x002b {
                versions = Some(
                    record[at + 5..at + 4 + size]
                        .chunks(2)
                        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                        .collect::<Vec<_>>(),
                );
            }
            at += 4 + size;
        }

        assert_eq!(
            versions,
            Some(vec![0x0304]),
            "supported_versions is TLS 1.3 alone"
        );
        assert!(
            suites.iter().all(|suite| (0x1301..=0x1303).contains(suite)),
            "only TLS 1.3 suites are offered: {suites:04x?}"
        );
    }

    /// The whole chain the traces half rests on (CLT-agent-and-gateway-measures): a `tracing` span this Client writes,
    /// through the layer, the provider and the exporter, to the destination the Server offered.
    ///
    /// Worth an end-to-end test rather than a unit one because every link was already in place
    /// *except* the first, and the failure it guards against is silent: the exporter builds, the
    /// offer is acknowledged, the dashboard stays empty. It asserts the span's name and its
    /// recorded status, which is what makes a trace worth reading.
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_span_this_client_writes_reaches_the_offered_destination() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tracing_subscriber::layer::SubscriberExt as _;

        fleet_tls::install_ring_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/traces", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.expect("the exporter connects");
            // Read the request whole, its head and the `Content-Length` bytes of its body, then
            // answer: the body is protobuf and this stub has no reason to parse it — the span's
            // name and status travel as plain strings inside it, which is exactly what is being
            // asserted.
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .expect("the request names its length");
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
                match connection.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&chunk[..read]),
                }
            }
            let _ = connection
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await;
            let _ = tx.send(request);
        });

        let provider = trace_provider(
            &destination(&endpoint),
            Resource::builder_empty().build(),
            &ClientConfig::default(),
        )
        .expect("the provider builds");
        // The layer the slot holds in a real run, installed for this thread only: the process-wide
        // subscriber belongs to `main`, and a test must not take it from the other tests.
        let subscriber = tracing_subscriber::registry()
            .with(tracing_opentelemetry::layer().with_tracer(provider.tracer(SCOPE)));
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!(
                "package.install",
                otel.status_code = tracing::field::Empty,
                otel.status_description = tracing::field::Empty,
            );
            let _entered = span.enter();
            failed(&span, "the artifact would not start");
        });

        // Blocking, on a thread of its own: the batch processor drives its export with a blocking
        // wait, and the export itself needs this runtime to send the request.
        let flushed = provider.clone();
        tokio::task::spawn_blocking(move || flushed.shutdown())
            .await
            .expect("the flush thread")
            .expect("the exporter flushes");

        let request = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("the exporter posts within the export timeout")
            .expect("the stub answers");
        let body = String::from_utf8_lossy(&request);
        assert!(
            body.contains("package.install"),
            "the span's name is exported"
        );
        assert!(
            body.contains("the artifact would not start"),
            "the recorded status description travels with it"
        );
    }

    /// A stub OTLP receiver at `path`: the endpoint to offer, and the first request it receives,
    /// read whole.
    async fn receiving_one(path: &str) -> (String, tokio::sync::oneshot::Receiver<Vec<u8>>) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}{path}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.expect("the exporter connects");
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .expect("the request names its length");
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
                match connection.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&chunk[..read]),
                }
            }
            let _ = connection
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await;
            let _ = tx.send(request);
        });
        (endpoint, rx)
    }

    /// A metrics provider exporting to a stub receiver, and what the receiver got once the
    /// provider is shut down with `record` done in between.
    async fn exported(record: impl FnOnce(&SdkMeterProvider)) -> String {
        String::from_utf8_lossy(&exported_bytes(record).await).into_owned()
    }

    /// The same, as the bytes the receiver got.
    async fn exported_bytes(record: impl FnOnce(&SdkMeterProvider)) -> Vec<u8> {
        fleet_tls::install_ring_provider();
        let (endpoint, rx) = receiving_one("/v1/metrics").await;
        let provider = metric_provider(
            &destination(&endpoint),
            Resource::builder_empty().build(),
            &ClientConfig::default(),
        )
        .expect("the provider builds");
        record(&provider);
        let flushed = provider.clone();
        tokio::task::spawn_blocking(move || flushed.shutdown())
            .await
            .expect("the flush thread")
            .expect("the exporter flushes");
        tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("the exporter posts within the export timeout")
            .expect("the stub answers")
    }

    fn agent() -> AgentIds<'static> {
        AgentIds {
            uid: "0123456789abcdef",
            instance_name: "collector-a",
            service_name: "otelcol",
        }
    }

    /// Each event the Client counts reaches the offered destination under its own name, with its
    /// attributes: a restart and its cause, an apply and its outcome, a self-update's result, the
    /// connection's state and a reconnect (CLT-agent-and-gateway-measures §15), and a panic of an
    /// earlier run (CLT-panic-reported-after-restart §2).
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn the_events_the_client_counts_reach_the_offered_destination() {
        let counted = Counted::new();
        let body = exported(|provider| {
            counted.install(Some(Instruments::new(provider)));
            counted.restart(agent(), "command");
            counted.apply(
                agent(),
                ApplyKind::Package,
                false,
                Duration::from_millis(1500),
            );
            counted.self_update(UpdateResult::Committed);
            counted.panic();
            counted.set_up(true);
            counted.set_up(false);
            counted.set_up(true);
        })
        .await;
        for name in [
            RESTARTS,
            APPLY_DURATION,
            SELF_UPDATE_RESULTS,
            CONNECTION_UP,
            CONNECTION_RECONNECTS,
            PANICS,
        ] {
            assert!(body.contains(name), "{name} is exported");
        }
        for value in [
            "command",
            "package",
            "failed",
            "committed",
            "collector-a",
            "otelcol",
        ] {
            assert!(body.contains(value), "{value} travels as an attribute");
        }
    }

    /// What a Gateway and a package download count reaches the offered destination under its own
    /// name, with its unit's attributes: the Gateway's totals once a Gateway runs, a download's
    /// duration and size with the Agent's names
    /// (CLT-agent-and-gateway-measures §16, §21).
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn gateway_and_download_measures_reach_the_destination_with_their_attributes() {
        let counted = Counted::new();
        // Totals of the test's own, armed as a running Gateway arms the process's: arming those
        // here would change what every later test in this binary exports.
        let counts: &'static GatewayCounts = Box::leak(Box::new(GatewayCounts::new()));
        counts.arm();
        counts.refused(Refusal::Enrolment);
        counts.answered(DownloadAnswer::Fetching);
        let _open = counts.opened();
        let body = exported(|provider| {
            counted.install(Some(Instruments::new(provider)));
            let _gateway = gateway_instruments(&provider.meter(SCOPE), counts);
            // timed: a measured duration to record, not a wait.
            counted.download(agent(), false, Duration::from_millis(250), 4096);
        })
        .await;
        for name in [
            GATEWAY_CONNECTIONS,
            GATEWAY_REFUSALS,
            GATEWAY_DOWNLOADS,
            DOWNLOAD_DURATION,
            DOWNLOAD_SIZE,
        ] {
            assert!(body.contains(name), "{name} is exported");
        }
        for value in [
            "refusal.reason",
            "enrolment",
            "rate_limit",
            "connection_cap",
            "slow_reader",
            "download.result",
            "fetching",
            "download.outcome",
            "failed",
            "collector-a",
            "otelcol",
        ] {
            assert!(body.contains(value), "{value} travels as an attribute");
        }
    }

    /// A Client that runs no Gateway reports none of its totals
    /// (CLT-agent-and-gateway-measures).
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn an_unarmed_gateway_reports_nothing() {
        let counts: &'static GatewayCounts = Box::leak(Box::new(GatewayCounts::new()));
        counts.refused(Refusal::Revoked);
        let body = exported(|provider| {
            let meter = provider.meter(SCOPE);
            let _gateway = gateway_instruments(&meter, counts);
            // Something to export, so the request is made at all.
            meter.u64_counter("probe").build().add(1, &[]);
        })
        .await;
        assert!(
            !body.contains(GATEWAY_REFUSALS),
            "nothing before a Gateway is armed"
        );
    }

    /// A cache of the test's own: what it holds and its bound.
    struct Fill(u64, u64);

    impl CacheFill for Fill {
        fn held_bytes(&self) -> u64 {
            self.0
        }
        fn limit_bytes(&self) -> u64 {
            self.1
        }
    }

    /// Whether `bytes` carry an integer point of `value`: field 6 of the OTLP `NumberDataPoint`, an
    /// `sfixed64`, tag 0x31 and eight bytes, little-endian.
    fn carries_point(bytes: &[u8], value: i64) -> bool {
        let mut field = vec![0x31];
        field.extend_from_slice(&value.to_le_bytes());
        bytes.windows(field.len()).any(|window| window == field)
    }

    /// A Gateway's cache size and bound reach the offered destination, each in bytes, read from
    /// the cache when the reader collects (CLT-gateway-cache-size-measured §1, §2).
    /// Verifies: CLT-gateway-cache-size-measured
    #[tokio::test]
    async fn a_gateway_exports_its_cache_size_and_limit() {
        // Totals of the test's own: watching a cache with the process's would change what every
        // later test in this binary exports.
        let counts: &'static GatewayCounts = Box::leak(Box::new(GatewayCounts::new()));
        let cache = std::sync::Arc::new(Fill(7_340_033, 10_485_763));
        counts.watch_cache(&cache);
        let bytes = exported_bytes(|provider| {
            let _cache = cache_instruments(&provider.meter(SCOPE), counts);
        })
        .await;
        let body = String::from_utf8_lossy(&bytes);
        for name in [GATEWAY_CACHE_SIZE, GATEWAY_CACHE_LIMIT] {
            assert!(body.contains(name), "{name} is exported");
        }
        assert!(body.contains("By"), "in bytes");
        assert!(
            carries_point(&bytes, 7_340_033),
            "the size is the bytes held"
        );
        assert!(carries_point(&bytes, 10_485_763), "the limit is the bound");
    }

    /// A Client without a Gateway opens no package cache and reports neither gauge, nor does one
    /// whose cache is gone (CLT-gateway-cache-size-measured §3).
    /// Verifies: CLT-gateway-cache-size-measured
    #[tokio::test]
    async fn a_client_without_a_gateway_exports_no_cache() {
        let counts: &'static GatewayCounts = Box::leak(Box::new(GatewayCounts::new()));
        let gone: &'static GatewayCounts = Box::leak(Box::new(GatewayCounts::new()));
        let dropped = std::sync::Arc::new(Fill(1, 2));
        gone.watch_cache(&dropped);
        drop(dropped);
        let body = exported(|provider| {
            let meter = provider.meter(SCOPE);
            let _cache = cache_instruments(&meter, counts);
            let _gone = cache_instruments(&meter, gone);
            // Something to export, so the request is made at all.
            meter.u64_counter("probe").build().add(1, &[]);
        })
        .await;
        for name in [GATEWAY_CACHE_SIZE, GATEWAY_CACHE_LIMIT] {
            assert!(!body.contains(name), "no cache, no {name}");
        }
    }

    /// The client certificate's seconds left reach the offered destination with its role, and a
    /// Client without a Gateway reports no `gateway` point (CLT-certificate-expiry-measured §1, §2).
    /// Verifies: CLT-certificate-expiry-measured
    #[tokio::test]
    async fn the_client_certificates_remaining_seconds_are_exported() {
        // Ends of the test's own: keeping one in the process's would change what every later test
        // in this binary exports.
        let ends: &'static CertificateEnds = Box::leak(Box::new(CertificateEnds::new()));
        let now = unix_seconds();
        ends.keep(
            CertificateRole::Client,
            Validity {
                not_before: now - 1000,
                not_after: now + 1000,
            },
        );
        let bytes = exported_bytes(|provider| {
            let _certificates = certificate_instrument(&provider.meter(SCOPE), ends);
        })
        .await;
        let body = String::from_utf8_lossy(&bytes);
        assert!(
            body.contains(CERTIFICATE_REMAINING),
            "the gauge is exported"
        );
        // An integer point's value is field 6 of the OTLP `NumberDataPoint`, an `sfixed64`: tag
        // 0x31 and eight bytes, little-endian. The reading came at most a minute after `now`.
        let carries = |seconds: i64| {
            let mut field = vec![0x31];
            field.extend_from_slice(&seconds.to_le_bytes());
            bytes.windows(field.len()).any(|window| window == field)
        };
        assert!(
            (940..=1000).any(carries),
            "the value is the seconds until the certificate's end"
        );
        assert!(
            body.contains("certificate.role") && body.contains("client"),
            "the role travels as an attribute"
        );
        assert!(!body.contains("gateway"), "no Gateway, no gateway point");
    }

    /// A certificate that has ended is exported with a negative value: its end minus the time of
    /// the reading (CLT-certificate-expiry-measured §2).
    /// Verifies: CLT-certificate-expiry-measured
    #[tokio::test]
    async fn an_ended_certificates_remaining_seconds_are_negative() {
        let ends: &'static CertificateEnds = Box::leak(Box::new(CertificateEnds::new()));
        let now = unix_seconds();
        ends.keep(
            CertificateRole::Client,
            Validity {
                not_before: now - 2000,
                not_after: now - 1000,
            },
        );
        let bytes = exported_bytes(|provider| {
            let _certificates = certificate_instrument(&provider.meter(SCOPE), ends);
        })
        .await;
        // As in the test above: field 6 of the `NumberDataPoint`, an `sfixed64`.
        let carries = |seconds: i64| {
            let mut field = vec![0x31];
            field.extend_from_slice(&seconds.to_le_bytes());
            bytes.windows(field.len()).any(|window| window == field)
        };
        assert!(
            (-1060..=-1000).any(carries),
            "the value is negative once the certificate has ended"
        );
    }

    /// A self-update's result is learnt before any destination is in force, so it waits for one
    /// instead of being lost (CLT-agent-and-gateway-measures §15). So does a panic of an earlier
    /// run (CLT-panic-reported-after-restart §2).
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn a_self_update_result_waits_for_a_metrics_destination() {
        let counted = Counted::new();
        counted.self_update(UpdateResult::RolledBack);
        counted.panic();
        counted.restart(agent(), "exit");
        assert_eq!(counted.held.lock().unwrap().len(), 1, "held, not lost");
        let body = exported(|provider| {
            counted.install(Some(Instruments::new(provider)));
        })
        .await;
        assert!(
            counted.held.lock().unwrap().is_empty(),
            "counted once in force"
        );
        assert!(body.contains(SELF_UPDATE_RESULTS) && body.contains("rolled_back"));
        assert!(body.contains(PANICS), "a panic waits as well");
        assert!(
            !body.contains(RESTARTS),
            "nothing else waits: a restart with no destination is not counted"
        );
    }

    /// The connection came up before the metrics destination was in force: the next sample still
    /// records it (CLT-agent-and-gateway-measures §15).
    /// Verifies: CLT-agent-and-gateway-measures
    #[tokio::test]
    async fn the_connection_state_is_recorded_on_every_sample() {
        let counted = Counted::new();
        counted.set_up(true);
        let body = exported(|provider| {
            counted.install(Some(Instruments::new(provider)));
            counted.sample();
        })
        .await;
        assert!(body.contains(CONNECTION_UP), "the sample records the state");
    }

    /// CLT-agent-and-gateway-measures §27: an operation that outlives the process it started in stays **one** trace.
    ///
    /// Asserted through the two functions the self-update uses — the ids it writes into its marker,
    /// and the parent it builds from them afterwards — because what the restart breaks is exactly
    /// the link between those two, and nothing else about it can be tested in one process.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn a_trace_survives_being_written_down_and_picked_up_again() {
        use tracing_subscriber::layer::SubscriberExt as _;
        // No exporter: what is under test is the identity of the trace, not its delivery.
        let provider = SdkTracerProvider::builder().build();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_opentelemetry::layer().with_tracer(provider.tracer(SCOPE)));
        tracing::subscriber::with_default(subscriber, || {
            // The process that stages the version: it records what it is part of.
            let staged = {
                let install = tracing::info_span!("package.install");
                let _entered = install.enter();
                current_trace().expect("an install is being traced")
            };

            // The process that comes up after the restart: a fresh span, told what it continues.
            let commit = tracing::info_span!("commit");
            continue_trace(&commit, &staged.0, &staged.1);
            let _entered = commit.enter();
            let continued = current_trace().expect("the commit is being traced");

            assert_eq!(continued.0, staged.0, "the same trace");
            assert_ne!(continued.1, staged.1, "a span of its own within it");
        });
    }

    /// And an unusable pair changes nothing: the ids come from a file an older version wrote, and
    /// an update is not worth failing over a trace.
    /// Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn an_unreadable_trace_reference_is_ignored() {
        use tracing_subscriber::layer::SubscriberExt as _;
        let provider = SdkTracerProvider::builder().build();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_opentelemetry::layer().with_tracer(provider.tracer(SCOPE)));
        tracing::subscriber::with_default(subscriber, || {
            let commit = tracing::info_span!("commit");
            continue_trace(&commit, "not-a-trace-id", "nor-a-span-id");
            let _entered = commit.enter();
            assert!(
                current_trace().is_some(),
                "the span still belongs to a trace of its own"
            );
        });
    }

    /// Whether a client of `tls` completes a TLS handshake with a server presenting the classical
    /// `chain` for `localhost`, in memory.
    #[cfg(feature = "post-quantum")]
    fn accepts_classical(
        tls: &fleet_tls::client::ClientTls,
        chain: (String, rcgen::KeyPair),
    ) -> bool {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
        let server = rustls::ServerConfig::builder_with_provider(fleet_tls::provider().into())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3")
            .with_no_client_auth()
            .with_single_cert(
                fleet_tls::certificates(chain.0.as_bytes()).expect("chain"),
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(chain.1.serialize_der())),
            )
            .expect("server config");
        let client = tls.rustls_config().expect("config").expect("some");
        let mut client =
            rustls::ClientConnection::new(client, ServerName::try_from("localhost").expect("name"))
                .expect("client");
        let mut server = rustls::ServerConnection::new(server.into()).expect("server");
        for _ in 0..10 {
            let mut bytes = Vec::new();
            client.write_tls(&mut bytes).expect("write");
            if server.read_tls(&mut bytes.as_slice()).is_ok()
                && server.process_new_packets().is_err()
            {
                return false;
            }
            let mut bytes = Vec::new();
            server.write_tls(&mut bytes).expect("write");
            if client.read_tls(&mut bytes.as_slice()).is_ok()
                && client.process_new_packets().is_err()
            {
                return false;
            }
            if !client.is_handshaking() && !server.is_handshaking() {
                return true;
            }
        }
        false
    }

    /// With an ML-DSA anchor in `[tls] ca_file`, the Client's own telemetry and a connection to
    /// a third-party mirror take the exempt form and accept a classical chain; a connection to
    /// the Server does not.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(feature = "post-quantum")]
    #[test]
    fn telemetry_and_mirrors_accept_a_classical_chain_beside_an_ml_dsa_anchor() {
        use std::str::FromStr as _;
        fleet_tls::install_ring_provider();
        let dir = tempfile::tempdir().expect("tempdir");
        let ca_key = rcgen::KeyPair::generate().expect("key");
        let mut ca = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.distinguished_name
            .push(rcgen::DnType::CommonName, "Classical Server CA");
        let ca_pem = ca.self_signed(&ca_key).expect("ca").pem();
        let issuer = rcgen::Issuer::new(ca, ca_key);
        let leaf_key = rcgen::KeyPair::generate().expect("key");
        let leaf = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("params")
            .signed_by(&leaf_key, &issuer)
            .expect("leaf")
            .pem();
        let ml_dsa = fleet_pki::ml_dsa::Authority::self_signed(
            fleet_pki::ml_dsa::MlDsaKey::generate().expect("key"),
            x509_cert::name::Name::from_str("CN=ML-DSA Server CA").expect("name"),
            std::time::SystemTime::now() + std::time::Duration::from_secs(86_400),
        )
        .expect("ML-DSA CA");
        let ml_dsa_pem = x509_cert::der::pem::encode_string(
            "CERTIFICATE",
            x509_cert::der::pem::LineEnding::LF,
            ml_dsa.certificate(),
        )
        .expect("pem");
        let ca_file = dir.path().join("server-ca.pem");
        std::fs::write(&ca_file, format!("{ca_pem}{ml_dsa_pem}")).expect("write");
        let config: ClientConfig = toml::from_str(&format!(
            "endpoint = \"wss://localhost:4320/v1/opamp\"\n[tls]\nca_file = {:?}\n",
            ca_file.display().to_string()
        ))
        .expect("config");
        let chain = || {
            (
                leaf.clone(),
                rcgen::KeyPair::from_pem(&leaf_key.serialize_pem()).expect("key"),
            )
        };

        let telemetry =
            exporter_tls(&TelemetryConnectionSettings::default(), &config).expect("telemetry");
        assert!(telemetry.exempt);
        assert!(accepts_classical(&telemetry, chain()), "telemetry");
        let mirror = crate::connection::tls::exempt_trust(&config).expect("mirror");
        assert!(accepts_classical(&mirror, chain()), "a mirror");
        let server = crate::connection::tls::client_tls(&config).expect("server");
        assert!(!server.exempt);
        assert!(!accepts_classical(&server, chain()), "the Server");
    }
}
