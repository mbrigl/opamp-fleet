//! `opamp-fleetctl package fetch` — turns an agent release into package artifacts this fleet can
//! install, and optionally uploads them (PKG-signed-packages-and-delivery,
//! OPS-operator-program-fleetctl).
//!
//! Getting a real agent into the fleet is a research task before it is a command: which repository
//! publishes the binaries, what the assets are called this month, which checksum file goes with
//! them, and whether the container is one a Client can open at all. This tool holds that knowledge
//! for the agent types the manual documents — `otelcol`, `otelcol-contrib`, `glpi-agent`,
//! and `supervisor`, this fleet's own Client (CLT-installed-service-and-layout) — and asks the
//! operator only what it cannot know: which one, which version, which platforms, and where to send
//! the result.
//!
//! Two rules shape what it produces:
//!
//! - **As published wherever possible.** An artifact that reaches the fleet unaltered is one whose
//!   SHA-256 an operator can compare against the release page, and
//!   PKG-signed-packages-and-delivery's line from author to host stays unbroken. Every artifact is
//!   verified against the checksum *upstream* published before anything else happens to it.
//! - **Repacked only where it must be.** An agent whose upstream publishes no archive a Client can
//!   install is repacked deterministically, from its own tree alone
//!   (OPS-operator-program-fleetctl): the GLPI Agent, whose `.tar.gz` is source, has its AppImage's
//!   file system extracted, never run, and repacked (CLT-glpi-agent-kind §6). That is the one place
//!   the bytes change, and the tool says so.
//!
//! Interactive by default; every prompt has a flag, so the same tool serves a pipeline:
//!   opamp-fleetctl package fetch                          # asks for everything
//!   opamp-fleetctl package fetch --agent otelcol-contrib --version 0.158.0 \
//!     --platform linux/amd64 --no-upload

use crate::package::sha256_file;
use clap::ValueEnum;
use dialoguer::{Confirm, Input, MultiSelect, Select};
use hivevm_archive::tree::KeptLink;
use std::path::{Path, PathBuf};

mod upstream;
use upstream::{parse_sums, platform_of};

/// How many release series the operator is offered. Enough to reach the release before last when
/// one turns out badly, few enough to read without scrolling.
const SERIES_SHOWN: usize = 3;

/// The most an artifact download may write (specification Q-2): 1 GiB. The largest artifact this
/// tool fetches, the Contrib Collector's `.tar.gz` of 0.165.0, is 114 MB, and the largest file of
/// that release, its `.rpm`, 118 MB; the cap leaves room for eight times that. An artifact is
/// streamed to disk, so the cap guards the operator's disk rather than memory.
const MAX_ARTIFACT: u64 = 1024 * 1024 * 1024;

/// The most a checksum file may hold (specification Q-2): 64 KiB. A sidecar holds one digest of 64
/// characters. The largest combined file, the Contrib Collector's `…_checksums.txt` of 0.157.0, is
/// 5 KiB, and this project's own `SHA256SUMS` under 3 KiB. Read whole into memory.
const MAX_CHECKSUM_FILE: u64 = 64 * 1024;

/// The most an answer of GitHub's API may hold (specification Q-2): 16 MiB. The largest this tool
/// asks for is a Collector release object: 0.165.0 lists 816 assets in 1.7 MB. A tag listing of a
/// hundred tags is under 60 KB. Read whole into memory and parsed as JSON. The cap bounds the
/// bytes; the JSON tree parsed from them is a small multiple of them.
const MAX_GITHUB_ANSWER: u64 = 16 * 1024 * 1024;

/// The most of a refusal's body the tool prints (specification Q-2): 64 KiB. The Server's refusals
/// are one JSON line. Anything longer is no reason an operator reads.
const MAX_REFUSAL: u64 = 64 * 1024;

/// The member cap a tree package is held to (PKG-signed-packages-and-delivery). Checked while
/// packing rather than discovered on three hundred hosts at rollout time.
const MAX_TREE_MEMBERS: usize = 10_000;

/// What `package fetch` is asked for; every prompt has its flag.
#[derive(clap::Args)]
pub struct Args {
    /// Which agent to fetch. Omitted, it is asked for.
    #[arg(long, value_enum)]
    agent: Option<AgentKind>,
    /// Which version, as upstream numbers it (`0.158.0`, `1.19`). Omitted, the latest few are
    /// offered.
    #[arg(long)]
    version: Option<String>,
    /// A platform to fetch, as `os/arch` (`linux/amd64`). Repeatable. Omitted, the platforms this
    /// release publishes are offered.
    #[arg(long = "platform", value_name = "OS/ARCH")]
    platforms: Vec<String>,
    /// Where to write the artifacts.
    #[arg(long, default_value = ".")]
    out_dir: PathBuf,
    /// Upload to this Server when the artifacts are ready, e.g. `https://127.0.0.1:4321`. The
    /// Operator plane serves TLS 1.3 only (SEC-tls13-transports-bounded).
    #[arg(long, value_name = "URL")]
    server: Option<String>,
    /// The CA certificate (PEM) the Server's certificate chains to, such as the `server-ca.pem`
    /// `pki init` writes. It replaces the system's roots for the calls to the Server alone; the
    /// downloads from upstream keep them. Omitted, the Server is checked against the system's
    /// roots.
    #[arg(long, value_name = "FILE", conflicts_with = "no_upload")]
    cacert: Option<PathBuf>,
    /// Write the artifacts and stop — no upload, and no question about one.
    #[arg(long, conflicts_with = "server")]
    no_upload: bool,
    /// Which repack of this version it is, for an agent whose artifact this tool repacks: 1, the
    /// default, for the first, 2 and on for a later one of the same version. The second repack of
    /// 2.14.3 is uploaded as Package `2.14.4-0.r.2`, above the first and below upstream's next
    /// release (OPS-operator-program-fleetctl §28).
    #[arg(long, value_name = "N", default_value_t = 1)]
    repack: u32,
}

/// The agents this tool knows how to fetch. Adding one is this enum, its [`Source`], and nothing
/// else — the rest of the tool works from what the source says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum AgentKind {
    /// The OpenTelemetry Collector, core distribution.
    #[value(name = "otelcol")]
    Otelcol,
    /// The OpenTelemetry Collector, Contrib distribution — the one carrying `opampextension`.
    #[value(name = "otelcol-contrib")]
    OtelcolContrib,
    /// The GLPI inventory agent.
    #[value(name = "glpi-agent")]
    GlpiAgent,
    /// This fleet's own Client — the package a Client updates *itself* from
    /// (CLT-self-update-one-lifecycle, CLT-installed-service-and-layout).
    #[value(name = "supervisor")]
    Supervisor,
}

/// Everything that differs between one upstream project and the next, in one place.
struct Source {
    /// The Agent type a Supervisor reports and a package Set is built for
    /// (PKG-signed-packages-and-delivery) — also this tool's default package name.
    service_name: &'static str,
    /// The GitHub repository whose tags name the versions.
    repo: &'static str,
}

impl AgentKind {
    fn source(self) -> Source {
        match self {
            AgentKind::Otelcol => Source {
                service_name: "otelcol",
                repo: "open-telemetry/opentelemetry-collector-releases",
            },
            AgentKind::OtelcolContrib => Source {
                service_name: "otelcol-contrib",
                repo: "open-telemetry/opentelemetry-collector-releases",
            },
            AgentKind::GlpiAgent => Source {
                service_name: "glpi-agent",
                repo: "glpi-project/glpi-agent",
            },
            // This repository's own releases. The Client is an Agent like any other
            // (CLT-self-update-one-lifecycle), so the artifact that updates it is fetched the way
            // every other agent's is — and by OPS-releases-glibc-floor-installers it is named and
            // packed like one too, which is what makes that possible.
            AgentKind::Supervisor => Source {
                service_name: "supervisor",
                repo: "mbrigl/opamp-fleet",
            },
        }
    }

    /// The version a tag names, or `None` when the tag is not a release of *this* agent.
    ///
    /// Each project spells its tags its own way, and one of them carries tags that are not releases
    /// at all: the Collector repository tags its builder and supervisor alongside
    /// (`cmd/builder/v0.158.0`). A pattern
    /// per source is what keeps those out of the list an operator picks from.
    fn version_of_tag(self, tag: &str) -> Option<String> {
        upstream::version_behind(self.tag_prefix(), self.tag_parts(), tag)
    }

    /// How many numeric parts a release tag of this project has behind its prefix: three for the
    /// Collectors and this project (`v0.158.0`, `version/1.2.3`), two or three for GLPI (`1.19`,
    /// `1.7.1`; CLT-glpi-agent-kind §7).
    fn tag_parts(self) -> std::ops::RangeInclusive<usize> {
        match self {
            AgentKind::GlpiAgent => 2..=3,
            AgentKind::Otelcol | AgentKind::OtelcolContrib | AgentKind::Supervisor => 3..=3,
        }
    }

    /// What each project puts in front of the version in its tags: `v`, the `version/` this
    /// project's release workflow creates them under (OPS-cargo-decides-product-version), and
    /// nothing at all for GLPI.
    fn tag_prefix(self) -> &'static str {
        match self {
            AgentKind::Otelcol | AgentKind::OtelcolContrib => "v",
            AgentKind::Supervisor => "version/",
            AgentKind::GlpiAgent => "",
        }
    }

    /// The tag a version came from — the reverse of [`version_of_tag`](Self::version_of_tag), for
    /// the `--version` flag, which takes the version an operator reads on the release page.
    fn tag_of_version(self, version: &str) -> String {
        format!("{}{version}", self.tag_prefix())
    }

    /// What one upstream version is called on each side: the tag it is fetched under, in
    /// upstream's own spelling, and the Package version it is uploaded as, written as SemVer
    /// (PKG-versions-high-water-mark-floor §6) — `1.19` is fetched as `v1.19` and becomes Package
    /// `1.19.0`.
    ///
    /// # Errors
    /// Returns the message to print when upstream's number cannot be written as SemVer.
    fn release_names(self, upstream: &str) -> Result<(String, String), String> {
        Ok((self.tag_of_version(upstream), package_version(upstream)?))
    }

    /// Whether this tool repacks the agent's artifact, rather than uploading it as upstream
    /// publishes it: only then can one version have a later repack
    /// (OPS-operator-program-fleetctl §28).
    fn repacked(self) -> bool {
        match self {
            // The Linux artifact is the AppImage's tree, repacked (CLT-glpi-agent-kind §7).
            AgentKind::GlpiAgent => true,
            AgentKind::Otelcol | AgentKind::OtelcolContrib | AgentKind::Supervisor => false,
        }
    }

    /// The systems this agent can be fetched for, as the agent menu states them.
    ///
    /// A hint, not the plan: what is actually offered comes from the release itself a step later.
    /// It is here because the menu asks for an agent before any of that is known, and picking one
    /// only to be told that it publishes nothing for the systems an operator runs is a round trip
    /// the operator should not have to make.
    ///
    /// The Collectors publish per platform and add new ones between releases, so naming their
    /// architectures here would be a table going stale — the operating systems are the honest
    /// answer, and the platform question that follows shows the release's own list.
    fn platforms(self) -> String {
        match self {
            AgentKind::Otelcol | AgentKind::OtelcolContrib => {
                "linux, darwin, windows — as the release publishes".to_string()
            }
            AgentKind::GlpiAgent => group_platforms([GLPI_LINUX, GLPI_WINDOWS].into_iter()),
            // Named rather than left to the release, unlike the Collectors': this is *this*
            // project's own build matrix (`.github/workflows/release.yml`), so it moves only when
            // this repository decides it should — and the column's question, "does it run on the
            // hosts I have", deserves the concrete answer where one can be given.
            AgentKind::Supervisor => group_platforms(SUPERVISOR_PLATFORMS.iter().copied()),
        }
    }

    /// Whether the release's assets have to be listed to plan the fetch. An agent whose artifacts
    /// are not assets of its GitHub release says no, sparing a request against a rate-limited
    /// API.
    fn needs_assets(self) -> bool {
        match self {
            AgentKind::Otelcol
            | AgentKind::OtelcolContrib
            | AgentKind::GlpiAgent
            | AgentKind::Supervisor => true,
        }
    }

    /// The line that introduces the per-platform hints printed when the fetch is done.
    ///
    /// Every other agent is installed by a Supervisor, which needs a block; this fleet's own Client
    /// is installed *by itself* over itself, and what admits that is a consent rather than a block
    /// (CLT-self-update-one-lifecycle). One sentence, so the hints below it read as the answer to
    /// it.
    fn install_hint(self) -> &'static str {
        match self {
            AgentKind::Supervisor => "What a Client needs to take these:",
            _ => "What a Supervisor needs to install these:",
        }
    }

    /// The Configurations this agent needs before it can do anything, typed the way
    /// `scripts/seed_test_configs.sh` types them — which is where these bodies come from, and why
    /// they agree with the `[[supervisor]]` blocks in `config/supervisor.toml` down to the file
    /// names.
    fn default_configurations(self) -> &'static [DefaultConfiguration] {
        // Each is stated for the `service.name` its Collector reports, so a Deployment holding it
        // fits it to that Agent type alone (SRV-deployments-and-pinned-rollouts); the Deployment's
        // Selector does the aiming.
        match self {
            AgentKind::Otelcol => &[DefaultConfiguration {
                name: "otelcol-conf",
                service_name: "otelcol",
                body: include_str!("../../../config/examples/otelcol-conf.yaml"),
            }],
            AgentKind::OtelcolContrib => &[DefaultConfiguration {
                name: "otelcol-contrib-conf",
                service_name: "otelcol-contrib",
                body: include_str!("../../../config/examples/otelcol-contrib-conf.yaml"),
            }],
            AgentKind::GlpiAgent => &[DefaultConfiguration {
                name: "glpi-agent-conf",
                service_name: "glpi-agent",
                body: include_str!("../../../config/examples/glpi-agent-conf.cfg"),
            }],
            // None. A Client is configured by `supervisor.toml` on its host — the one file the
            // fleet deliberately does not own (CLT-plugins-act-through-the-core admits only
            // `[[supervisor]]` blocks), and none of it has a default this tool could put on a
            // Server.
            AgentKind::Supervisor => &[],
        }
    }
}

/// An upstream version written as a Package version (PKG-versions-high-water-mark-floor §6): a
/// number with fewer than three numeric components is completed with `.0` (`1.19` becomes
/// `1.19.0`), and a leading zero is dropped from a numeric component (`24.04.1` becomes `24.4.1`).
/// Both keep upstream's order.
///
/// # Errors
/// Names the number when it cannot be written as SemVer this way.
fn package_version(upstream: &str) -> Result<String, String> {
    // The rule lives in the internal crate, so a kind that reports its program's version by it
    // agrees with the Package this tool names.
    fleet_core::version::written_as_semver(upstream).ok_or_else(|| {
        format!(
            "upstream's version {upstream:?} cannot be written as SemVer, which a Package \
             version is — fetch it by hand and upload it under a SemVer version you choose \
             in the same order"
        )
    })
}

/// The Package version of the `repack`-th repack of one upstream version, whose Package version
/// is `version` (OPS-operator-program-fleetctl §28). The first is the version
/// itself. A later one is `<major>.<minor>.<patch+1>-0.r.<n>`: a pre-release of the next patch, so
/// it orders above the first repack and below upstream's next release, and its repack number is a
/// numeric identifier, compared as a number. Build metadata would not do, since two versions that
/// differ only in it compare equal (PKG-versions-high-water-mark-floor §2), and the program keeps
/// reporting the version it is, which the Server offers a Package only above.
///
/// # Errors
/// Refuses a repack number below 1, a later repack of an agent this tool does not repack, and a
/// version that is not three numbers.
fn repack_version(agent: AgentKind, version: &str, repack: u32) -> Result<String, String> {
    if repack > 1 && !agent.repacked() {
        return Err(format!(
            "--repack is for an agent whose artifact this tool repacks; {} is uploaded as its \
             release publishes it, so a version of it has one artifact only",
            agent.source().service_name
        ));
    }
    numbered_repack(version, repack)
}

/// The numbering of [`repack_version`], whichever agent it is for.
fn numbered_repack(version: &str, repack: u32) -> Result<String, String> {
    match repack {
        0 => return Err("--repack counts from 1, the first repack of a version".to_string()),
        1 => return Ok(version.to_string()),
        _ => {}
    }
    let numbers: Vec<u64> = version
        .split('.')
        .map(|part| {
            (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        })
        .collect::<Option<_>>()
        .filter(|numbers: &Vec<u64>| numbers.len() == 3)
        .ok_or_else(|| {
            format!("a later repack of {version:?} cannot be numbered: it is not three numbers")
        })?;
    let next = numbers[2].checked_add(1).ok_or_else(|| {
        format!("a later repack of {version:?} cannot be numbered: no next patch")
    })?;
    Ok(format!("{}.{}.{next}-0.r.{repack}", numbers[0], numbers[1]))
}

/// A Configuration this tool puts on the Server beside the package, when the Server has none of
/// that name yet.
///
/// The body is compiled in rather than read from the repository: this tool is released as a binary
/// an operator runs anywhere (DEV-crates-cut-by-concern), so a file path beside it would be a
/// default that only works in a checkout.
struct DefaultConfiguration {
    /// The Configuration's name — also the file name its entry gets in the Supervisor's config
    /// directory, which is what the `[[supervisor]]` block has to name.
    name: &'static str,
    /// The Agent type this is for (SRV-deployments-and-pinned-rollouts §4); empty is every type.
    service_name: &'static str,
    body: &'static str,
}

/// One file to fetch, and where the SHA-256 it must match comes from.
struct Download {
    url: String,
    checksum: ChecksumSource,
}

/// One platform's artifact, planned before anything is downloaded.
struct Plan {
    /// The platform as *this fleet* names it (PKG-signed-packages-and-delivery), which is what the
    /// upload path carries.
    os: String,
    arch: String,
    /// What has to be fetched. Every one of them is verified before any of them is used.
    sources: Vec<Download>,
    /// What has to happen to the downloaded bytes before they are a package artifact.
    action: Action,
    /// The artifact's file name in `--out-dir`.
    out_name: String,
    /// What a `[[supervisor]]` block has to say to install it — or, for this fleet's own Client,
    /// what `[packages] self_update` has to say, since nothing supervises that one. Printed at the
    /// end, because it is the next thing an operator needs.
    ///
    /// For a **wrapped** agent it is the `type` alone (CLT-plugins-act-through-the-core): the
    /// Client's kind knows the program's name, where it sits in the tree, and how it is invoked, so
    /// this tool dictates no line for a host to transcribe. Those facts live in that agent's
    /// artifact document under `docs/artifacts/`, which the kind's own tests pin — the two ends of
    /// one artifact, kept in step by a red test rather than by a hint printed on a terminal.
    block_hint: String,
}

/// Where an artifact's published SHA-256 is found. Every source publishes one; no two publish it
/// the same way, and the Collector changed its mind at 0.158.0.
enum ChecksumSource {
    /// Files holding `<hash>  <name>` lines, `sha256sum` style — the artifact's line is looked up
    /// by name. GLPI's combined file, the Collector's pre-0.158 files.
    ///
    /// Several, because a release may split them: 0.157.0 keeps its Windows assets in a file of
    /// their own. Which file holds a given artifact is answered by looking, not by a rule about
    /// platforms that would need revisiting the next time upstream reorganises.
    Sums { urls: Vec<String> },
    /// A file holding one bare hex digest and nothing else — the Collector's per-asset sidecar
    /// from 0.158.0 on.
    BareDigest { url: String },
}

/// What happens between the download and the artifact.
enum Action {
    /// Nothing. The artifact is uploaded exactly as upstream published it, so the hash the fleet
    /// verifies is the hash on the release page (PKG-signed-packages-and-delivery).
    AsPublished,
    /// Extract the AppImage and repack the tree deterministically (CLT-glpi-agent-kind §6):
    /// upstream publishes no archive a Client can install for Linux.
    RepackAppImage { wrapper: String },
}

impl Action {
    /// Whether the artifact is this tool's repack rather than what upstream published: every
    /// action but [`AsPublished`](Self::AsPublished) is a kind's repack
    /// (OPS-operator-program-fleetctl).
    fn repacks(&self) -> bool {
        !matches!(self, Action::AsPublished)
    }
}

/// What a kind's plans are made from: the release as upstream and this tool name it, its assets,
/// and the command line, from which a kind reads what only it asks for.
struct Release<'a> {
    /// The version as upstream numbers it (`1.19`).
    version: &'a str,
    /// Upstream's tag of that version (`v0.158.0`).
    tag: &'a str,
    /// The Package version the artifacts are uploaded as, a later repack's included — what a
    /// repacked artifact is named by (PKG-versions-high-water-mark-floor §6).
    package_version: &'a str,
    /// The release's assets as `(name, url)`, empty for an agent that does not need them.
    assets: &'a [(String, String)],
    /// The command line, for a flag only one kind takes.
    #[allow(dead_code, reason = "a kind with a flag of its own reads it")]
    args: &'a Args,
}

/// `package fetch`: which agent, which version, which platforms, and whether to upload — each
/// asked for when its flag is missing.
///
/// # Errors
/// Returns the message to print when a download, a check or an upload fails.
pub async fn run(args: Args) -> Result<(), String> {
    // Built before anything is downloaded: a CA path with a typo is cheaper to hear about now than
    // after hundreds of megabytes.
    let server_client = server_http(args.cacert.as_deref())?;
    let agent = match args.agent {
        Some(agent) => agent,
        None => choose_agent()?,
    };
    let source = agent.source();

    let version = match args.version.clone() {
        Some(version) => version,
        None => choose_version(agent, &source).await?,
    };
    // The release is fetched under upstream's spelling, and named as a Package in SemVer — before
    // anything is downloaded, so a number that cannot be written so costs nothing.
    let (tag, package_version) = agent.release_names(&version)?;
    let package_version = repack_version(agent, &package_version, args.repack)?;

    let assets = if agent.needs_assets() {
        release_assets(&source, &tag).await?
    } else {
        Vec::new()
    };
    let release = Release {
        version: &version,
        tag: &tag,
        package_version: &package_version,
        assets: &assets,
        args: &args,
    };
    let available = plans(agent, &release).await?;
    if available.is_empty() {
        // For this project's own releases the likeliest reason is a known one, and saying it saves
        // the operator a trip to the release page: older releases carry another name and container,
        // and a Set built from those fits no Client reporting the type `supervisor` anyway
        // (CLT-installed-service-and-layout).
        let why = match agent {
            AgentKind::Supervisor => {
                " — a release from before the rename publishes \
                 `opamp-fleet-client_<version>_<os>_<arch>.7z`, which is a package no Client of \
                 this type installs"
            }
            _ => "",
        };
        return Err(format!(
            "{} {version} publishes nothing this tool can install{why}",
            source.service_name
        ));
    }
    let chosen = select_platforms(&available, &args.platforms)?;

    std::fs::create_dir_all(&args.out_dir)
        .map_err(|e| format!("cannot create {}: {e}", args.out_dir.display()))?;
    let mut produced: Vec<(&Plan, PathBuf)> = Vec::new();
    for plan in &chosen {
        let artifact = produce(plan, &args.out_dir).await?;
        produced.push((plan, artifact));
    }

    let server = upload_target(&args)?;
    if let Some(server) = &server {
        for (plan, artifact) in &produced {
            upload(
                &server_client,
                server,
                source.service_name,
                &package_version,
                plan,
                artifact,
            )
            .await?;
        }
        upload_default_configurations(&server_client, server, agent).await?;
    }

    eprintln!("\nDone. {}", agent.install_hint());
    for (plan, artifact) in &produced {
        eprintln!(
            "  {}/{}  {}\n      {}",
            plan.os,
            plan.arch,
            artifact.display(),
            plan.block_hint
        );
    }
    if server.is_none() {
        eprintln!(
            "\nNothing was uploaded. To do it later, create the package, PUT each artifact, sign \
             each entry, and put it in the deployment that should carry it:\n  \
             curl -X PUT -H 'Content-Type: application/json' -d '{{}}' \\\n       \
             <server>/api/v1/packages/{name}/{version}\n  \
             curl -X PUT --data-binary @<artifact> \\\n       \
             \"<server>/api/v1/packages/{name}/{version}/entries/<os>/<arch>\"\n  \
             curl -X PUT -H 'Content-Type: application/json' -d '{{\"signature\": \"<hex>\"}}' \\\n       \
             \"<server>/api/v1/packages/{name}/{version}/entries/<os>/<arch>/signature\"\n  \
             curl -X PUT <server>/api/v1/deployments/<ring>/packages/{name}/{version}\n  \
             curl -X POST <server>/api/v1/deployments/<ring>/rollout",
            name = source.service_name,
            version = package_version
        );
        // Silent for an agent that has none — the Client's own configuration is its host's
        // (CLT-plugins-act-through-the-core), so there is nothing here to offer and nothing to
        // apologise for.
        if !agent.default_configurations().is_empty() {
            eprintln!(
                "  The default configuration ({}) is not uploaded either; an upload puts it there \
                 when the Server has none of that name. Or seed it from config/examples/ with \
                 scripts/seed_test_configs.sh.",
                agent
                    .default_configurations()
                    .iter()
                    .map(|c| c.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    Ok(())
}

// ── The questions ───────────────────────────────────────────────────────────

/// Platform pairs as one menu line: `linux/amd64+arm64 windows/amd64`.
///
/// Grouped by operating system, and tightly, because the menu is one line per agent and a line
/// that wraps at eighty columns is one `dialoguer` redraws wrongly when the selection moves.
fn group_platforms<'p>(pairs: impl Iterator<Item = (&'p str, &'p str)>) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (os, arch) in pairs {
        match groups.iter_mut().find(|(name, _)| *name == os) {
            Some((_, arches)) => arches.push(arch),
            None => groups.push((os, vec![arch])),
        }
    }
    groups
        .iter()
        .map(|(os, arches)| format!("{os}/{}", arches.join("+")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The agent menu's lines, name and systems in two columns.
///
/// Its own function so the width rule below is testable against the very lines the menu shows,
/// rather than against a copy of them that drifts.
fn agent_menu_labels() -> Vec<String> {
    // Asked of clap rather than written out again. A second list of the same agents is how an
    // agent goes missing from this prompt while `--agent` accepts it: adding a variant is one
    // place, and the menu follows it whether or not anyone remembers this function.
    let agents = AgentKind::value_variants();
    // The systems beside each name, in a column: the choice that follows this one is a platform,
    // and an agent that publishes nothing for the systems an operator runs is better seen here
    // than after two more questions.
    let width = agents
        .iter()
        .map(|a| a.source().service_name.len())
        .max()
        .unwrap_or(0);
    agents
        .iter()
        .map(|a| {
            format!(
                "{name:<width$}  {platforms}",
                name = a.source().service_name,
                platforms = a.platforms()
            )
        })
        .collect()
}

fn choose_agent() -> Result<AgentKind, String> {
    let agents = AgentKind::value_variants();
    let labels = agent_menu_labels();
    let picked = Select::new()
        .with_prompt("Which agent")
        .items(&labels)
        .default(0)
        .interact()
        .map_err(|e| format!("cannot read the choice: {e}"))?;
    Ok(agents[picked])
}

async fn choose_version(agent: AgentKind, source: &Source) -> Result<String, String> {
    eprintln!("Reading the last releases of {} …", source.repo);
    let versions = recent_versions(agent, source).await?;
    if versions.is_empty() {
        return Err(format!("{} publishes no release tags", source.repo));
    }
    let picked = Select::new()
        .with_prompt("Which version")
        .items(&versions)
        .default(0)
        .interact()
        .map_err(|e| format!("cannot read the choice: {e}"))?;
    Ok(versions[picked].clone())
}

/// Picks the platforms to fetch: from `--platform` when given, by multi-select otherwise.
fn select_platforms<'p>(available: &'p [Plan], wanted: &[String]) -> Result<Vec<&'p Plan>, String> {
    if !wanted.is_empty() {
        return wanted
            .iter()
            .map(|w| {
                let (os, arch) = w
                    .split_once('/')
                    .ok_or_else(|| format!("{w:?} is not an os/arch pair"))?;
                // Folded as an asset's platform is, so the words an operator knows pick the
                // artifact the menu names canonically (PKG-signed-packages-and-delivery §6).
                let os = fleet_core::platform::os_token(os)?;
                let arch = fleet_core::platform::arch_token(arch)?;
                available
                    .iter()
                    .find(|p| p.os == os && p.arch == arch)
                    .ok_or_else(|| {
                        format!(
                            "this release publishes nothing for {w} (it has: {})",
                            available
                                .iter()
                                .map(|p| format!("{}/{}", p.os, p.arch))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })
            })
            .collect();
    }
    let labels: Vec<String> = available
        .iter()
        .map(|p| {
            if p.action.repacks() {
                format!("{}/{} (repacked)", p.os, p.arch)
            } else {
                format!("{}/{}", p.os, p.arch)
            }
        })
        .collect();
    let picked = MultiSelect::new()
        .with_prompt("Which platforms (space to select, enter to confirm)")
        .items(&labels)
        .interact()
        .map_err(|e| format!("cannot read the choice: {e}"))?;
    if picked.is_empty() {
        return Err("no platform selected".to_string());
    }
    Ok(picked.into_iter().map(|i| &available[i]).collect())
}

/// Where to upload, if anywhere. `--no-upload` answers it, `--server` answers it, and otherwise it
/// is a question — with the artifacts already written, so a "no" here has still produced them.
fn upload_target(args: &Args) -> Result<Option<String>, String> {
    if args.no_upload {
        return Ok(None);
    }
    if let Some(server) = &args.server {
        return Ok(Some(server.trim_end_matches('/').to_string()));
    }
    let wants = Confirm::new()
        .with_prompt("Upload these to a fleet Server")
        .default(false)
        .interact()
        .map_err(|e| format!("cannot read the answer: {e}"))?;
    if !wants {
        return Ok(None);
    }
    let url: String = Input::new()
        .with_prompt("Server base URL")
        .default("https://127.0.0.1:4321".to_string())
        .interact_text()
        .map_err(|e| format!("cannot read the answer: {e}"))?;
    Ok(Some(url.trim_end_matches('/').to_string()))
}

// ── Upstream ────────────────────────────────────────────────────────────────

/// The newest version of each of the last [`SERIES_SHOWN`] release series, newest first.
///
/// A *series* is a `major.minor` line, and only its newest patch is offered: nobody installing
/// 2.16 wants 2.16.3 when 2.16.5 exists, and an agent that patches often — five patches of one
/// series — would otherwise fill the whole list with one line and hide every version an
/// operator might actually be looking for. Where an agent's versions carry no patch number at all,
/// every version is its own series and this is simply the last three.
///
/// Tags rather than releases: a Collector release object carries hundreds of assets, so listing
/// twenty of them to read their names would move megabytes to answer a question tags answer in
/// kilobytes. The order is this tool's own — sorted by the numbers, not by whatever order the API
/// returned — so the newest is the newest whatever the repository's tagging history looks like.
async fn recent_versions(agent: AgentKind, source: &Source) -> Result<Vec<String>, String> {
    let url = format!(
        "https://api.github.com/repos/{}/tags?per_page=100",
        source.repo
    );
    let body = get_github(&url).await?;
    let mut versions: Vec<String> = upstream::tag_names(&body)
        .map_err(|e| format!("{url}: {e}"))?
        .iter()
        .filter_map(|name| agent.version_of_tag(name))
        .collect();
    versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    versions.dedup();
    Ok(newest_per_series(&versions))
}

/// The newest version of each of the last [`SERIES_SHOWN`] `major.minor` series, given a list
/// already sorted newest first — so the first version of a series encountered *is* its newest.
fn newest_per_series(versions: &[String]) -> Vec<String> {
    let mut newest = Vec::new();
    let mut series_seen: Vec<Vec<u64>> = Vec::new();
    for version in versions {
        // A version with no minor part is its own series, which is what makes an agent that
        // versions in two parts behave as "the last three versions" without a special case.
        let series: Vec<u64> = version_key(version).into_iter().take(2).collect();
        if series_seen.contains(&series) {
            continue;
        }
        series_seen.push(series);
        newest.push(version.clone());
        if newest.len() == SERIES_SHOWN {
            break;
        }
    }
    newest
}

/// A version's parts as numbers, so `0.9.0` sorts below `0.10.0` — which it does not as text.
fn version_key(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .collect()
}

/// The assets of one release: `(name, download URL)`.
async fn release_assets(source: &Source, tag: &str) -> Result<Vec<(String, String)>, String> {
    let url = format!(
        "https://api.github.com/repos/{}/releases/tags/{tag}",
        source.repo
    );
    let body = get_github(&url).await?;
    upstream::release_assets(&body)
        .map_err(|e| format!("{url}: {e}"))?
        .ok_or_else(|| format!("{} has no release {tag}", source.repo))
}

/// What this release offers, one entry per platform this fleet can name.
async fn plans(agent: AgentKind, release: &Release<'_>) -> Result<Vec<Plan>, String> {
    match agent {
        AgentKind::Otelcol | AgentKind::OtelcolContrib => {
            Ok(collector_plans(agent, release.version, release.assets))
        }
        AgentKind::GlpiAgent => Ok(glpi_plans(
            release.tag,
            release.package_version,
            release.assets,
        )),
        AgentKind::Supervisor => Ok(supervisor_plans(release.version, release.assets)),
    }
}

/// The Collector publishes `<dist>_<version>_<os>_<arch>.tar.gz` for every platform it supports,
/// so the platform list *is* the asset list — no table here goes stale when upstream adds one.
fn collector_plans(agent: AgentKind, version: &str, assets: &[(String, String)]) -> Vec<Plan> {
    let dist = agent.source().service_name;
    let prefix = format!("{dist}_{version}_");
    let mut plans = Vec::new();
    for (name, url) in assets {
        // `otelcol-contrib_…` also starts with `otelcol_`-like text under a naive check, so the
        // remainder is split off the full prefix and must be exactly `<os>_<arch>.tar.gz`.
        let Some((os, arch)) = platform_of(name, &prefix) else {
            continue;
        };
        let program = if os == "windows" {
            format!("{dist}.exe")
        } else {
            dist.to_string()
        };
        plans.push(Plan {
            os: os.clone(),
            arch,
            sources: vec![Download {
                url: url.clone(),
                checksum: collector_checksum(name, dist, assets),
            }],
            action: Action::AsPublished,
            out_name: name.clone(),
            block_hint: format!("binary = {program:?}  (type = \"collector\")"),
        });
    }
    plans.sort_by(|a, b| (&a.os, &a.arch).cmp(&(&b.os, &b.arch)));
    plans
}

/// The platforms this project's own release publishes, in the order its build matrix states them
/// (`.github/workflows/release.yml`). The agent menu names them
/// ([`AgentKind::platforms`]); what is actually fetched comes from the release's assets, so this
/// list understating a new target costs a menu line and never a download.
const SUPERVISOR_PLATFORMS: [(&str, &str); 5] = [
    ("linux", "amd64"),
    ("linux", "arm64"),
    ("darwin", "arm64"),
    ("darwin", "amd64"),
    ("windows", "amd64"),
];

/// This fleet's own Client, as its release publishes it: one `.tar.gz` per platform named
/// `supervisor_<version>_<os>_<arch>` (OPS-releases-glibc-floor-installers), holding the binary
/// under the name it is installed as. Nothing is repacked — the artifact *is* the package, which is
/// the point of packing the release with this project's own packer.
///
/// The `.deb`, `.rpm` and `.msi` of the same release are installers for a machine to run, not
/// artifacts a fleet distributes, so they are passed over exactly as the Collector's MSI is.
fn supervisor_plans(version: &str, assets: &[(String, String)]) -> Vec<Plan> {
    let package = AgentKind::Supervisor.source().service_name;
    let prefix = format!("{package}_{version}_");
    // One file for the whole release, written by the publish job from every artifact's own
    // checksum — `<hash>  <name>` lines, which is the shape `ChecksumSource::Sums` looks up by.
    let sums: Vec<String> = assets
        .iter()
        .filter(|(name, _)| name == "SHA256SUMS")
        .map(|(_, url)| url.clone())
        .collect();
    let mut plans = Vec::new();
    for (name, url) in assets {
        let Some((os, arch)) = platform_of(name, &prefix) else {
            continue;
        };
        plans.push(Plan {
            os,
            arch,
            sources: vec![Download {
                url: url.clone(),
                checksum: ChecksumSource::Sums { urls: sums.clone() },
            }],
            action: Action::AsPublished,
            out_name: name.clone(),
            // Not a `[[supervisor]]` block: a Client installs this one over itself, and what
            // admits that is the consent in its own `supervisor.toml`
            // (CLT-self-update-one-lifecycle), which takes only the package named after its Agent
            // type and stands by default, so most hosts need no line at all.
            block_hint: "[packages] self_update = true  (the default)".to_string(),
        });
    }
    plans.sort_by(|a, b| (&a.os, &a.arch).cmp(&(&b.os, &b.arch)));
    plans
}

/// The Collector's checksum, whichever way this release publishes it.
///
/// Up to 0.157.0 it was one file per distribution holding every asset's line; from 0.158.0 each
/// asset has a sidecar holding a bare digest. Both are release assets, so which one exists is
/// visible in the list rather than something to infer from the version number — a rule by version
/// would be wrong for exactly one release and no one would find out until it broke.
fn collector_checksum(asset: &str, dist: &str, assets: &[(String, String)]) -> ChecksumSource {
    let sidecar = format!("{asset}.sha256");
    if let Some((_, url)) = assets.iter().find(|(name, _)| *name == sidecar) {
        return ChecksumSource::BareDigest { url: url.clone() };
    }
    // Every combined file this distribution has, most specific first: 0.157.0 and earlier put the
    // Windows assets in `…_<dist>_windows_checksums.txt` and the rest in `…_<dist>_checksums.txt`.
    let prefix = format!("opentelemetry-collector-releases_{dist}_");
    let mut urls: Vec<String> = assets
        .iter()
        .filter(|(name, _)| name.starts_with(&prefix) && name.ends_with("checksums.txt"))
        .map(|(_, url)| url.clone())
        .collect();
    urls.sort_by_key(|url| std::cmp::Reverse(url.len()));
    ChecksumSource::Sums { urls }
}

/// The platform of GLPI's portable Windows zip, as published (CLT-glpi-agent-kind §7).
const GLPI_WINDOWS: (&str, &str) = ("windows", "amd64");

/// The platform of the tree repacked from GLPI's x86_64 AppImage (CLT-glpi-agent-kind §7).
const GLPI_LINUX: (&str, &str) = ("linux", "amd64");

/// GLPI publishes two self-contained builds: a portable zip for Windows, which travels as
/// published, and an AppImage for Linux, which is repacked (CLT-glpi-agent-kind §5 and §6).
/// Everything else in the release is an installer for a machine to run, not an artifact a fleet
/// installs.
///
/// The assets are named by upstream's `tag`. The repacked Linux artifact is this tool's own, so it
/// is named by the Package version it is uploaded as (PKG-versions-high-water-mark-floor §6),
/// which is also what the Packages tab reads out of a file name.
fn glpi_plans(tag: &str, package_version: &str, assets: &[(String, String)]) -> Vec<Plan> {
    let sums: Option<String> = assets
        .iter()
        .find(|(name, _)| *name == format!("glpi-agent-{tag}.sha256"))
        .map(|(_, url)| url.clone());
    let mut plans = Vec::new();

    // The zip's name changed case at 1.9 (`glpi-agent-1.8-x64.zip` → `GLPI-Agent-1.9-x64.zip`),
    // so it is matched case-insensitively rather than by a name that is right for some releases.
    if let Some((name, url)) = assets.iter().find(|(name, _)| {
        let lower = name.to_ascii_lowercase();
        lower == format!("glpi-agent-{tag}-x64.zip")
    }) {
        plans.push(Plan {
            os: GLPI_WINDOWS.0.to_string(),
            arch: GLPI_WINDOWS.1.to_string(),
            sources: vec![Download {
                url: url.clone(),
                checksum: ChecksumSource::Sums {
                    urls: sums.clone().into_iter().collect(),
                },
            }],
            action: Action::AsPublished,
            out_name: name.clone(),
            block_hint: "type = \"glpi\"  (docs/artifacts/glpi-agent.md)".to_string(),
        });
    }

    if let Some((_, url)) = assets
        .iter()
        .find(|(name, _)| *name == format!("glpi-agent-{tag}-x86_64.AppImage"))
    {
        plans.push(Plan {
            os: GLPI_LINUX.0.to_string(),
            arch: GLPI_LINUX.1.to_string(),
            sources: vec![Download {
                url: url.clone(),
                checksum: ChecksumSource::Sums {
                    urls: sums.into_iter().collect(),
                },
            }],
            action: Action::RepackAppImage {
                wrapper: format!("glpi-agent-{package_version}"),
            },
            out_name: format!("glpi-agent_{package_version}_linux_amd64.tar.gz"),
            block_hint: "type = \"glpi\"  (docs/artifacts/glpi-agent.md)".to_string(),
        });
    }
    plans
}

// ── Producing an artifact ───────────────────────────────────────────────────

/// Downloads one platform's artifact, verifies it against what upstream published, and applies
/// whatever [`Action`] the plan carries. Returns the file that is now ready to upload.
async fn produce(plan: &Plan, out_dir: &Path) -> Result<PathBuf, String> {
    eprintln!("\n{}/{}", plan.os, plan.arch);
    let mut fetched = Vec::new();
    for source in &plan.sources {
        let downloaded = out_dir.join(
            Path::new(&source.url)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| plan.out_name.clone()),
        );
        eprintln!("  downloading {} …", source.url);
        download_within(&source.url, &downloaded, MAX_ARTIFACT).await?;

        let published = published_sha256(&source.checksum, &downloaded).await?;
        let actual = hex::encode(sha256_file(&downloaded)?);
        if actual != published {
            // The file stays for inspection: a mismatch is either a truncated download or
            // something that deserves a look, and deleting the evidence serves neither.
            return Err(format!(
                "{} does not match the SHA-256 upstream published\n  upstream: {published}\n  \
                 downloaded: {actual}",
                downloaded.display()
            ));
        }
        eprintln!("  verified against upstream's SHA-256");
        fetched.push(downloaded);
    }
    // Every plan has exactly one; the ones that act on "the download" mean this.
    let downloaded = fetched
        .first()
        .cloned()
        .ok_or_else(|| "a plan with nothing to fetch".to_string())?;

    // A kind that repacks answers its step here; the rest of a repack is the same for every kind.
    let artifact = out_dir.join(&plan.out_name);
    let repacked: Option<Result<(), String>> = match &plan.action {
        Action::AsPublished => None,
        Action::RepackAppImage { wrapper } => {
            Some(repack_appimage(&downloaded, wrapper, &artifact))
        }
    };
    let Some(repacked) = repacked else {
        eprintln!("  as published — the fleet verifies upstream's own hash");
        return Ok(downloaded);
    };
    repacked?;
    // What was downloaded was a means, not a result; leaving it beside the artifact invites
    // uploading the wrong file.
    for file in &fetched {
        let _ = std::fs::remove_file(file);
    }
    eprintln!(
        "  repacked  sha256 {}",
        hex::encode(sha256_file(&artifact)?)
    );
    Ok(artifact)
}

/// The SHA-256 upstream published for this artifact, from whichever form the source uses.
async fn published_sha256(source: &ChecksumSource, artifact: &Path) -> Result<String, String> {
    let urls = match source {
        ChecksumSource::BareDigest { url } => {
            let text = String::from_utf8(get_bytes_within(url, MAX_CHECKSUM_FILE).await?)
                .map_err(|_| format!("{url} is not a checksum file"))?;
            return Ok(upstream::bare_digest(&text));
        }
        ChecksumSource::Sums { urls } => urls,
    };
    if urls.is_empty() {
        return Err("upstream published no checksum for this artifact".to_string());
    }
    for url in urls {
        let text = String::from_utf8(get_bytes_within(url, MAX_CHECKSUM_FILE).await?)
            .map_err(|_| format!("{url} is not a checksum file"))?;
        if let Some(hash) = parse_sums(&text, artifact) {
            return Ok(hash);
        }
    }
    Err(format!(
        "none of the checksum files upstream published has a line for {} ({})",
        artifact.file_name().unwrap_or_default().to_string_lossy(),
        urls.join(", ")
    ))
}

/// The program that extracts the AppImage's file system: `unsquashfs`, of squashfs-tools.
const UNSQUASHFS: &str = "unsquashfs";

/// The oldest `unsquashfs` the repack runs (CLT-glpi-agent-kind §6). Older squashfs-tools
/// write outside the destination for a crafted file system: CVE-2021-40153, fixed in 4.5, and
/// CVE-2021-41072, the incomplete fix of it, fixed in 4.5.1.
const UNSQUASHFS_MINIMUM: (u32, u32, u32) = (4, 5, 1);

/// Extracts the AppImage's file system and packs the tree it holds (CLT-glpi-agent-kind §6).
///
/// The AppImage is upstream's only self-contained Linux build, and extracting it here is what
/// spares every fleet host the FUSE dependency — or the re-extraction on every start that avoiding
/// FUSE otherwise costs. **The AppImage is never run**: it is an ELF program with a squashfs file
/// system appended, and running it — `--appimage-extract` included — would execute code from a
/// download on the operator's host. The file system starts where the ELF ends, which its header
/// says, and `unsquashfs` reads it from there as data.
fn repack_appimage(appimage: &Path, wrapper: &str, out: &Path) -> Result<(), String> {
    repack_appimage_with(UNSQUASHFS, appimage, wrapper, out)
}

/// [`repack_appimage`] with the extracting program named, so a test can name a stand-in.
///
/// The staging directory holds the whole extracted tree, about 248 MB for GLPI, so it is removed
/// whether the repack succeeds or not. It is named beside the artifact, and a path already there
/// is refused rather than removed: it may be an operator's.
fn repack_appimage_with(
    program: &str,
    appimage: &Path,
    wrapper: &str,
    out: &Path,
) -> Result<(), String> {
    let (offset, inodes) = appimage_file_system(appimage)?;
    admit_inodes(appimage, inodes)?;
    require_unsquashfs(program)?;
    let staging = out.with_extension("staging");
    if std::fs::symlink_metadata(&staging).is_ok() {
        return Err(format!(
            "{} already exists; the repack stages the extracted tree there and removes it after, \
             so move it away first",
            staging.display()
        ));
    }
    std::fs::create_dir(&staging)
        .map_err(|e| format!("cannot create {}: {e}", staging.display()))?;
    let tree = staging.join("squashfs-root");
    eprintln!("  extracting the AppImage's file system …");
    let packed = extract_squashfs(program, appimage, offset, &tree)
        .and_then(|()| pack_extracted(&tree, wrapper, out));
    let _ = std::fs::remove_dir_all(&staging);
    packed
}

/// The one absolute link the repacked GLPI tree keeps, the host loader's of upstream's default
/// runtime, by the path and target the `glpi` kind names (CLT-glpi-agent-kind §6). It is
/// stated here, not taken from the kind: the kind is the Client's, and the tool depends on neither
/// end (DEV-crates-cut-by-concern §6). Two tests hold both sides to the same link
/// (CLT-plugins-act-through-the-core §26):
/// `the_glpi_tree_keeps_the_link_the_kind_names` here, `the_defaults_are_the_artifacts` in the
/// kind.
const GLPI_TREE_LINKS: &[KeptLink] = &[KeptLink {
    path: "runtime/default/lib64/ld-linux-x86-64.so.2",
    target: "/lib64/ld-linux-x86-64.so.2",
}];

/// Packs the tree extracted from the AppImage as upstream built it, without its desktop icon, and
/// refuses one without the entry point the kind runs (CLT-glpi-agent-kind §6). The one
/// absolute link the tree keeps is [`GLPI_TREE_LINKS`]; every other link leading out fails the
/// pack.
///
/// The download is upstream's, checked only against a checksum from the same release, so nothing
/// here follows a link it holds: the tree's root, `.DirIcon` and `AppRun` are each asked what they
/// are themselves, and `.DirIcon` is removed only as a link or a file, which removes no target.
fn pack_extracted(tree: &Path, wrapper: &str, out: &Path) -> Result<(), String> {
    let what = |path: &Path| std::fs::symlink_metadata(path).map(|meta| meta.file_type());
    if !what(tree).is_ok_and(|kind| kind.is_dir()) {
        return Err(format!(
            "the extracted tree {} is no directory",
            tree.display()
        ));
    }
    // The desktop icon is a link to the icon by another name, which no agent reads; the core's
    // repack would carry it as a second copy of the icon.
    let icon = tree.join(".DirIcon");
    if what(&icon).is_ok_and(|kind| kind.is_symlink() || kind.is_file()) {
        std::fs::remove_file(&icon)
            .map_err(|e| format!("cannot remove {}: {e}", icon.display()))?;
    }
    if !what(&tree.join("AppRun")).is_ok_and(|kind| kind.is_file()) {
        return Err("the extracted tree has no AppRun, as a file of its own".to_string());
    }
    eprintln!("  packing the tree …");
    pack_tree(tree, wrapper, GLPI_TREE_LINKS, out)
}

/// The version `unsquashfs -version` names on its first line, `unsquashfs version 4.5.1
/// (2022/03/17)`: two or three numeric parts, a missing third read as 0. Anything else, a
/// `4.5-git` among it, names none.
fn unsquashfs_version(banner: &str) -> Option<(u32, u32, u32)> {
    let mut words = banner.trim_start().lines().next()?.split_whitespace();
    if words.next()? != "unsquashfs" || words.next()? != "version" {
        return None;
    }
    let parts: Vec<&str> = words.next()?.split('.').collect();
    let numeric = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !(2..=3).contains(&parts.len()) || !parts.iter().all(numeric) {
        return None;
    }
    let part = |at: usize| parts.get(at).map_or(Some(0), |p| p.parse().ok());
    Some((part(0)?, part(1)?, part(2)?))
}

/// Whether the banner `program -version` printed names [`UNSQUASHFS_MINIMUM`] or later, and if
/// not, what the operator is told.
fn unsquashfs_admitted(program: &str, banner: &str) -> Result<(), String> {
    let (major, minor, patch) = UNSQUASHFS_MINIMUM;
    let needed = format!(
        "the repack needs squashfs-tools {major}.{minor}.{patch} or later, which fixes \
         CVE-2021-40153 and CVE-2021-41072 — install it, or fetch the Linux artifact on a host \
         that has it"
    );
    match unsquashfs_version(banner) {
        Some(found) if found >= UNSQUASHFS_MINIMUM => Ok(()),
        Some((a, b, c)) => Err(format!("`{program}` is version {a}.{b}.{c}; {needed}")),
        None => {
            // Quoted and cut short: the line comes from a program on PATH, not from this tool.
            let first: String = banner
                .trim_start()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(80)
                .collect();
            Err(format!(
                "`{program} -version` names no version this tool can read ({first:?}); {needed}"
            ))
        }
    }
}

/// Asks `program` for its version and refuses one below [`UNSQUASHFS_MINIMUM`], before it is
/// handed anything to extract.
fn require_unsquashfs(program: &str) -> Result<(), String> {
    let output = std::process::Command::new(program)
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| cannot_run(program, &e))?;
    unsquashfs_admitted(program, &String::from_utf8_lossy(&output.stdout))
}

/// What the operator is told when `program` does not start: a host without it is told which
/// program the repack needs, rather than meeting a bare "No such file or directory".
fn cannot_run(program: &str, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => format!(
            "this repack needs `{program}` (squashfs-tools) on PATH, which extracts the \
             AppImage's file system without running it — install it, or fetch the Linux \
             artifact on a host that has it"
        ),
        _ => format!("cannot run `{program}`: {e}"),
    }
}

/// Where the squashfs file system of the type-2 AppImage at `appimage` begins, and how many inodes
/// its superblock states (CLT-glpi-agent-kind §6). The headers are read by
/// [`upstream::squashfs_offset`] and [`upstream::squashfs_inodes`], each at its fixed length.
///
/// Refused unless the file is a 64-bit little-endian ELF carrying the AppImage type-2 mark and a
/// squashfs superblock starts where its program ends, so nothing else is handed to `unsquashfs`
/// as an AppImage.
fn appimage_file_system(appimage: &Path) -> Result<(u64, u32), String> {
    use std::io::{Read, Seek, SeekFrom};
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", appimage.display());
    let not_one = |why: &str| format!("{} is not a type-2 AppImage: {why}", appimage.display());
    let mut file = std::fs::File::open(appimage).map_err(cannot)?;
    // A short file reads short, and the parser names it.
    let mut header = Vec::with_capacity(upstream::ELF_HEADER_LEN);
    (&mut file)
        .take(upstream::ELF_HEADER_LEN as u64)
        .read_to_end(&mut header)
        .map_err(cannot)?;
    let offset = upstream::squashfs_offset(&header).map_err(not_one)?;
    let mut head = Vec::with_capacity(upstream::SUPERBLOCK_HEAD_LEN);
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| {
            (&mut file)
                .take(upstream::SUPERBLOCK_HEAD_LEN as u64)
                .read_to_end(&mut head)
        })
        .map_err(|_| not_one("nothing follows its ELF program"))?;
    let inodes = upstream::squashfs_inodes(&head).map_err(not_one)?;
    Ok((offset, inodes))
}

/// Refuses a file system whose superblock states more inodes than a tree package may carry
/// members (PKG-signed-packages-and-delivery §57), before `unsquashfs` writes any of it
/// (CLT-glpi-agent-kind §6). Every file, directory and link is an inode, and the pack drops only
/// the links that name nothing and `.DirIcon`, so such a tree would nearly always fail the pack
/// all the same, after the whole extraction.
fn admit_inodes(appimage: &Path, inodes: u32) -> Result<(), String> {
    if usize::try_from(inodes).map_or(true, |n| n > MAX_TREE_MEMBERS) {
        return Err(format!(
            "{} holds a file system of {inodes} inodes, more than the {MAX_TREE_MEMBERS} members \
             a package may carry; nothing was extracted",
            appimage.display()
        ));
    }
    Ok(())
}

/// Extracts the squashfs file system that starts `offset` bytes into `image` to `dest`, which
/// must not exist yet, with `unsquashfs` — the program named `program`, a parameter so a test can
/// name one that is missing or a stand-in.
fn extract_squashfs(program: &str, image: &Path, offset: u64, dest: &Path) -> Result<(), String> {
    let output = std::process::Command::new(program)
        .args(["-no-progress", "-quiet", "-no-xattrs", "-offset"])
        .arg(offset.to_string())
        .arg("-dest")
        .arg(dest)
        .arg(image)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| cannot_run(program, &e))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let reason = said
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map_or("no output", str::trim);
        return Err(format!(
            "`{program}` could not extract {}: {reason}",
            image.display()
        ));
    }
    Ok(())
}

/// Packs a directory as a `.tar.gz` a Client can install as a tree — deterministically, with every
/// link resolved, and with nothing from outside the tree (OPS-operator-program-fleetctl).
///
/// Determinism is not tidiness: the fleet decides whether to distribute by content hash, so an
/// artifact that differed by when it was packed would be a rollout nobody asked for. Times, owners
/// and order are therefore fixed, exactly as `package pack` fixes them for one file.
///
/// Links are resolved rather than carried because a tree package refuses them
/// (PKG-signed-packages-and-delivery): what a link names is not where it sits, which is the one
/// thing a path check cannot judge. A link is resolved inside the tree alone, and one that leads
/// out of it fails the pack before anything is written: following it would put the operator's own
/// files into an artifact the operator then signs, and make its bytes depend on the host that
/// packed it. So does anything that is neither a file nor a directory, which a pack could only hang
/// on or read from outside the tree. A link pointing at nothing inside the tree is dropped.
///
/// The one exception is `kept`, the absolute links the kind names by their exact path in the tree
/// and their exact target (OPS-operator-program-fleetctl §27): each is packed
/// as that link, read from the tree and never followed, and the Client creates exactly those. A
/// link at a named path with another target leads out like any other.
fn pack_tree(root: &Path, wrapper: &str, kept: &[KeptLink], out: &Path) -> Result<(), String> {
    let mut members = Vec::new();
    let mut refused = std::collections::BTreeMap::new();
    // The root is the first ancestor: a link back up to it is a cycle like any other.
    collect_members(
        root,
        Path::new(""),
        Path::new(""),
        kept,
        &mut members,
        &mut vec![PathBuf::new()],
        &mut refused,
    )?;
    if !refused.is_empty() {
        // Quoted and escaped: the names come from upstream and reach the operator's terminal.
        let entries: Vec<&str> = refused.values().map(String::as_str).collect();
        return Err(format!(
            "{root:?} cannot be repacked, since a repack carries only the files and directories \
             of its own tree: {}",
            entries.join(", ")
        ));
    }
    members.sort();

    let file =
        std::fs::File::create(out).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    let written = write_members(root, wrapper, &members, file, out);
    if written.is_err() {
        // Half an artifact is one somebody might sign.
        let _ = std::fs::remove_file(out);
    }
    written
}

/// Writes the members, in the order given, into `file` as a gzipped tar.
fn write_members(
    root: &Path,
    wrapper: &str,
    members: &[(PathBuf, Member)],
    file: std::fs::File,
    out: &Path,
) -> Result<(), String> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        file,
        flate2::Compression::default(),
    ));
    for (name, member) in members {
        let inside = Path::new(wrapper).join(name);
        let mut header = tar::Header::new_gnu();
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        let real = match member {
            Member::Dir(_) => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                header.set_mode(0o755);
                header.set_cksum();
                builder
                    .append_data(&mut header, &inside, std::io::empty())
                    .map_err(|e| format!("cannot pack {}: {e}", inside.display()))?;
                continue;
            }
            // A kept link is stored as the link it is, with the mode every link has.
            Member::Link(target) => {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                header.set_mode(0o777);
                builder
                    .append_link(&mut header, &inside, target)
                    .map_err(|e| format!("cannot pack {}: {e}", inside.display()))?;
                continue;
            }
            Member::File(real) => real,
        };
        // `real` holds no link, so what is opened is the member the walk judged.
        let full = root.join(real);
        let source = std::fs::File::open(&full)
            .map_err(|e| format!("cannot read {}: {e}", full.display()))?;
        let meta = source
            .metadata()
            .map_err(|e| format!("cannot read {}: {e}", full.display()))?;
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(meta.len());
        header.set_mode(mode_of(&meta));
        header.set_cksum();
        builder
            .append_data(&mut header, &inside, source)
            .map_err(|e| format!("cannot pack {}: {e}", inside.display()))?;
    }
    builder
        .into_inner()
        .map_err(|e| format!("cannot finish {}: {e}", out.display()))?
        .finish()
        .map_err(|e| format!("cannot finish {}: {e}", out.display()))?;
    Ok(())
}

/// What one member of a repack is: a directory or a file, by the path inside the tree it is read
/// from, which holds no link, or a link the kind keeps, by its target.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Member {
    Dir(PathBuf),
    File(PathBuf),
    Link(PathBuf),
}

/// Every member under the directory packed as `name` and read from `real` — directories included,
/// because a tree keeps its shape. A member is its name in the artifact and what it is; the name
/// and the path it is read from differ for everything reached through a linked directory. A link
/// `kept` names is a member at its own path only, never reached through a linked directory. A link
/// that leads out of the tree, and anything that is neither a file nor a directory, is no member
/// but goes into `refused`, keyed by its own path in the tree and saying what it is. The member cap
/// is checked as each member is found, so a tree whose links multiply its paths stops at the cap
/// rather than after the whole walk.
///
/// Links are followed, and that is the whole difficulty. A link to a *directory* has to be
/// descended into and packed **at the name the link carries**, because that name is one the agent
/// uses: a tree may reach its Perl library through `usr/share/perl/5.26`, a link to
/// `5.26.1`, and a tree where that path is an empty directory is one whose agent cannot find a
/// single module. So the contents are packed under both names, exactly as `tar -h` writes them.
///
/// Following links makes a cycle possible, and the guard has to be the *ancestors* of the walk
/// rather than everywhere it has already been: a link pointing back up is a cycle and is not
/// followed — it is packed as an empty directory under its name — while a second path to the same
/// directory is legitimate duplication and must be packed again. Deduplicating by real path
/// instead would leave one of the two names empty — and which one, on directory-read order, which
/// is nobody's guarantee.
fn collect_members(
    root: &Path,
    name: &Path,
    real: &Path,
    kept: &[KeptLink],
    into: &mut Vec<(PathBuf, Member)>,
    ancestors: &mut Vec<PathBuf>,
    refused: &mut std::collections::BTreeMap<PathBuf, String>,
) -> Result<(), String> {
    let dir = root.join(real);
    for entry in
        std::fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?
    {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        let member = name.join(entry.file_name());
        let own = real.join(entry.file_name());
        if member == own && entry.file_type().is_ok_and(|kind| kind.is_symlink()) {
            let target = std::fs::read_link(entry.path())
                .map_err(|e| format!("cannot read {}: {e}", own.display()))?;
            if hivevm_archive::tree::is_kept(kept, &own, &target) {
                into.push((member, Member::Link(target)));
                if into.len() > MAX_TREE_MEMBERS {
                    return Err(format!(
                        "the tree holds more than the {MAX_TREE_MEMBERS} members a package may \
                         carry"
                    ));
                }
                continue;
            }
        }
        // Resolving rather than reading the entry itself: what matters is what the member *is*
        // once the link is followed, because that is what gets packed.
        let (resolved, is_dir) = match resolve_inside(root, real, Path::new(&entry.file_name()))? {
            Resolution::Inside { real, is_dir } => (real, is_dir),
            // A dangling link, which is where the AppImage's Debian leftovers go.
            Resolution::Nothing => continue,
            Resolution::LeadsOut => {
                let target = std::fs::read_link(entry.path())
                    .map_err(|e| format!("cannot read {}: {e}", own.display()))?;
                let says = format!("{own:?} -> {target:?} leads out of the tree");
                refused.insert(own, says);
                continue;
            }
            // A pipe would hang the pack and a device would be read from outside the tree.
            Resolution::Special => {
                let says = format!("{own:?} is neither a file nor a directory");
                refused.insert(own, says);
                continue;
            }
        };
        let what = if is_dir {
            Member::Dir(resolved.clone())
        } else {
            Member::File(resolved.clone())
        };
        into.push((member.clone(), what));
        if into.len() > MAX_TREE_MEMBERS {
            return Err(format!(
                "the tree holds more than the {MAX_TREE_MEMBERS} members a package may carry"
            ));
        }
        if !is_dir || ancestors.contains(&resolved) {
            continue;
        }
        ancestors.push(resolved.clone());
        collect_members(root, &member, &resolved, kept, into, ancestors, refused)?;
        ancestors.pop();
    }
    Ok(())
}

/// What a path of the tree is once every link on it is followed inside the tree.
enum Resolution {
    /// A file or directory inside the tree, by its path relative to the root, which holds no link.
    Inside { real: PathBuf, is_dir: bool },
    /// Nothing inside the tree: a dangling link, a path through a file, or a loop of links.
    Nothing,
    /// The path climbs above the root, or meets a link with an absolute target.
    LeadsOut,
    /// Something inside the tree that is neither a file nor a directory: a pipe, a socket, a
    /// device.
    Special,
}

/// How many links one resolution follows before it counts as a loop — the bound Linux puts on one
/// path lookup.
const MAX_LINK_HOPS: usize = 40;

/// Resolves `path`, taken relative to `base` — a directory of the tree, by a path that holds no
/// link — by following every link on it inside the tree alone. The file system is only asked what
/// each component is, never to follow a link itself, so nothing outside the tree is ever read.
///
/// A `..` above the root or an absolute target leads out, and so does a path that climbs above the
/// root past a component that does not exist: whether a link leads out is the tree's to say, not
/// the host's.
fn resolve_inside(root: &Path, base: &Path, path: &Path) -> Result<Resolution, String> {
    use std::path::Component;
    // Components still to resolve, the next one last; `None` if the path is absolute.
    fn components(path: &Path) -> Option<Vec<std::ffi::OsString>> {
        let mut parts = Vec::new();
        for component in path.components() {
            match component {
                Component::Normal(part) => parts.push(part.to_os_string()),
                Component::ParentDir => parts.push("..".into()),
                Component::CurDir => {}
                Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        parts.reverse();
        Some(parts)
    }

    let mut here: Vec<std::ffi::OsString> = base
        .components()
        .map(|c| c.as_os_str().to_os_string())
        .collect();
    let Some(mut pending) = components(path) else {
        return Ok(Resolution::LeadsOut);
    };
    let mut hops = 0;
    // Whether `here` is a directory; once a component names nothing, the rest of the path is read
    // as text, only to learn whether it climbs out.
    let mut is_dir = true;
    let mut special = false;
    let mut nothing = false;
    while let Some(part) = pending.pop() {
        if part == ".." {
            nothing |= !is_dir;
            if here.pop().is_none() {
                return Ok(Resolution::LeadsOut);
            }
            is_dir = true;
            special = false;
            continue;
        }
        nothing |= !is_dir;
        here.push(part);
        if nothing {
            continue;
        }
        let full = root.join(here.iter().collect::<PathBuf>());
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                nothing = true;
                continue;
            }
            Err(e) => return Err(format!("cannot read {}: {e}", full.display())),
        };
        if !meta.file_type().is_symlink() {
            is_dir = meta.is_dir();
            special = !is_dir && !meta.is_file();
            continue;
        }
        hops += 1;
        if hops > MAX_LINK_HOPS {
            return Ok(Resolution::Nothing);
        }
        let target = std::fs::read_link(&full)
            .map_err(|e| format!("cannot read {}: {e}", full.display()))?;
        // The target is taken relative to the directory holding the link.
        here.pop();
        let Some(mut further) = components(&target) else {
            return Ok(Resolution::LeadsOut);
        };
        pending.append(&mut further);
    }
    if nothing {
        return Ok(Resolution::Nothing);
    }
    if special {
        return Ok(Resolution::Special);
    }
    Ok(Resolution::Inside {
        real: here.iter().collect(),
        is_dir,
    })
}

/// The mode to store, normalized (OPS-operator-program-fleetctl §27):
/// `0o755` for a file any execute bit is set on, `0o644` for every other, so no write bit beyond
/// the owner's and no setuid, setgid or sticky bit upstream set reaches the signed artifact. Off
/// Unix it is a decision rather than a reading: a tar written on Windows has no mode to carry, and
/// a tree whose programs arrive unexecutable is a tree that will not run.
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            0o644
        } else {
            0o755
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        0o755
    }
}

// ── The Server ──────────────────────────────────────────────────────────────

/// Creates the Set if it is not there and stores this platform's artifact as its entry
/// (PKG-signed-packages-and-delivery). Nothing is distributed by either call: a Set reaches an
/// Agent only through a rollout act (SRV-deployments-and-pinned-rollouts), which stays the
/// operator's.
async fn upload(
    client: &reqwest::Client,
    server: &str,
    service_name: &str,
    version: &str,
    plan: &Plan,
    artifact: &Path,
) -> Result<(), String> {
    let set = format!("{server}/api/v1/packages/{service_name}/{version}");
    eprintln!("  creating the Set at {set} …");
    put_json(client, &set, "{}".to_string()).await?;

    let entry = format!("{set}/entries/{}/{}", plan.os, plan.arch);
    eprintln!("  uploading {} …", artifact.display());
    let bytes =
        std::fs::read(artifact).map_err(|e| format!("cannot read {}: {e}", artifact.display()))?;
    let response = match client.put(&entry).body(bytes).send().await {
        Ok(response) => response,
        Err(e) => return Err(refusal_behind(client, &entry, &e).await),
    };
    expect_ok(response, &entry).await?;
    eprintln!(
        "  stored as the {}/{} entry — and it reaches nobody yet: it is unsigned, and a package \
         aims at nothing by itself. Sign the entry on the Packages tab (or PUT its …/signature), \
         then put it in a deployment when it should reach hosts:\n    \
         curl -X PUT <server>/api/v1/deployments/<ring>/packages/{}/{}",
        plan.os, plan.arch, service_name, version
    );
    Ok(())
}

/// Puts this agent's default Configurations beside the package — **only the ones the Server does
/// not already have**.
///
/// A package alone leaves an Agent with nothing to run: the Supervisor holds at "awaiting
/// configuration" until a Configuration of the name its block reads arrives. Uploading the default
/// with the package closes that gap in the same act.
///
/// Two rules keep it from being a surprise. **An existing Configuration is never touched** — the
/// name is asked for first, and one that answers is left exactly as the operator left it, edits and
/// all. And **nothing is distributed**: saving only saves (SRV-deployments-and-pinned-rollouts),
/// and a Configuration reaches an Agent only through a Deployment that holds it
/// (SRV-deployments-and-pinned-rollouts), so the default reaches no Agent until an operator reads
/// it, puts it into a Deployment and presses that Deployment's rollout. That matters here, because
/// these bodies are starting points with example values in them — a parent host to correct, a
/// plugin path to confirm.
async fn upload_default_configurations(
    client: &reqwest::Client,
    server: &str,
    agent: AgentKind,
) -> Result<(), String> {
    for config in agent.default_configurations() {
        let url = format!("{server}/api/v1/configurations/{}", config.name);
        if configuration_exists(client, &url).await? {
            eprintln!("  {} is already on the Server — left as it is", config.name);
            continue;
        }
        let spec = serde_json::json!({
            "body": config.body,
            "service_name": config.service_name,
        });
        eprintln!("  storing the default configuration {} …", config.name);
        put_json(client, &url, spec.to_string()).await?;
        eprintln!(
            "  saved — read it over, put it into the deployment that should carry it and press \
             that deployment's rollout when it should reach hosts, since it carries example values"
        );
    }
    Ok(())
}

/// Whether the Server already holds a Configuration of this name. `404` is the answer that means
/// "no"; anything else that is not a success is an answer this tool must not read past — a Server
/// that refuses the question would otherwise have a default written over the top of what it holds.
async fn configuration_exists(client: &reqwest::Client, url: &str) -> Result<bool, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("cannot reach {url}: {}", because(&e)))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    expect_ok(response, url).await.map(|()| true)
}

async fn put_json(client: &reqwest::Client, url: &str, body: String) -> Result<(), String> {
    let response = client
        .put(url)
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("cannot reach {url}: {}", because(&e)))?;
    expect_ok(response, url).await
}

/// Why an upload never came back with a status.
///
/// The Server refuses some uploads *before* it reads a byte of the body — an identity nobody
/// created, a Set already assigned and therefore immutable (SRV-deployments-and-pinned-rollouts), a
/// store at its ceiling (PKG-signed-packages-and-delivery). With hundreds of megabytes already in
/// flight and no `Expect: 100-continue` to hold them back — HTTP's own remedy for exactly this,
/// which this client does not speak — that response races the upload, the connection resets, and
/// what arrives here is a transport error carrying no status at all. Reporting it as "cannot reach"
/// would name the one thing that is not the problem: the Server answered, and said why.
///
/// So ask a second time with an empty artifact. The pre-body checks are the same ones and they run
/// again, but the request is small enough to survive the trip. An empty artifact is itself refused
/// (`400`), so the probe can never store anything — and a `400` is the answer that carries no news:
/// it means the checks passed and the Server got as far as the body, leaving the transport error as
/// the real story.
async fn refusal_behind(client: &reqwest::Client, entry: &str, error: &reqwest::Error) -> String {
    if let Ok(response) = client.put(entry).body(Vec::new()).send().await {
        let status = response.status();
        if status != reqwest::StatusCode::BAD_REQUEST {
            return answered(entry, status, &refusal_text(response, entry).await);
        }
    }
    format!("cannot reach {entry}: {}", because(error))
}

/// A transport error with the cause that explains it. `reqwest::Error` displays only its own layer
/// — "error sending request for url (…)" — while the sentence that says *what went wrong* sits one
/// or two sources below it.
fn because(error: &reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        message.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    message
}

async fn expect_ok(response: reqwest::Response, url: &str) -> Result<(), String> {
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    Err(answered(url, status, &refusal_text(response, url).await))
}

/// A refusal as the operator reads it: the status, and the reason when there is one.
fn answered(url: &str, status: reqwest::StatusCode, reason: &str) -> String {
    match reason.trim() {
        "" => format!("{url} answered {status}"),
        reason => format!("{url} answered {status}: {reason}"),
    }
}

/// The reason a refusal carries, at most [`MAX_REFUSAL`] bytes of it. Empty when it is longer or
/// cannot be read, since the status alone still says what happened.
async fn refusal_text(response: reqwest::Response, url: &str) -> String {
    body_within(response, url, MAX_REFUSAL)
        .await
        .map(|body| String::from_utf8_lossy(&body).into_owned())
        .unwrap_or_default()
}

// ── HTTP ────────────────────────────────────────────────────────────────────

fn http() -> Result<reqwest::Client, String> {
    client_builder()
        .build()
        .map_err(|e| format!("cannot build an HTTP client: {e}"))
}

/// The client for the Server's Operator plane: the one every download uses, trusting `--cacert`
/// in place of the system's roots when it is given — the Client's own trust, so the two read a CA
/// file alike.
fn server_http(cacert: Option<&Path>) -> Result<reqwest::Client, String> {
    let ca_pem = cacert
        .map(|path| std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display())))
        .transpose()?;
    hivevm_tls::client::ClientTls {
        ca_pem,
        identity: None,
        // The Operator plane serves the classical chain alone, so an ML-DSA CA in `--cacert`
        // never makes this client strict (SEC-post-quantum-hybrid §49).
        exempt: true,
    }
    .trust(client_builder())
    .map_err(|e| format!("--cacert: {}", crate::error::with_causes(&e)))?
    .build()
    .map_err(|e| format!("cannot build an HTTP client: {e}"))
}

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        // TLS 1.3 alone, as every connection of this project (SEC-tls13-transports-bounded).
        .tls_version_min(reqwest::tls::Version::TLS_1_3)
        // Release hosts redirect to their CDN, so redirects are followed — but never to http.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() != "https" {
                attempt.error("a redirect to anything but https is refused")
            } else if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        }))
        // An artifact is hundreds of megabytes over someone else's CDN; a whole-request timeout
        // would kill a working download on principle, so only the connect phase is bounded.
        .connect_timeout(std::time::Duration::from_secs(30))
        .user_agent("opamp-fleetctl")
}

/// The answer to a `GET`, whatever its status.
async fn send_get(url: &str) -> Result<reqwest::Response, String> {
    http()?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("cannot reach {url}: {}", because(&e)))
}

/// The answer to a `GET`, refused unless its status is a success.
async fn get(url: &str) -> Result<reqwest::Response, String> {
    succeeded(send_get(url).await?, url)
}

fn succeeded(response: reqwest::Response, url: &str) -> Result<reqwest::Response, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(format!("{url} answered {status}"));
    }
    Ok(response)
}

/// Refuses a response whose `Content-Length` states more than `max` bytes, before a byte of its
/// body is read. A response that states no length, or a smaller one, is bounded while it is read.
fn refuse_stated_length(response: &reqwest::Response, url: &str, max: u64) -> Result<(), String> {
    match response.content_length() {
        Some(stated) if stated > max => Err(states_more(url, stated, max)),
        _ => Ok(()),
    }
}

/// The refusal of a body whose `Content-Length` states `stated` bytes, more than `max`.
fn states_more(url: &str, stated: u64, max: u64) -> String {
    format!("{url} states {stated} bytes, more than the {max} this tool reads from it")
}

/// The refusal of a body that passed `max` bytes while it was read.
fn sent_more(url: &str, max: u64) -> String {
    format!("{url} sent more than the {max} bytes this tool reads from it")
}

/// Whether a body passes `max` bytes with the next piece of `len` bytes, after `read` bytes. Each
/// piece is judged before it is kept, and a piece that would pass the cap is refused. So no more
/// than `max` bytes are ever kept, whatever the `Content-Length` claimed and however long the body
/// goes on.
fn passes_cap(read: u64, len: usize, max: u64, url: &str) -> Result<(), String> {
    if read.saturating_add(len as u64) > max {
        return Err(sent_more(url, max));
    }
    Ok(())
}

/// A response's body, at most `max` bytes of it (specification Q-2), read with
/// `hivevm_transport::response::read_within`: refused up front when its `Content-Length` states
/// more, and as soon as it passes `max` otherwise.
async fn body_within(response: reqwest::Response, url: &str, max: u64) -> Result<Vec<u8>, String> {
    use hivevm_transport::response::ReadError;
    let limit = usize::try_from(max).unwrap_or(usize::MAX);
    hivevm_transport::response::read_within(response, limit)
        .await
        .map_err(|error| match error {
            ReadError::StatedPastLimit { stated, .. } => states_more(url, stated, max),
            ReadError::PastLimit { .. } => sent_more(url, max),
            ReadError::Failed(e) => format!("cannot read {url}: {}", because(&e)),
            other => format!("cannot read {url}: {}", crate::error::with_causes(&other)),
        })
}

/// Streams an artifact to disk, at most `max` bytes of it. An agent release is hundreds of
/// megabytes, and a tool that read one into memory to write it straight back out would be choosing
/// the one shape that cannot work on a small host.
///
/// The cap is held as [`body_within`] holds it, in the same words, so a release host cannot fill
/// the operator's disk. A download that fails after the file is created, past its cap or for any
/// other reason, removes what it wrote: a truncated artifact is nothing to inspect, and leaving it
/// invites uploading it.
async fn download_within(url: &str, dest: &Path, max: u64) -> Result<(), String> {
    use std::io::Write;

    let mut response = get(url).await?;
    refuse_stated_length(&response, url, max)?;
    let mut file =
        std::fs::File::create(dest).map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
    let streamed = async {
        let mut written = 0u64;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("cannot download {url}: {}", because(&e)))?
        {
            passes_cap(written, chunk.len(), max, url)?;
            file.write_all(&chunk)
                .map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
            written += chunk.len() as u64;
        }
        file.flush()
            .map_err(|e| format!("cannot write {}: {e}", dest.display()))
    }
    .await;
    if streamed.is_err() {
        drop(file);
        let _ = std::fs::remove_file(dest);
    }
    streamed
}

/// For the small answers — a checksum file, a JSON listing — where holding the whole body is the
/// simplest thing that works, once `max` bounds it.
async fn get_bytes_within(url: &str, max: u64) -> Result<Vec<u8>, String> {
    body_within(get(url).await?, url, max).await
}

/// An answer of GitHub's API, at most [`MAX_GITHUB_ANSWER`] bytes of it.
async fn get_github(url: &str) -> Result<Vec<u8>, String> {
    let response = send_get(url).await?;
    // The one failure an operator hits without doing anything wrong, and it says nothing about
    // itself: GitHub answers 403 for sixty-one unauthenticated requests in an hour.
    if response.status() == reqwest::StatusCode::FORBIDDEN {
        return Err(format!(
            "{url} answered {} — GitHub rate-limits unauthenticated requests to 60 per hour",
            response.status()
        ));
    }
    body_within(succeeded(response, url)?, url, MAX_GITHUB_ANSWER).await
}

#[cfg(test)]
mod tests {
    /// The agent menu names the systems each agent can be fetched for, which is not something to
    /// discover three questions later. Every variant answers —
    /// adding one without a line here is the omission this catches.
    #[test]
    fn the_agent_menu_states_the_systems_each_agent_is_published_for() {
        for agent in super::AgentKind::value_variants() {
            let platforms = agent.platforms();
            assert!(
                platforms.contains('/') || platforms.contains("linux"),
                "{agent:?} names no system: {platforms:?}"
            );
        }
    }

    /// `group_platforms` states that a menu line wrapping at eighty columns is one `dialoguer`
    /// redraws wrongly as the selection moves — but nothing held anyone to it, and a line written
    /// by hand rather than by that function promptly ran to ninety-five. The rule is measured here
    /// on the lines the menu really shows, with the two columns `dialoguer` prefixes them with.
    ///
    /// Columns, not bytes: the Collectors' line carries an em dash.
    #[test]
    fn no_agent_menu_line_wraps() {
        const SELECTION_PREFIX: usize = 2;
        for label in super::agent_menu_labels() {
            let columns = SELECTION_PREFIX + label.chars().count();
            assert!(
                columns <= 80,
                "this line renders {columns} columns wide and will wrap: {label:?}"
            );
        }
    }

    /// Every agent the `--agent` flag accepts is also offered when the flag is omitted.
    ///
    /// The two come apart as soon as the prompt keeps its own list — an agent reachable by flag
    /// and absent from the prompt — so what is asserted here is that the menu is built
    /// from the same variants clap validates against.
    #[test]
    fn the_prompt_offers_every_agent_the_flag_accepts() {
        use clap::ValueEnum as _;
        let offered: Vec<&str> = super::AgentKind::value_variants()
            .iter()
            .map(|agent| agent.source().service_name)
            .collect();
        for expected in ["otelcol", "otelcol-contrib", "glpi-agent"] {
            assert!(offered.contains(&expected), "{expected} is not offered");
        }
    }

    use super::*;
    use std::io::Read as _;

    /// A later repack of one version is numbered as a pre-release of the next patch, so it orders
    /// above the first repack and below upstream's next release, its repack number compared as a
    /// number; the first keeps the version
    /// (OPS-operator-program-fleetctl §28).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_later_repack_orders_between_the_version_and_the_next_release() {
        use std::cmp::Ordering;
        let repack = |n| numbered_repack("2.14.3", n);
        assert_eq!(repack(1).as_deref(), Ok("2.14.3"));
        assert_eq!(repack(2).as_deref(), Ok("2.14.4-0.r.2"));
        assert_eq!(repack(10).as_deref(), Ok("2.14.4-0.r.10"));
        let order = [
            "2.14.3".to_string(),
            repack(2).expect("r.2"),
            repack(3).expect("r.3"),
            repack(9).expect("r.9"),
            repack(10).expect("r.10"),
            repack(11).expect("r.11"),
            repack(100).expect("r.100"),
            // Upstream's own pre-release of the next patch still lies above every repack.
            "2.14.4-rc.1".to_string(),
            "2.14.4".to_string(),
        ];
        for pair in order.windows(2) {
            assert_eq!(
                fleet_core::version::precedence(&pair[0], &pair[1]),
                Some(Ordering::Less),
                "{pair:?}"
            );
        }
        // Build metadata would compare equal to the first repack, so it is not the form.
        assert_eq!(
            fleet_core::version::precedence("2.14.3", "2.14.3+r2"),
            Some(Ordering::Equal)
        );
        repack(0).expect_err("counts from 1");
        numbered_repack("2.14.3-rc.1", 2).expect_err("not three numbers");
        numbered_repack("2.14", 2).expect_err("not three numbers");
        numbered_repack(&format!("1.0.{}", u64::MAX), 2).expect_err("no next patch");
        // An agent this tool uploads as upstream publishes it has one artifact per version.
        for agent in [
            AgentKind::Otelcol,
            AgentKind::OtelcolContrib,
            AgentKind::Supervisor,
        ] {
            assert!(!agent.repacked(), "{agent:?}");
            repack_version(agent, "0.158.0", 2).expect_err("not repacked");
            assert_eq!(
                repack_version(agent, "0.158.0", 1).as_deref(),
                Ok("0.158.0")
            );
        }
    }

    /// A later repack of one GLPI version is numbered as the core numbers any repack, from the
    /// Package version upstream's tag is written as: the second of `1.19` is `1.19.1-0.r.2`
    /// (CLT-glpi-agent-kind §7).
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn a_later_glpi_repack_is_numbered_as_the_core_numbers_one() {
        assert!(AgentKind::GlpiAgent.repacked());
        let (_, version) = AgentKind::GlpiAgent.release_names("1.19").expect("1.19");
        assert_eq!(
            repack_version(AgentKind::GlpiAgent, &version, 1).as_deref(),
            Ok("1.19.0")
        );
        assert_eq!(
            repack_version(AgentKind::GlpiAgent, &version, 2).as_deref(),
            Ok("1.19.1-0.r.2")
        );
    }

    /// The tag patterns are what keep a version list from offering things that are not releases of
    /// the agent being fetched — the Collector repository tags its builder alongside.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn a_tag_is_a_version_only_when_it_is_this_agents_release() {
        assert_eq!(
            AgentKind::Otelcol.version_of_tag("v0.158.0"),
            Some("0.158.0".to_string())
        );
        for other in [
            "cmd/builder/v0.158.0",
            "cmd/opampsupervisor/v0.158.0",
            "0.158.0",
        ] {
            assert_eq!(AgentKind::Otelcol.version_of_tag(other), None, "{other}");
        }

        // GLPI numbers releases with two parts and sometimes three, and never a leading `v`.
        assert_eq!(
            AgentKind::GlpiAgent.version_of_tag("1.19"),
            Some("1.19".to_string())
        );
        assert_eq!(
            AgentKind::GlpiAgent.version_of_tag("1.7.1"),
            Some("1.7.1".to_string())
        );
        assert_eq!(AgentKind::GlpiAgent.version_of_tag("1.0-beta1"), None);
        // Fetched under upstream's own tag, and uploaded as the SemVer Package version.
        assert_eq!(
            AgentKind::GlpiAgent.release_names("1.19"),
            Ok(("1.19".to_string(), "1.19.0".to_string()))
        );
        assert_eq!(
            AgentKind::GlpiAgent.release_names("1.7.1"),
            Ok(("1.7.1".to_string(), "1.7.1".to_string()))
        );

        // This project's own tags carry the prefix its release workflow creates them under, and
        // the round trip is what `--version` relies on: an operator types what the release page
        // shows, and the tag is derived from it.
        assert_eq!(
            AgentKind::Supervisor.version_of_tag("version/1.2.3"),
            Some("1.2.3".to_string())
        );
        for other in ["v1.2.3", "1.2.3", "version/1.2", "version/1.2.3-dev"] {
            assert_eq!(AgentKind::Supervisor.version_of_tag(other), None, "{other}");
        }
        assert_eq!(
            AgentKind::Supervisor.tag_of_version("1.2.3"),
            "version/1.2.3"
        );
    }

    /// Upstream `1.19` is fetched under its own tag and named Package `1.19.0`, and a number that
    /// cannot be written as SemVer is refused, naming it (PKG-versions-high-water-mark-floor §6).
    /// How a number is written is tested with `fleet_core::version::written_as_semver`.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn fetch_names_the_package_in_semver_and_fetches_upstreams_tag() {
        assert_eq!(
            AgentKind::Otelcol.release_names("1.19"),
            Ok(("v1.19".to_string(), "1.19.0".to_string()))
        );
        assert_eq!(
            AgentKind::Otelcol.release_names("0.158.0"),
            Ok(("v0.158.0".to_string(), "0.158.0".to_string()))
        );
        for unwritable in ["nightly", "1.2.3.4", "1.x", "", "1.0.0-01"] {
            let refusal = AgentKind::Otelcol
                .release_names(unwritable)
                .expect_err(unwritable);
            assert!(
                refusal.contains(&format!("{unwritable:?}")) && refusal.contains("SemVer"),
                "{refusal}"
            );
        }
    }

    /// Versions sort by their numbers: `0.9.0` is older than `0.10.0`, which as text it is not.
    #[test]
    fn versions_sort_by_number_rather_than_by_text() {
        let mut versions = vec![
            "0.9.0".to_string(),
            "0.10.0".to_string(),
            "0.158.0".to_string(),
        ];
        versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
        assert_eq!(versions, vec!["0.158.0", "0.10.0", "0.9.0"]);
    }

    /// The list offers release *series*, not tags. An agent that patches often makes the
    /// difference visible: five 2.16 patches would have been the entire list, so the one question
    /// an operator asks it — which versions can I still go back to — would have no answer in it.
    /// Only the newest patch of a series is offered, because an older one of the same line is not a
    /// choice anybody makes.
    #[test]
    fn the_version_list_offers_the_newest_patch_of_each_recent_series() {
        let often_patched: Vec<String> = [
            "2.16.5", "2.16.4", "2.16.3", "2.16.2", "2.16.1", "2.16.0", "2.15.2", "2.15.1",
            "2.14.6", "2.13.10",
        ]
        .map(str::to_string)
        .to_vec();
        assert_eq!(
            super::newest_per_series(&often_patched),
            ["2.16.5", "2.15.2", "2.14.6"]
        );

        // An agent that versions in two parts has no patch to collapse, so every version is its own
        // series and the list is simply the last three (tags `1.15`, `1.14`, …).
        let two_part: Vec<String> = ["1.15", "1.14", "1.13", "1.12"]
            .map(str::to_string)
            .to_vec();
        assert_eq!(
            super::newest_per_series(&two_part),
            ["1.15", "1.14", "1.13"]
        );

        // Fewer series than asked for is the whole list, not an error — a young repository has
        // nothing else to offer.
        let young: Vec<String> = ["0.2.1", "0.2.0"].map(str::to_string).to_vec();
        assert_eq!(super::newest_per_series(&young), ["0.2.1"]);
        assert!(super::newest_per_series(&[]).is_empty());
    }

    fn asset(name: &str) -> (String, String) {
        (name.to_string(), format!("https://example.invalid/{name}"))
    }

    /// An asset's platform folds through the one table both ends read, so a fetched artifact is
    /// stored under the Platform an Agent reports. A token the table has never heard of passes
    /// through, as the Server keeps it, and only one that cannot be a canonical token is passed
    /// over (PKG-signed-packages-and-delivery §6).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_asset_platform_folds_through_the_core_table() {
        let platform = |name: &str| platform_of(name, "otelcol_1.0.0_");
        let pair = |os: &str, arch: &str| Some((os.to_string(), arch.to_string()));
        assert_eq!(
            platform("otelcol_1.0.0_osx_x64.tar.gz"),
            pair("darwin", "amd64")
        );
        assert_eq!(
            platform("otelcol_1.0.0_win64_x86-64.tar.gz"),
            pair("windows", "amd64")
        );
        assert_eq!(
            platform("otelcol_1.0.0_Linux_ARM64.tar.gz"),
            pair("linux", "arm64")
        );
        assert_eq!(
            platform("otelcol_1.0.0_linux_s390x.tar.gz"),
            pair("linux", "s390x")
        );
        assert_eq!(
            platform("otelcol_1.0.0_linux_386.tar.gz"),
            pair("linux", "386")
        );
        assert_eq!(platform("otelcol_1.0.0_linux_arm-v7.tar.gz"), None);
    }

    /// A platform asked for with `--platform` folds through the same table as an asset's, so
    /// `macos/x86_64` picks the artifact the menu lists as `darwin/amd64`
    /// (PKG-signed-packages-and-delivery §6).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_platform_asked_for_folds_through_the_core_table() {
        let assets = vec![asset("otelcol_0.158.0_darwin_amd64.tar.gz")];
        let plans = collector_plans(AgentKind::Otelcol, "0.158.0", &assets);
        let chosen = select_platforms(&plans, &["macos/x86_64".to_string()]).expect("folded");
        assert_eq!(
            (chosen[0].os.as_str(), chosen[0].arch.as_str()),
            ("darwin", "amd64")
        );
        let Err(err) = select_platforms(&plans, &["darwin/arm-v7".to_string()]) else {
            panic!("a token that cannot be canonical picks nothing");
        };
        assert!(err.contains("arm-v7"), "{err}");
    }

    /// The Collector's platform list is read from the assets, and the two distributions must not
    /// be confused: `otelcol-contrib_…` starts with text a careless `otelcol_` check would accept.
    #[test]
    fn collector_plans_come_from_the_assets_and_keep_the_distributions_apart() {
        let assets = vec![
            asset("otelcol_0.158.0_linux_amd64.tar.gz"),
            asset("otelcol_0.158.0_windows_amd64.tar.gz"),
            asset("otelcol_0.158.0_linux_s390x.tar.gz"),
            asset("otelcol_0.158.0_windows_x64.msi"),
            asset("otelcol-contrib_0.158.0_linux_amd64.tar.gz"),
        ];

        let core = collector_plans(AgentKind::Otelcol, "0.158.0", &assets);
        let platforms: Vec<String> = core
            .iter()
            .map(|p| format!("{}/{}", p.os, p.arch))
            .collect();
        assert_eq!(
            platforms,
            vec!["linux/amd64", "linux/s390x", "windows/amd64"],
            "an MSI is not an artifact a Supervisor installs, and s390x passes through as the \
             Server keeps it"
        );
        assert!(
            core[2].block_hint.contains("otelcol.exe"),
            "{:?}",
            core[2].block_hint
        );

        let contrib = collector_plans(AgentKind::OtelcolContrib, "0.158.0", &assets);
        assert_eq!(contrib.len(), 1);
        assert_eq!(
            contrib[0].out_name,
            "otelcol-contrib_0.158.0_linux_amd64.tar.gz"
        );
    }

    /// The release also carries the operator tool's archives, named like the Client's
    /// (OPS-operator-program-fleetctl §3); they are selected by stem, never by version and platform
    /// alone, so none of them becomes the `supervisor` Package's entry for its platform
    /// (OPS-releases-glibc-floor-installers §5).
    // Verifies: OPS-operator-program-fleetctl
    #[test]
    fn the_supervisor_passes_over_the_operator_tools_archives() {
        let assets = vec![
            asset("opamp-fleetctl_1.2.3_linux_amd64.tar.gz"),
            asset("opamp-fleetctl_1.2.3_darwin_arm64.tar.gz"),
            asset("supervisor_1.2.3_linux_amd64.tar.gz"),
            asset("SHA256SUMS"),
        ];
        let plans = supervisor_plans("1.2.3", &assets);
        let names: Vec<&str> = plans.iter().map(|p| p.out_name.as_str()).collect();
        assert_eq!(names, ["supervisor_1.2.3_linux_amd64.tar.gz"]);
    }

    /// This project's own release is fetched like any other agent's
    /// (OPS-releases-glibc-floor-installers): the `.tar.gz` per platform is the package, the
    /// installers beside it are not, and the one `SHA256SUMS` the publish job writes is what every
    /// artifact is verified against.
    #[test]
    fn the_supervisor_takes_the_archives_of_its_own_release_and_not_the_installers() {
        let assets = vec![
            asset("supervisor_1.2.3_linux_amd64.tar.gz"),
            asset("supervisor_1.2.3_linux_amd64.deb"),
            asset("supervisor_1.2.3_linux_amd64.rpm"),
            asset("supervisor_1.2.3_linux_arm64.tar.gz"),
            asset("supervisor_1.2.3_darwin_arm64.tar.gz"),
            asset("supervisor_1.2.3_darwin_amd64.tar.gz"),
            asset("supervisor_1.2.3_windows_amd64.tar.gz"),
            asset("supervisor_1.2.3_windows_amd64.msi"),
            asset("supervisor_1.1.0_linux_amd64.tar.gz"),
            asset("SHA256SUMS"),
        ];

        let plans = supervisor_plans("1.2.3", &assets);
        let platforms: Vec<String> = plans
            .iter()
            .map(|p| format!("{}/{}", p.os, p.arch))
            .collect();
        assert_eq!(
            platforms,
            vec![
                "darwin/amd64",
                "darwin/arm64",
                "linux/amd64",
                "linux/arm64",
                "windows/amd64",
            ],
            "an installer is not an artifact a fleet distributes, and another release's archive \
             is not this version"
        );
        // The menu promises exactly these, so a target added to the workflow and not to the list
        // is caught here rather than by an operator who cannot find their platform.
        let promised: Vec<String> = SUPERVISOR_PLATFORMS
            .iter()
            .map(|(os, arch)| format!("{os}/{arch}"))
            .collect();
        let mut promised_sorted = promised.clone();
        promised_sorted.sort();
        assert_eq!(platforms, promised_sorted);

        for plan in &plans {
            assert!(
                matches!(plan.action, Action::AsPublished),
                "the release is packed by this project's own packer; repacking it would only \
                 break the published hash"
            );
            match &plan.sources[0].checksum {
                ChecksumSource::Sums { urls } => {
                    assert_eq!(urls.len(), 1, "one file holds every artifact's line");
                    assert!(urls[0].ends_with("SHA256SUMS"), "{urls:?}");
                }
                other => panic!(
                    "the release publishes sums, not {:?}",
                    std::mem::discriminant(other)
                ),
            }
            assert!(
                plan.block_hint.contains("[packages] self_update"),
                "a Client takes this one over itself, so the hint is its consent and not a \
                 [[supervisor]] block: {:?}",
                plan.block_hint
            );
        }

        // Nothing to seed beside it: the Client's configuration is its host's
        // (CLT-plugins-act-through-the-core).
        assert!(AgentKind::Supervisor.default_configurations().is_empty());
    }

    /// The checksum layout changed at 0.158.0, so which one a release uses is read from its assets
    /// rather than derived from its version.
    #[test]
    fn the_collector_checksum_follows_whichever_form_the_release_publishes() {
        let modern = vec![
            asset("otelcol_0.158.0_linux_amd64.tar.gz"),
            asset("otelcol_0.158.0_linux_amd64.tar.gz.sha256"),
        ];
        assert!(matches!(
            collector_checksum("otelcol_0.158.0_linux_amd64.tar.gz", "otelcol", &modern),
            ChecksumSource::BareDigest { .. }
        ));

        let older = vec![
            asset("otelcol_0.157.0_linux_amd64.tar.gz"),
            asset("opentelemetry-collector-releases_otelcol_checksums.txt"),
        ];
        assert!(matches!(
            collector_checksum("otelcol_0.157.0_linux_amd64.tar.gz", "otelcol", &older),
            ChecksumSource::Sums { .. }
        ));
    }

    /// GLPI renamed its zip's case at 1.9, so both spellings have to be found — and the Linux
    /// artifact is the one that gets repacked.
    ///
    /// The packing half of `docs/artifacts/glpi-agent.md`; its client half is in
    /// `crates/fleet-agent/src/supervisor/glpi.rs`. An upstream that renames an asset or its
    /// checksum file should turn this red rather than produce a run that quietly packs one
    /// platform.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn glpi_finds_both_zip_spellings_and_repacks_only_linux() {
        for zip in ["GLPI-Agent-1.19-x64.zip", "glpi-agent-1.19-x64.zip"] {
            let assets = vec![
                asset(zip),
                asset("glpi-agent-1.19-x86_64.AppImage"),
                asset("glpi-agent-1.19.sha256"),
            ];
            let plans = glpi_plans("1.19", "1.19.0", &assets);
            assert_eq!(plans.len(), 2, "{zip}");
            assert!(matches!(plans[0].action, Action::AsPublished), "{zip}");
            assert_eq!(plans[0].out_name, zip, "the zip travels under its own name");
            assert!(matches!(plans[1].action, Action::RepackAppImage { .. }));
            assert_eq!(plans[1].out_name, "glpi-agent_1.19.0_linux_amd64.tar.gz");
            assert!(
                matches!(
                    &plans[1].action,
                    Action::RepackAppImage { wrapper } if wrapper == "glpi-agent-1.19.0"
                ),
                "the repack is named by the Package version"
            );
            // Both are verified against the release's one combined file, looked up by its name.
            let sums = vec![asset("glpi-agent-1.19.sha256").1];
            for plan in &plans {
                assert_eq!(plan.sources.len(), 1, "{zip}");
                let ChecksumSource::Sums { urls } = &plan.sources[0].checksum else {
                    panic!("{zip}: {}/{} reads no sums file", plan.os, plan.arch);
                };
                assert_eq!(urls, &sums, "{zip}: {}/{}", plan.os, plan.arch);
            }
        }
    }

    /// A directory reached through a link is packed **under the linked name too**, with its
    /// contents — the regression this exists for. A tree may reach its Perl library
    /// through `usr/share/perl/5.26`, a link to `5.26.1`; packing that name as an empty directory
    /// produced a tree whose agent could not find a single module, and packing only one of the two
    /// names left which one to directory-read order. A cycle is still not followed, and a link
    /// pointing at nothing is dropped.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_linked_directory_is_packed_under_both_names_and_a_cycle_does_not_hang() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join("lib/5.26.1")).expect("create");
        std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
        std::fs::write(tree.join("lib/5.26.1/Universal.pm"), b"a-module").expect("write");
        std::os::unix::fs::symlink("5.26.1", tree.join("lib/5.26")).expect("link the version");
        std::os::unix::fs::symlink("../lib", tree.join("lib/loop")).expect("link a cycle");
        std::os::unix::fs::symlink("nowhere", tree.join("lib/dangling")).expect("link to nothing");

        let artifact = dir.path().join("packed.tar.gz");
        pack_tree(&tree, "wrapper", &[], &artifact).expect("pack");

        let dest = dir.path().join("unpacked");
        std::fs::create_dir_all(&dest).expect("create");
        let summary =
            hivevm_archive::extract_tree(&artifact, Path::new("AppRun"), &[], &dest, None)
                .expect("the packed tree is one a Client installs");

        assert_eq!(
            std::fs::read(dest.join("lib/5.26.1/Universal.pm")).expect("the real path"),
            b"a-module"
        );
        assert_eq!(
            std::fs::read(dest.join("lib/5.26/Universal.pm")).expect("the linked path"),
            b"a-module",
            "the name the agent actually uses carries the contents"
        );
        assert!(
            !dest.join("lib/dangling").exists(),
            "a link pointing at nothing is not a member"
        );
        // The cycle is a directory that stops rather than a walk that never ends; it is only its
        // presence that matters here, since arriving at all means the pack returned.
        assert!(summary.files >= 3, "{summary:?}");
    }

    /// A link leading back up the tree is not followed when what it leads to is the root itself:
    /// the root is the first ancestor of the walk, so a link right under it to `..` or to the root
    /// packs no second copy of the tree; each such link is packed as an empty directory.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_link_to_the_root_is_not_followed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join("lib")).expect("create");
        std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
        std::fs::write(tree.join("lib/Universal.pm"), b"a-module").expect("write");
        std::os::unix::fs::symlink("..", tree.join("lib/up")).expect("link the root from below");
        std::os::unix::fs::symlink(".", tree.join("self")).expect("link the root from itself");
        std::os::unix::fs::symlink("../lib/..", tree.join("lib/around"))
            .expect("link the root the long way");

        let artifact = dir.path().join("packed.tar.gz");
        pack_tree(&tree, "wrapper", &[], &artifact).expect("pack");

        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(
            std::fs::File::open(&artifact).expect("open"),
        ));
        let entries: Vec<(String, tar::EntryType)> = archive
            .entries()
            .expect("entries")
            .map(|entry| {
                let entry = entry.expect("entry");
                let path = entry.path().expect("path").into_owned();
                let path = path.to_string_lossy();
                (
                    path.trim_end_matches('/').to_string(),
                    entry.header().entry_type(),
                )
            })
            .collect();
        for link in ["wrapper/lib/up", "wrapper/self", "wrapper/lib/around"] {
            assert!(
                entries.contains(&(link.to_string(), tar::EntryType::Directory)),
                "{link} is packed as a directory: {entries:?}"
            );
            assert!(
                !entries
                    .iter()
                    .any(|(path, _)| path.starts_with(&format!("{link}/"))),
                "{link} is packed empty: {entries:?}"
            );
        }
        let files: Vec<&str> = entries
            .iter()
            .map(|(path, _)| path.as_str())
            .filter(|path| path.ends_with("Universal.pm") || path.ends_with("AppRun"))
            .collect();
        assert_eq!(
            files,
            vec!["wrapper/AppRun", "wrapper/lib/Universal.pm"],
            "the tree is packed once, not again under a link to its root"
        );
    }

    /// A link whose target is absolute, or whose resolution climbs above the root, fails the repack
    /// and nothing is written — whether or not the path it would name exists on this host, so the
    /// outcome is the tree's and not the host's; an absolute link to the tree's own root is no
    /// exception. The error names each such link by its path in the tree and its target, quoted,
    /// in the order of their paths, and only those.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_tree_fails_the_repack_naming_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = dir.path().join("operator-secret");
        std::fs::write(&outside, b"the-operators-file").expect("write");
        let absolute_existing = outside.to_string_lossy().into_owned();
        let own_root = dir.path().join("tree-6").to_string_lossy().into_owned();
        let cases: [&[(&str, &str)]; 7] = [
            &[("lib/certs", absolute_existing.as_str())],
            &[("lib/up", "../../operator-secret")],
            &[("lib/certs", "/nonexistent-opamp-fleet/secret")],
            &[("lib/up", "../../nonexistent-opamp-fleet")],
            &[("lib/gone", "nowhere/../../../operator-secret")],
            &[
                ("lib/up", "../../operator-secret"),
                ("lib/certs", absolute_existing.as_str()),
            ],
            &[("lib/root", own_root.as_str())],
        ];
        for (n, links) in cases.iter().enumerate() {
            let tree = dir.path().join(format!("tree-{n}"));
            std::fs::create_dir_all(tree.join("lib")).expect("create");
            std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
            std::os::unix::fs::symlink("AppRun", tree.join("inside")).expect("link inside");
            for (link, target) in *links {
                std::os::unix::fs::symlink(target, tree.join(link)).expect("link out");
            }

            let artifact = dir.path().join(format!("packed-{n}.tar.gz"));
            let error = pack_tree(&tree, "wrapper", &[], &artifact).expect_err(&format!(
                "a link out of the tree fails the repack: {links:?}"
            ));

            let mut named: Vec<(usize, &str)> = Vec::new();
            for (link, target) in *links {
                let at = error
                    .find(&format!("{link:?} -> {target:?}"))
                    .unwrap_or_else(|| panic!("the error names {link} and its target: {error}"));
                named.push((at, link));
            }
            named.sort();
            let order: Vec<&str> = named.iter().map(|(_, link)| *link).collect();
            let mut sorted = order.clone();
            sorted.sort();
            assert_eq!(order, sorted, "the links are named in path order: {error}");
            assert!(
                !error.contains("inside"),
                "a link inside the tree is not named: {error}"
            );
            assert!(
                !artifact.exists(),
                "no artifact is left at the output path: {links:?}"
            );
        }
    }

    /// A name from upstream reaches the operator's terminal quoted and escaped, so a control
    /// character in it cannot rewrite what the operator reads.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_tree_is_named_escaped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(&tree).expect("create");
        std::os::unix::fs::symlink("/etc/\x1b[2Jcerts", tree.join("in\x1b[1Avisible"))
            .expect("link out");

        let error = pack_tree(&tree, "wrapper", &[], &dir.path().join("packed.tar.gz"))
            .expect_err("a link out of the tree fails the repack");

        assert!(
            !error.contains('\x1b'),
            "no raw escape reaches the terminal: {error:?}"
        );
        assert!(
            error.contains(r#""in\u{1b}[1Avisible" -> "/etc/\u{1b}[2Jcerts""#),
            "{error:?}"
        );
    }

    /// Only files and directories are packed: a pipe would hang the repack and a device would be
    /// read from outside the tree, so either, and a link to one, fails it, named, before anything
    /// is written.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_member_that_is_neither_file_nor_directory_fails_the_repack() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join("run")).expect("create");
        std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
        let made = std::process::Command::new("mkfifo")
            .arg(tree.join("run/pipe"))
            .status()
            .expect("mkfifo runs");
        assert!(made.success(), "mkfifo made the pipe");
        std::os::unix::fs::symlink("run/pipe", tree.join("to-pipe")).expect("link the pipe");

        let artifact = dir.path().join("packed.tar.gz");
        let error = pack_tree(&tree, "wrapper", &[], &artifact)
            .expect_err("a pipe fails the repack instead of hanging it");

        for named in ["\"run/pipe\"", "\"to-pipe\""] {
            assert!(
                error.contains(&format!("{named} is neither a file nor a directory")),
                "the error names {named}: {error}"
            );
        }
        assert!(!artifact.exists(), "no artifact is left at the output path");
    }

    /// The member cap bounds the walk itself: a tree whose links double its paths at every level
    /// names far more than 10 000 members, and the repack stops at the cap instead of walking
    /// them all — without the bound, this walk would not end in any time a test waits.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_tree_whose_links_multiply_it_stops_at_the_member_cap() {
        const LEVELS: usize = 40;
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        for level in 0..LEVELS {
            let here = tree.join(format!("d{level}"));
            std::fs::create_dir_all(&here).expect("create");
            let next = format!("../d{}", level + 1);
            std::os::unix::fs::symlink(&next, here.join("x")).expect("link");
            std::os::unix::fs::symlink(&next, here.join("y")).expect("link");
        }
        std::fs::create_dir_all(tree.join(format!("d{LEVELS}"))).expect("create");
        std::fs::write(tree.join(format!("d{LEVELS}/leaf")), b"a-leaf").expect("write");

        let artifact = dir.path().join("packed.tar.gz");
        let error = pack_tree(&tree, "wrapper", &[], &artifact).expect_err("past the cap");

        assert!(error.contains("10000 members"), "{error}");
        assert!(!artifact.exists(), "no artifact is left at the output path");
    }

    /// A repack that fails while it writes takes back what it wrote, since half an artifact is one
    /// somebody might sign. A member the walk saw but that cannot be read is the failure here.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_repack_that_fails_while_writing_leaves_no_artifact() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(&tree).expect("create");
        std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
        let locked = tree.join("locked");
        std::fs::write(&locked, b"unreadable").expect("write");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        if std::fs::File::open(&locked).is_ok() {
            // An account that permissions do not bind (root) can read it, so there is no failure
            // to provoke this way.
            return;
        }

        let artifact = dir.path().join("packed.tar.gz");
        let error = pack_tree(&tree, "wrapper", &[], &artifact).expect_err("an unreadable member");

        assert!(error.contains("locked"), "{error}");
        assert!(!artifact.exists(), "the half-written artifact is removed");
    }

    /// A link that stays inside the tree is still dereferenced, to a file as to a directory and
    /// through other links on the way, and one that names nothing inside the tree is dropped —
    /// however it climbs, as long as it does not climb out.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_tree_is_packed_under_its_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join("lib/5.26.1")).expect("create");
        std::fs::create_dir_all(tree.join("bin")).expect("create");
        std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
        std::fs::write(tree.join("lib/5.26.1/Universal.pm"), b"a-module").expect("write");
        std::os::unix::fs::symlink("5.26.1", tree.join("lib/5.26")).expect("link a directory");
        std::os::unix::fs::symlink("../AppRun", tree.join("bin/agent")).expect("link a file");
        std::os::unix::fs::symlink("../lib/5.26/Universal.pm", tree.join("bin/module"))
            .expect("link through a link");
        std::os::unix::fs::symlink("../lib/missing", tree.join("bin/dangling"))
            .expect("link to nothing");

        let artifact = dir.path().join("packed.tar.gz");
        pack_tree(&tree, "wrapper", &[], &artifact).expect("pack");

        let dest = dir.path().join("unpacked");
        std::fs::create_dir_all(&dest).expect("create");
        hivevm_archive::extract_tree(&artifact, Path::new("AppRun"), &[], &dest, None)
            .expect("the packed tree is one a Client installs");
        assert_eq!(
            std::fs::read(dest.join("bin/agent")).expect("the linked file"),
            b"the-entry-point"
        );
        assert_eq!(
            std::fs::read(dest.join("bin/module")).expect("the file behind two links"),
            b"a-module"
        );
        assert_eq!(
            std::fs::read(dest.join("lib/5.26/Universal.pm")).expect("the linked directory"),
            b"a-module"
        );
        assert!(
            !dest.join("bin/dangling").exists(),
            "a link that names nothing inside the tree is not a member"
        );
    }

    #[cfg(unix)]
    const LOADER: KeptLink = KeptLink {
        path: "runtime/lib64/ld-linux-x86-64.so.2",
        target: "/lib64/ld-linux-x86-64.so.2",
    };

    /// A tree with the entry point and the loader link the kind names.
    #[cfg(unix)]
    fn tree_with_a_loader_link(dir: &Path, target: &str) -> PathBuf {
        let tree = dir.join("tree");
        std::fs::create_dir_all(tree.join("runtime/lib64")).expect("create");
        std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
        std::os::unix::fs::symlink(target, tree.join("runtime/lib64/ld-linux-x86-64.so.2"))
            .expect("the loader link");
        tree
    }

    /// A link the kind names by its exact path and target is packed as that link, never followed,
    /// and a Client installing the tree with the same kind creates it.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_link_the_kind_keeps_is_packed_as_that_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = tree_with_a_loader_link(dir.path(), "/lib64/ld-linux-x86-64.so.2");
        let artifact = dir.path().join("packed.tar.gz");
        pack_tree(&tree, "wrapper", &[LOADER], &artifact).expect("pack");

        let file = std::fs::File::open(&artifact).expect("open");
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let links: Vec<(String, String, u32, u64)> = archive
            .entries()
            .expect("entries")
            .map(|entry| entry.expect("entry"))
            .filter(|entry| entry.header().entry_type().is_symlink())
            .map(|entry| {
                (
                    entry.path().expect("path").to_string_lossy().into_owned(),
                    entry
                        .link_name()
                        .expect("target")
                        .expect("a link has a target")
                        .to_string_lossy()
                        .into_owned(),
                    entry.header().mode().expect("mode"),
                    entry.header().mtime().expect("mtime"),
                )
            })
            .collect();
        assert_eq!(
            links,
            [(
                "wrapper/runtime/lib64/ld-linux-x86-64.so.2".to_string(),
                "/lib64/ld-linux-x86-64.so.2".to_string(),
                0o777,
                0
            )]
        );

        let dest = dir.path().join("unpacked");
        std::fs::create_dir_all(&dest).expect("create");
        hivevm_archive::extract_tree(&artifact, Path::new("AppRun"), &[LOADER], &dest, None)
            .expect("the Client installs the tree with the kind's link");
        assert_eq!(
            std::fs::read_link(dest.join("runtime/lib64/ld-linux-x86-64.so.2")).expect("link"),
            Path::new("/lib64/ld-linux-x86-64.so.2")
        );
    }

    /// Every other link leading out still fails the repack, naming it: the named link without the
    /// kind naming it, the named path with another target, an unnamed absolute link beside a kept
    /// one, and the kept link reached through a linked directory under another name.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_link_the_kind_does_not_keep_still_fails_the_repack() {
        let dir = tempfile::tempdir().expect("tempdir");
        let refuse = |tree: &Path, kept: &[KeptLink], named: &str| {
            let artifact = tree.with_extension("tar.gz");
            let error = pack_tree(tree, "wrapper", kept, &artifact).expect_err(named);
            assert!(error.contains(named), "{named}: {error}");
            assert!(error.contains("leads out of the tree"), "{error}");
            assert!(!artifact.exists(), "no artifact for {named}");
        };

        let unnamed =
            tree_with_a_loader_link(&dir.path().join("unnamed"), "/lib64/ld-linux-x86-64.so.2");
        refuse(
            &unnamed,
            &[],
            r#""runtime/lib64/ld-linux-x86-64.so.2" -> "/lib64/ld-linux-x86-64.so.2""#,
        );

        let other = tree_with_a_loader_link(&dir.path().join("other"), "/etc/passwd");
        refuse(
            &other,
            &[LOADER],
            r#""runtime/lib64/ld-linux-x86-64.so.2" -> "/etc/passwd""#,
        );

        let beside =
            tree_with_a_loader_link(&dir.path().join("beside"), "/lib64/ld-linux-x86-64.so.2");
        std::os::unix::fs::symlink("/etc/passwd", beside.join("runtime/passwd")).expect("link");
        refuse(&beside, &[LOADER], r#""runtime/passwd" -> "/etc/passwd""#);

        let aliased =
            tree_with_a_loader_link(&dir.path().join("aliased"), "/lib64/ld-linux-x86-64.so.2");
        std::os::unix::fs::symlink("runtime", aliased.join("rt")).expect("link a directory");
        let artifact = dir.path().join("aliased.tar.gz");
        let error = pack_tree(&aliased, "wrapper", &[LOADER], &artifact)
            .expect_err("the kept link under another name");
        assert!(error.contains("leads out of the tree"), "{error}");
        assert!(!artifact.exists());
    }

    /// A repack stores normalized modes: a file with any execute bit `0o755`, every other file
    /// `0o644`, a directory `0o755` — whatever write, setuid, setgid or sticky bits upstream set.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn a_repack_stores_normalized_modes() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join("bin")).expect("create");
        let mode = |path: &Path, mode: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod")
        };
        for (name, from) in [
            ("AppRun", 0o4777),
            ("bin/tool", 0o710),
            ("bin/data", 0o666),
            ("bin/private", 0o600),
        ] {
            std::fs::write(tree.join(name), name).expect("write");
            mode(&tree.join(name), from);
        }
        mode(&tree.join("bin"), 0o1777);

        let artifact = dir.path().join("packed.tar.gz");
        pack_tree(&tree, "wrapper", &[], &artifact).expect("pack");

        let file = std::fs::File::open(&artifact).expect("open");
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let modes: std::collections::BTreeMap<String, u32> = archive
            .entries()
            .expect("entries")
            .map(|entry| {
                let entry = entry.expect("entry");
                let path = entry.path().expect("path").to_string_lossy().into_owned();
                (path, entry.header().mode().expect("mode"))
            })
            .collect();
        for (path, want) in [
            ("wrapper/AppRun", 0o755),
            ("wrapper/bin/tool", 0o755),
            ("wrapper/bin/data", 0o644),
            ("wrapper/bin/private", 0o644),
        ] {
            assert_eq!(modes.get(path), Some(&want), "{path} in {modes:?}");
        }
        let bin = modes
            .iter()
            .find(|(path, _)| path.trim_end_matches('/') == "wrapper/bin")
            .map(|(_, mode)| *mode);
        assert_eq!(bin, Some(0o755), "{modes:?}");
    }

    /// The bytes of a repack are the tree's alone: the same tree packed twice, and a copy of it
    /// packed from elsewhere on the host, give the same artifact.
    ///
    /// Verifies: OPS-operator-program-fleetctl
    #[cfg(unix)]
    #[test]
    fn the_same_tree_repacks_to_the_same_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let build = |tree: &Path| {
            std::fs::create_dir_all(tree.join("lib/5.26.1")).expect("create");
            std::fs::write(tree.join("AppRun"), b"the-entry-point").expect("write");
            std::fs::write(tree.join("lib/5.26.1/Universal.pm"), b"a-module").expect("write");
            std::os::unix::fs::symlink("5.26.1", tree.join("lib/5.26")).expect("link");
            std::os::unix::fs::symlink("..", tree.join("lib/up")).expect("link the root");
        };
        let tree = dir.path().join("tree");
        let copy = dir.path().join("elsewhere/copy");
        build(&tree);
        build(&copy);

        let packed = |from: &Path, name: &str| {
            let artifact = dir.path().join(name);
            pack_tree(from, "wrapper", &[], &artifact).expect("pack");
            std::fs::read(&artifact).expect("read")
        };
        let first = packed(&tree, "first.tar.gz");
        assert_eq!(first, packed(&tree, "second.tar.gz"), "packed twice");
        assert_eq!(first, packed(&copy, "copy.tar.gz"), "packed from elsewhere");
    }

    /// Both checksum shapes, read the way each source publishes them — including the `*` a
    /// `sha256sum` binary-mode line carries.
    #[test]
    fn a_published_checksum_is_read_from_either_shape() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir
            .path()
            .join("otelcol-contrib_0.115.0_linux_amd64.tar.gz");
        std::fs::write(&artifact, b"x").expect("write");

        let sums = dir.path().join("sums");
        std::fs::write(
            &sums,
            "aaaa  other.tar.gz\nbbbb *otelcol-contrib_0.115.0_linux_amd64.tar.gz\n",
        )
        .expect("write");
        // Read through the same code the network path uses, with a `file:` URL standing in for the
        // download — the parsing is the part worth testing.
        assert_eq!(
            parse_sums(&std::fs::read_to_string(&sums).expect("read"), &artifact),
            Some("bbbb".to_string())
        );
        assert_eq!(
            parse_sums("aaaa  something-else\n", &artifact),
            None,
            "a file with no line for this artifact is not a checksum for it"
        );
    }

    /// An upload the Server refuses before it reads the body — an assigned Set
    /// (SRV-deployments-and-pinned-rollouts), an unknown identity, a full store — leaves the
    /// operator with a transport error and no status:
    /// the refusal races a body already in flight and loses. What the operator must still be told
    /// is *why the Server said no*, never "cannot reach" about a Server that answered.
    ///
    /// The stand-in Server here drops the upload connection without answering at all, which is the
    /// same thing seen from the client and the deterministic form of it: a race that sometimes
    /// delivers the response would be a test that sometimes passes.
    #[tokio::test]
    async fn a_refusal_lost_with_the_upload_is_asked_for_again() {
        use std::io::Write;

        // What `main` does before anything builds a client (SEC-tls13-transports-bounded).
        hivevm_tls::install_ring_provider();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let server = format!("http://{}", listener.local_addr().expect("addr"));
        std::thread::spawn(move || {
            let mut uploads = 0;
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                // Byte at a time, stopping at the blank line: reading the head must never spill
                // into a body this Server has decided not to read.
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut byte) {
                        Ok(1) => head.push(byte[0]),
                        _ => break,
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                if !head.contains("/entries/") {
                    // The Set call is answered as the real Server answers it — body read first,
                    // so the response is not what a reset takes away.
                    let length: usize = head
                        .to_ascii_lowercase()
                        .split("content-length:")
                        .nth(1)
                        .and_then(|rest| rest.split("\r\n").next())
                        .and_then(|value| value.trim().parse().ok())
                        .unwrap_or(0);
                    let mut body = vec![0u8; length];
                    let _ = stream.read_exact(&mut body);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
                    );
                    continue;
                }
                uploads += 1;
                if uploads == 1 {
                    // The artifact is still being written; this connection ends with nothing on it.
                    continue;
                }
                let refusal = b"{\"error\":\"set otelcol@0.0.1@otelcol is assigned to an Agent\"}";
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        refusal.len()
                    )
                    .as_bytes(),
                );
                let _ = stream.write_all(refusal);
            }
        });

        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("otelcol_0.0.1_linux_amd64.tar.gz");
        // Comfortably past any socket buffer, so the write is still in progress when the
        // connection goes — the shape a real artifact has and a two-byte body would not.
        std::fs::write(&artifact, vec![0u8; 8 * 1024 * 1024]).expect("write");
        let plan = Plan {
            os: "linux".into(),
            arch: "amd64".into(),
            sources: vec![Download {
                url: String::new(),
                checksum: ChecksumSource::BareDigest { url: String::new() },
            }],
            action: Action::AsPublished,
            out_name: "otelcol_0.0.1_linux_amd64.tar.gz".into(),
            block_hint: String::new(),
        };

        let client = http().expect("client");
        let error = upload(&client, &server, "otelcol", "0.0.1", &plan, &artifact)
            .await
            .expect_err("an upload nothing accepted is not a success");
        assert!(
            error.contains("409 Conflict") && error.contains("assigned to an Agent"),
            "the operator is told what the Server refused, not that it could not be reached: {error}"
        );
    }

    /// Every *supervised* agent this tool can fetch carries a default Configuration, and each one
    /// is storable: the name follows the CLT-installed-service-and-layout grammar the Server
    /// enforces (which admits no dot, so no file extension), the body is not empty (the Server
    /// refuses an empty one), and it is stated for its Agent type, so a Deployment holding it fits
    /// it to that type alone (SRV-deployments-and-pinned-rollouts).
    ///
    /// This is the test that fails when a variant is added and its default is forgotten, which is
    /// the only way an agent could reach a Server with a package and nothing to run. The Client's
    /// own package is the one exemption, and it is stated below rather than skipped.
    #[test]
    fn every_agent_carries_a_storable_default_configuration() {
        for agent in AgentKind::value_variants() {
            let defaults = agent.default_configurations();
            let service_name = agent.source().service_name;
            if matches!(agent, AgentKind::Supervisor) {
                // The one package nothing supervises. A Client reads `supervisor.toml` on its own
                // host, and the fleet owns only the `[[supervisor]]` half of it
                // (CLT-supervisor-set-and-log-level), so there is no body this tool could put on a
                // Server — and an offer needs none: the consent that admits this package is already
                // in that file (CLT-self-update-one-lifecycle).
                assert!(
                    defaults.is_empty(),
                    "{service_name} is the Client itself; a Configuration for it would be a \
                     decision this test has not been told about"
                );
                continue;
            }
            assert!(
                !defaults.is_empty(),
                "{service_name} has no default configuration"
            );
            for config in defaults {
                assert!(
                    !config.name.is_empty()
                        && config
                            .name
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                    "{service_name}: {:?} is not a name the Server would accept",
                    config.name
                );
                assert!(
                    !config.body.trim().is_empty(),
                    "{service_name}: {} has an empty body",
                    config.name
                );
                assert_eq!(
                    config.service_name, service_name,
                    "{service_name}: {} would fit every Agent type of its Deployment",
                    config.name
                );
            }
        }
    }

    /// The head of a squashfs superblock: the magic, and an inode count of 16.
    const SUPERBLOCK: &[u8] = b"hsqs\x10\x00\x00\x00";

    /// A type-2 AppImage as its runtime is laid out: a 64-bit little-endian ELF header carrying
    /// the `AI\x02` mark, whose section header table — `shnum` entries of `shentsize` bytes from
    /// `shoff` — ends where `tail` begins.
    fn appimage(shoff: u64, shentsize: u16, shnum: u16, tail: &[u8]) -> Vec<u8> {
        let mut image = vec![0u8; 64];
        image[0..4].copy_from_slice(b"\x7fELF");
        image[4] = 2;
        image[5] = 1;
        image[8..11].copy_from_slice(b"AI\x02");
        image[0x28..0x30].copy_from_slice(&shoff.to_le_bytes());
        image[0x3A..0x3C].copy_from_slice(&shentsize.to_le_bytes());
        image[0x3C..0x3E].copy_from_slice(&shnum.to_le_bytes());
        let end =
            usize::try_from(shoff).expect("small") + usize::from(shentsize) * usize::from(shnum);
        image.resize(end, 0);
        image.extend_from_slice(tail);
        image
    }

    /// The AppImage's file system is found where its ELF program ends, as its header says, and
    /// only a file that is a type-2 AppImage with a squashfs file system there is taken for one.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn an_appimages_file_system_is_found_where_its_program_ends() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |bytes: Vec<u8>| {
            let path = dir.path().join("glpi-agent.AppImage");
            std::fs::write(&path, bytes).expect("write");
            appimage_file_system(&path)
        };
        assert_eq!(
            at(appimage(4096, 64, 30, b"hsqs\x10\x27\x00\x00 and the rest")),
            Ok((4096 + 64 * 30, 10_000))
        );

        let mut not_elf = appimage(4096, 64, 30, SUPERBLOCK);
        not_elf[0] = b'#';
        let mut no_mark = appimage(4096, 64, 30, SUPERBLOCK);
        no_mark[8] = 0;
        let mut elf32 = appimage(4096, 64, 30, SUPERBLOCK);
        elf32[4] = 1;
        for (bytes, why) in [
            (not_elf, "no ELF file"),
            (no_mark, "no AppImage type-2 mark"),
            (elf32, "no 64-bit little-endian ELF file"),
            (
                appimage(4096, 64, 30, b"PK\x03\x04\0\0\0\0"),
                "no squashfs file system",
            ),
            (appimage(4096, 64, 30, b""), "nothing follows"),
            (appimage(4096, 64, 30, b"hsqs"), "nothing follows"),
            (b"\x7fELF".to_vec(), "shorter than an ELF header"),
        ] {
            let err = at(bytes).expect_err(why);
            assert!(err.contains("is not a type-2 AppImage"), "{err}");
            assert!(err.contains(why), "{err}");
        }
    }

    /// The repack never runs what it downloaded: a file that is a program but no AppImage is
    /// refused before anything executes it — under `--appimage-extract`, this one would have left
    /// its mark.
    /// Verifies: CLT-glpi-agent-kind
    #[cfg(unix)]
    #[test]
    fn the_repack_runs_nothing_it_downloaded() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let ran = dir.path().join("ran");
        let downloaded = dir.path().join("glpi-agent-1.19-x86_64.AppImage");
        std::fs::write(
            &downloaded,
            format!(
                "#!/bin/sh\ntouch '{}'\nmkdir squashfs-root\n",
                ran.display()
            ),
        )
        .expect("write");
        std::fs::set_permissions(&downloaded, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        let out = dir.path().join("glpi-agent_1.19.0_linux_amd64.tar.gz");
        let err = repack_appimage(&downloaded, "glpi-agent-1.19.0", &out).expect_err("refused");
        assert!(err.contains("is not a type-2 AppImage"), "{err}");
        assert!(!ran.exists(), "the download was run");
        assert!(!out.exists());
    }

    /// A file system whose superblock states more inodes than a tree package may carry members is
    /// refused before `unsquashfs` is asked anything, so nothing of it is extracted; one at the
    /// cap passes on to the version check.
    /// Verifies: CLT-glpi-agent-kind, PKG-signed-packages-and-delivery
    #[cfg(unix)]
    #[test]
    fn a_file_system_of_more_inodes_than_a_tree_may_carry_is_not_extracted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let calls = dir.path().join("calls");
        let program =
            unsquashfs_stand_in(dir.path(), "unsquashfs version 4.5.1 (2022/03/17)", &calls);
        let image = dir.path().join("glpi-agent-1.19-x86_64.AppImage");
        let out = dir.path().join("glpi-agent_1.19.0_linux_amd64.tar.gz");
        let over = u32::try_from(MAX_TREE_MEMBERS + 1).expect("small");
        let mut head = b"hsqs".to_vec();
        head.extend_from_slice(&over.to_le_bytes());
        std::fs::write(&image, appimage(4096, 64, 30, &head)).expect("write");
        let err = repack_appimage_with(
            &program.to_string_lossy(),
            &image,
            "glpi-agent-1.19.0",
            &out,
        )
        .expect_err("refused");
        assert!(err.contains(&format!("{over} inodes")), "{err}");
        assert!(err.contains("nothing was extracted"), "{err}");
        assert!(!calls.exists(), "unsquashfs was run");
        assert!(!out.exists());

        let at_cap = u32::try_from(MAX_TREE_MEMBERS).expect("small");
        assert_eq!(admit_inodes(&image, at_cap), Ok(()));
        assert!(admit_inodes(&image, u32::MAX).is_err());
    }

    /// A host without `unsquashfs` is told which program the repack needs, rather than meeting a
    /// bare "No such file or directory".
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn a_repack_without_unsquashfs_names_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let image = dir.path().join("glpi-agent.AppImage");
        std::fs::write(&image, appimage(4096, 64, 30, SUPERBLOCK)).expect("write");
        let program = "unsquashfs-that-is-not-installed";
        let err = extract_squashfs(program, &image, 4096 + 64 * 30, &dir.path().join("root"))
            .expect_err("refused");
        assert!(err.contains(program), "{err}");
        assert!(err.contains("squashfs-tools"), "{err}");
        assert!(err.contains("without running it"), "{err}");
    }

    /// A stand-in for `unsquashfs` that answers `-version` with `banner` and otherwise extracts a
    /// GLPI-shaped tree to its `-dest`: `AppRun`, the agent's script, and `.DirIcon` linking the
    /// icon. Each call's arguments are appended to `calls`.
    #[cfg(unix)]
    fn unsquashfs_stand_in(dir: &Path, banner: &str, calls: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("unsquashfs");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\n\
                 [ \"$1\" = --ready ] && exit 0\n\
                 echo \"$*\" >> '{calls}'\n\
                 if [ \"$1\" = -version ]; then echo '{banner}'; echo 'copyright'; exit 0; fi\n\
                 while [ $# -gt 1 ]; do [ \"$1\" = -dest ] && dest=$2; shift; done\n\
                 mkdir -p \"$dest/usr/bin\"\n\
                 printf entry > \"$dest/AppRun\"\n\
                 chmod 755 \"$dest/AppRun\"\n\
                 printf agent > \"$dest/usr/bin/glpi-agent\"\n\
                 printf icon > \"$dest/glpi-agent.png\"\n\
                 ln -s glpi-agent.png \"$dest/.DirIcon\"\n\
                 printf 'APPDIR=$ORIGIN\\nAPPDIR_LIBC_VERSION=2.27\\n' > \"$dest/AppRun.env\"\n\
                 mkdir -p \"$dest/runtime/compat/lib64\" \"$dest/runtime/default/lib64\"\n\
                 printf loader > \"$dest/runtime/compat/lib64/ld-linux-x86-64.so.2\"\n\
                 ln -s /lib64/ld-linux-x86-64.so.2 \
                   \"$dest/runtime/default/lib64/ld-linux-x86-64.so.2\"\n",
                calls = calls.display(),
            ),
        )
        .expect("write");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        // A script written moments ago fails to exec with `ETXTBSY` while another test thread's
        // fork still holds the write handle; once it has run, no handle is left.
        for attempt in 1.. {
            match std::process::Command::new(&program).arg("--ready").status() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 100 => {
                    // `ETXTBSY` clears when another thread's fork closes the handle.
                    // timed: that close is no event to wait on; at most 100 attempts.
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("the stand-in {} does not run: {e}", program.display()),
                Ok(_) => break,
            }
        }
        program
    }

    /// The members of the `.tar.gz` at `artifact`, without a trailing `/`.
    #[cfg(unix)]
    fn members(artifact: &Path) -> Vec<String> {
        let file = std::fs::File::open(artifact).expect("open");
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        archive
            .entries()
            .expect("entries")
            .map(|entry| {
                let entry = entry.expect("entry");
                let path = entry.path().expect("path").to_string_lossy().into_owned();
                path.trim_end_matches('/').to_string()
            })
            .collect()
    }

    /// The whole repack past the download: the version check, the extraction from where the ELF
    /// program ends, and the pack of what was extracted, with `.DirIcon` dropped, under the
    /// wrapper directory — and no staging left behind.
    /// Verifies: CLT-glpi-agent-kind
    #[cfg(unix)]
    #[test]
    fn a_repack_extracts_with_unsquashfs_and_packs_the_tree() {
        let dir = tempfile::tempdir().expect("tempdir");
        let calls = dir.path().join("calls");
        let program =
            unsquashfs_stand_in(dir.path(), "unsquashfs version 4.5.1 (2022/03/17)", &calls);
        let image = dir.path().join("glpi-agent-1.19-x86_64.AppImage");
        std::fs::write(&image, appimage(4096, 64, 30, SUPERBLOCK)).expect("write");
        let out = dir.path().join("glpi-agent_1.19.0_linux_amd64.tar.gz");

        repack_appimage_with(
            &program.to_string_lossy(),
            &image,
            "glpi-agent-1.19.0",
            &out,
        )
        .expect("repacked");

        let calls = std::fs::read_to_string(&calls).expect("calls");
        let calls: Vec<&str> = calls.lines().collect();
        assert_eq!(calls.first(), Some(&"-version"), "{calls:?}");
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(
            calls[1].contains(&format!("-offset {}", 4096 + 64 * 30)),
            "{calls:?}"
        );
        assert!(calls[1].ends_with(&*image.to_string_lossy()), "{calls:?}");

        let members = members(&out);
        for member in [
            "glpi-agent-1.19.0/AppRun",
            "glpi-agent-1.19.0/usr/bin/glpi-agent",
            "glpi-agent-1.19.0/glpi-agent.png",
        ] {
            assert!(
                members.contains(&member.to_string()),
                "{member}: {members:?}"
            );
        }
        assert!(
            !members.iter().any(|m| m.ends_with(".DirIcon")),
            "{members:?}"
        );
        assert!(
            members.contains(
                &"glpi-agent-1.19.0/runtime/default/lib64/ld-linux-x86-64.so.2".to_string()
            ),
            "the host loader's link is kept: {members:?}"
        );
        assert!(
            !out.with_extension("staging").exists(),
            "the staging is left behind"
        );
    }

    /// An `unsquashfs` older than 4.5.1 is refused before it is handed the download, and so is
    /// one whose version cannot be read.
    /// Verifies: CLT-glpi-agent-kind
    #[cfg(unix)]
    #[test]
    fn unsquashfs_older_than_4_5_1_is_refused() {
        for banner in [
            "unsquashfs version 4.5 (2021/07/22)",
            "unsquashfs version 4.4 (2019/08/29)",
            "unsquashfs version 4.5-git (2021/09/01)",
            "Usage: unsquashfs [options] filesystem",
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let calls = dir.path().join("calls");
            let program = unsquashfs_stand_in(dir.path(), banner, &calls);
            let image = dir.path().join("glpi-agent-1.19-x86_64.AppImage");
            std::fs::write(&image, appimage(4096, 64, 30, SUPERBLOCK)).expect("write");
            let out = dir.path().join("glpi-agent_1.19.0_linux_amd64.tar.gz");

            let err = repack_appimage_with(&program.to_string_lossy(), &image, "w", &out)
                .expect_err(banner);
            assert!(err.contains("4.5.1 or later"), "{banner}: {err}");
            assert!(err.contains("CVE-2021-41072"), "{banner}: {err}");
            assert_eq!(
                std::fs::read_to_string(&calls).expect("calls"),
                "-version\n",
                "{banner}: asked for nothing but its version"
            );
            assert!(!out.exists(), "{banner}");
            assert!(!out.with_extension("staging").exists(), "{banner}");
        }
    }

    /// A path already where the repack would stage its tree is refused and left as it is: it may
    /// be an operator's file in the output directory, and the repack removes its staging after.
    #[cfg(unix)]
    #[test]
    fn a_repack_leaves_a_path_where_it_would_stage_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let calls = dir.path().join("calls");
        let program =
            unsquashfs_stand_in(dir.path(), "unsquashfs version 4.5.1 (2022/03/17)", &calls);
        let image = dir.path().join("glpi-agent-1.19-x86_64.AppImage");
        std::fs::write(&image, appimage(4096, 64, 30, SUPERBLOCK)).expect("write");
        let out = dir.path().join("glpi-agent_1.19.0_linux_amd64.tar.gz");
        std::fs::write(out.with_extension("staging"), b"the operator's").expect("write");

        let err = repack_appimage_with(&program.to_string_lossy(), &image, "w", &out)
            .expect_err("refused");
        assert!(err.contains("already exists"), "{err}");
        assert_eq!(
            std::fs::read(out.with_extension("staging")).expect("kept"),
            b"the operator's"
        );
        assert!(!out.exists());
    }

    /// The version is read from the first line `unsquashfs -version` prints, and only from a
    /// number of two or three numeric parts; the minimum is 4.5.1.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_unsquashfs_version_is_read_from_its_banner() {
        for (banner, version) in [
            (
                "unsquashfs version 4.5.1 (2022/03/17)\ncopyright",
                Some((4, 5, 1)),
            ),
            ("unsquashfs version 4.6.1 (2023/03/25)", Some((4, 6, 1))),
            ("unsquashfs version 4.6 (2023/03/18)", Some((4, 6, 0))),
            ("  unsquashfs version 4.4 (2019/08/29)", Some((4, 4, 0))),
            ("unsquashfs version 4.5-git (2021/09/01)", None),
            ("unsquashfs version 4.5.1.2", None),
            ("mksquashfs version 4.5.1 (2022/03/17)", None),
            ("copyright\nunsquashfs version 4.5.1", None),
            ("", None),
        ] {
            assert_eq!(unsquashfs_version(banner), version, "{banner}");
        }
        assert_eq!(
            unsquashfs_admitted("unsquashfs", "unsquashfs version 4.5.1 (2022/03/17)"),
            Ok(())
        );
        assert_eq!(
            unsquashfs_admitted("unsquashfs", "unsquashfs version 4.7 (2025/06/01)"),
            Ok(())
        );
        let err = unsquashfs_admitted("unsquashfs", "unsquashfs version 4.5 (2021/07/22)")
            .expect_err("4.5");
        assert!(err.contains("is version 4.5.0"), "{err}");
        let err = unsquashfs_admitted("unsquashfs", "\u{1b}[2Jnot a version").expect_err("none");
        assert!(
            err.contains("\\u{1b}"),
            "the line is quoted, not printed: {err}"
        );
    }

    /// The extracted tree is packed without its desktop icon, which no agent reads.
    /// Verifies: CLT-glpi-agent-kind
    #[cfg(unix)]
    #[test]
    fn an_extracted_tree_is_packed_without_its_desktop_icon() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("squashfs-root");
        extracted_tree(&tree);
        std::fs::write(tree.join("glpi-agent.png"), b"icon").expect("write");
        std::os::unix::fs::symlink("glpi-agent.png", tree.join(".DirIcon")).expect("link");
        let out = dir.path().join("packed.tar.gz");

        pack_extracted(&tree, "glpi-agent-1.19.0", &out).expect("packed");

        let members = members(&out);
        assert!(
            members.contains(&"glpi-agent-1.19.0/AppRun".to_string()),
            "{members:?}"
        );
        assert!(
            members.contains(&"glpi-agent-1.19.0/glpi-agent.png".to_string()),
            "{members:?}"
        );
        assert!(
            !members.iter().any(|m| m.ends_with(".DirIcon")),
            "{members:?}"
        );
    }

    /// An extracted AppImage tree as upstream builds it: `AppRun`, its `AppRun.env`, and both
    /// runtimes, the default one's loader an absolute link to the host's, the compat one's
    /// `libcrypt.so.1` a link naming a file that runtime does not hold.
    #[cfg(unix)]
    fn extracted_tree(tree: &Path) {
        std::fs::create_dir_all(tree.join("usr/bin")).expect("create");
        std::fs::create_dir_all(tree.join("runtime/compat/lib/x86_64-linux-gnu")).expect("create");
        std::fs::create_dir_all(tree.join("runtime/compat/lib64")).expect("create");
        std::fs::create_dir_all(tree.join("runtime/default/lib64")).expect("create");
        std::fs::write(tree.join("AppRun"), b"entry").expect("write");
        std::fs::write(
            tree.join("AppRun.env"),
            "APPDIR=$ORIGIN\n\
             APPDIR_LIBC_LIBRARY_PATH=$APPDIR/runtime/compat/lib64\n\
             APPDIR_LIBC_VERSION=2.27\n\
             LANG=C\n",
        )
        .expect("write");
        std::fs::write(
            tree.join("runtime/compat/lib/x86_64-linux-gnu/ld-2.27.so"),
            b"the-bundled-loader",
        )
        .expect("write");
        std::os::unix::fs::symlink(
            "../lib/x86_64-linux-gnu/ld-2.27.so",
            tree.join("runtime/compat/lib64/ld-linux-x86-64.so.2"),
        )
        .expect("link the bundled loader");
        std::os::unix::fs::symlink(
            "/lib64/ld-linux-x86-64.so.2",
            tree.join("runtime/default/lib64/ld-linux-x86-64.so.2"),
        )
        .expect("link the host loader");
        // Upstream's one dangling library link: the file it names sits in the tree's `lib/`.
        std::fs::create_dir_all(tree.join("lib/x86_64-linux-gnu")).expect("create");
        std::fs::write(
            tree.join("lib/x86_64-linux-gnu/libcrypt-2.27.so"),
            b"the-bundled-libcrypt",
        )
        .expect("write");
        std::os::unix::fs::symlink(
            "libcrypt-2.27.so",
            tree.join("runtime/compat/lib/x86_64-linux-gnu/libcrypt.so.1"),
        )
        .expect("link the bundled libcrypt where upstream links it");
    }

    /// The repack keeps upstream's runtimes as `AppRun` chooses between them: the default runtime
    /// with its one absolute link, to the host's program loader, which the kind names and the
    /// Client creates, the compat runtime as built, and `AppRun.env` byte for byte. A link that
    /// names nothing in the tree, the compat runtime's `libcrypt.so.1` among them, is dropped.
    /// Verifies: CLT-glpi-agent-kind
    #[cfg(unix)]
    #[test]
    fn an_extracted_tree_keeps_upstreams_runtimes_as_built() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("squashfs-root");
        extracted_tree(&tree);
        let env = std::fs::read(tree.join("AppRun.env")).expect("AppRun.env");
        let out = dir.path().join("packed.tar.gz");

        pack_extracted(&tree, "glpi-agent-1.19.0", &out).expect("packed");

        let dest = dir.path().join("unpacked");
        std::fs::create_dir_all(&dest).expect("create");
        hivevm_archive::extract_tree(&out, Path::new("AppRun"), GLPI_TREE_LINKS, &dest, None)
            .expect("the packed tree is one a Client installs");
        assert_eq!(
            std::fs::read_link(dest.join("runtime/default/lib64/ld-linux-x86-64.so.2"))
                .expect("the host loader's link"),
            Path::new("/lib64/ld-linux-x86-64.so.2")
        );
        assert_eq!(
            std::fs::read(dest.join("runtime/compat/lib64/ld-linux-x86-64.so.2")).expect("loader"),
            b"the-bundled-loader"
        );
        assert_eq!(
            std::fs::read(dest.join("AppRun.env")).expect("AppRun.env"),
            env,
            "AppRun.env is upstream's"
        );
        assert!(
            std::fs::symlink_metadata(
                dest.join("runtime/compat/lib/x86_64-linux-gnu/libcrypt.so.1")
            )
            .is_err(),
            "a link that names nothing in the tree is dropped"
        );
    }

    /// Nothing before the pack follows a link of the download: a `.DirIcon` linking out of the
    /// tree is removed as the link, its target untouched; an `AppRun` that is a link, and a tree
    /// root that is one, are refused with nothing packed; and an absolute link the kind does not
    /// name, beside the one it keeps, still fails the pack.
    /// Verifies: CLT-glpi-agent-kind
    #[cfg(unix)]
    #[test]
    fn the_repack_follows_no_link_of_the_download() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = dir.path().join("operator");
        std::fs::create_dir_all(outside.join("keep")).expect("create");
        std::fs::write(outside.join("file"), b"the-operators-file").expect("write");
        std::fs::write(outside.join("keep/inner"), b"inner").expect("write");

        for (n, target) in [outside.join("file"), outside.join("keep")]
            .iter()
            .enumerate()
        {
            let tree = dir.path().join(format!("icon-{n}"));
            extracted_tree(&tree);
            std::os::unix::fs::symlink(target, tree.join(".DirIcon")).expect("link out");
            let out = dir.path().join(format!("icon-{n}.tar.gz"));
            pack_extracted(&tree, "glpi-agent-1.19.0", &out).expect("packed");
            assert!(std::fs::symlink_metadata(tree.join(".DirIcon")).is_err());
            assert!(!members(&out).iter().any(|m| m.ends_with(".DirIcon")));
        }
        assert_eq!(
            std::fs::read(outside.join("file")).expect("untouched"),
            b"the-operators-file"
        );
        assert_eq!(
            std::fs::read(outside.join("keep/inner")).expect("untouched"),
            b"inner"
        );

        let linked_apprun = dir.path().join("apprun");
        extracted_tree(&linked_apprun);
        std::fs::remove_file(linked_apprun.join("AppRun")).expect("remove");
        std::os::unix::fs::symlink(outside.join("file"), linked_apprun.join("AppRun"))
            .expect("link out");
        let out = dir.path().join("apprun.tar.gz");
        let err = pack_extracted(&linked_apprun, "glpi-agent-1.19.0", &out).expect_err("AppRun");
        assert!(err.contains("no AppRun"), "{err}");
        assert!(!out.exists());

        let real = dir.path().join("real-root");
        extracted_tree(&real);
        let linked_root = dir.path().join("linked-root");
        std::os::unix::fs::symlink(&real, &linked_root).expect("link the root");
        let out = dir.path().join("root.tar.gz");
        let err = pack_extracted(&linked_root, "glpi-agent-1.19.0", &out).expect_err("the root");
        assert!(err.contains("is no directory"), "{err}");
        assert!(!out.exists());

        let unnamed = dir.path().join("unnamed");
        extracted_tree(&unnamed);
        std::os::unix::fs::symlink(
            "/lib/x86_64-linux-gnu/libc.so.6",
            unnamed.join("runtime/default/lib64/libc.so.6"),
        )
        .expect("link out");
        let out = dir.path().join("unnamed.tar.gz");
        let err = pack_extracted(&unnamed, "glpi-agent-1.19.0", &out).expect_err("unnamed");
        assert!(
            err.contains(
                r#""runtime/default/lib64/libc.so.6" -> "/lib/x86_64-linux-gnu/libc.so.6""#
            ),
            "{err}"
        );
        assert!(!err.contains("ld-linux-x86-64.so.2\" ->"), "{err}");
        assert!(!out.exists());
    }

    /// A tree without `AppRun` has nothing the kind could start, so it is refused before anything
    /// is packed.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn an_extracted_tree_without_apprun_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("squashfs-root");
        std::fs::create_dir_all(tree.join("usr/bin")).expect("create");
        std::fs::write(tree.join("usr/bin/glpi-agent"), b"agent").expect("write");
        let out = dir.path().join("packed.tar.gz");

        let err = pack_extracted(&tree, "glpi-agent-1.19.0", &out).expect_err("refused");
        assert!(err.contains("no AppRun"), "{err}");
        assert!(!out.exists());
    }

    /// The Configuration uploaded beside the GLPI package is the file the `glpi` kind points its
    /// agent's `--conf-file` at, for the Agent type the kind presents: the packing half of the
    /// name contract, whose client half is
    /// `the_agent_reads_the_configuration_by_its_contracted_name`. Renamed on one side only, the
    /// agent would start against a file that does not exist.
    /// Verifies: CLT-glpi-agent-kind
    #[test]
    fn the_glpi_configuration_is_the_file_the_kind_points_its_agent_at() {
        let configurations = AgentKind::GlpiAgent.default_configurations();
        assert_eq!(configurations.len(), 1);
        assert_eq!(configurations[0].name, "glpi-agent-conf");
        assert_eq!(configurations[0].service_name, "glpi-agent");
        assert_eq!(
            AgentKind::GlpiAgent.source().service_name,
            configurations[0].service_name
        );
    }

    /// The repack keeps exactly the link the `glpi` kind names, by its path and target: the packing
    /// half of the kept-link contract, whose client half is `the_defaults_are_the_artifacts` in the
    /// kind. Changed on one side only, the Client would refuse the tree the tool packed.
    /// Verifies: CLT-glpi-agent-kind, CLT-plugins-act-through-the-core
    #[test]
    fn the_glpi_tree_keeps_the_link_the_kind_names() {
        assert_eq!(
            GLPI_TREE_LINKS,
            [KeptLink {
                path: "runtime/default/lib64/ld-linux-x86-64.so.2",
                target: "/lib64/ld-linux-x86-64.so.2",
            }]
        );
    }

    /// The upload asks before it writes: a Configuration the Server already holds is left exactly
    /// as it is — operator edits included — and only the missing one is stored.
    ///
    /// The stand-in Server answers `200` for `otelcol-conf` and `404` for `otelcol-contrib-conf`,
    /// and records every request, so what the test asserts is the *absence* of a PUT over the top
    /// of the existing one.
    #[tokio::test]
    async fn a_default_configuration_the_server_already_holds_is_not_written_over() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};

        hivevm_tls::install_ring_provider();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let server = format!("http://{}", listener.local_addr().expect("addr"));
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut byte) {
                        Ok(1) => head.push(byte[0]),
                        _ => break,
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let Some(line) = head.lines().next() else {
                    continue;
                };
                recorded.lock().expect("lock").push(line.to_string());
                // A body must be read before the answer, or the response races a reset.
                let length: usize = head
                    .to_ascii_lowercase()
                    .split("content-length:")
                    .nth(1)
                    .and_then(|rest| rest.split("\r\n").next())
                    .and_then(|value| value.trim().parse().ok())
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                let _ = stream.read_exact(&mut body);
                let answer = if line.starts_with("GET") && line.contains("/otelcol-conf ") {
                    "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}"
                } else if line.starts_with("GET") {
                    "HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}"
                } else {
                    "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}"
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });

        for agent in [AgentKind::Otelcol, AgentKind::OtelcolContrib] {
            upload_default_configurations(&http().expect("client"), &server, agent)
                .await
                .expect("the Server accepted the one it was missing");
        }

        let seen = seen.lock().expect("lock").clone();
        assert!(
            seen.iter().any(|r| r.starts_with("PUT")
                && r.contains("/api/v1/configurations/otelcol-contrib-conf")),
            "the missing configuration is stored: {seen:?}"
        );
        assert!(
            !seen
                .iter()
                .any(|r| r.starts_with("PUT") && r.contains("/api/v1/configurations/otelcol-conf")),
            "the one the Server already holds is left alone: {seen:?}"
        );
    }

    /// `--cacert` is what lets the tool upload to a fleet whose Server certificate a self-made CA
    /// signed: with it the Server is trusted, and without it the same Server is refused for the
    /// reason the operator would otherwise meet — a certificate no system root vouches for.
    ///
    /// Verifies: SEC-tls13-transports-bounded
    #[tokio::test]
    async fn a_server_signed_by_the_named_ca_is_trusted_and_only_then() {
        use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        use std::io::Write;
        use std::sync::Arc;

        hivevm_tls::install_ring_provider();

        let ca_key = KeyPair::generate().expect("ca key");
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("ca params");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = ca_params.self_signed(&ca_key).expect("ca");
        let issuer = Issuer::new(ca_params, ca_key);
        let key = KeyPair::generate().expect("key");
        let leaf = CertificateParams::new(vec!["127.0.0.1".to_string()])
            .expect("params")
            .signed_by(&key, &issuer)
            .expect("leaf");

        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(hivevm_tls::provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .expect("versions")
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from(leaf.der().to_vec())],
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
                )
                .expect("server config"),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let server = format!("https://{}", listener.local_addr().expect("addr"));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let Ok(connection) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                    continue;
                };
                let mut tls = rustls::StreamOwned::new(connection, stream);
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match tls.read(&mut byte) {
                        Ok(1) => head.push(byte[0]),
                        _ => break,
                    }
                }
                let length: usize = String::from_utf8_lossy(&head)
                    .to_ascii_lowercase()
                    .split("content-length:")
                    .nth(1)
                    .and_then(|rest| rest.split("\r\n").next())
                    .and_then(|value| value.trim().parse().ok())
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                let _ = tls.read_exact(&mut body);
                let _ = tls.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
                );
                let _ = tls.flush();
            }
        });

        let dir = tempfile::tempdir().expect("tempdir");
        let cacert = dir.path().join("ca.pem");
        std::fs::write(&cacert, ca.pem()).expect("write");
        let url = format!("{server}/api/v1/packages/otelcol/0.0.1");

        let trusting = server_http(Some(&cacert)).expect("the CA reads");
        put_json(&trusting, &url, "{}".to_string())
            .await
            .expect("a Server the named CA signed is reached");

        let error = put_json(&server_http(None).expect("client"), &url, "{}".to_string())
            .await
            .expect_err("without --cacert the same Server is not trusted");
        assert!(error.contains("UnknownIssuer"), "{error}");
    }

    /// A `--cacert` that names no certificate is refused when it is read, before any download,
    /// rather than surfacing as an untrusted Server at the very end.
    #[test]
    fn a_cacert_without_a_certificate_is_refused_up_front() {
        let dir = tempfile::tempdir().expect("tempdir");
        let empty = dir.path().join("empty.pem");
        std::fs::write(&empty, "").expect("write");
        let error = server_http(Some(&empty)).expect_err("an empty file is no CA");
        assert!(error.contains("no certificates"), "{error}");

        let missing = dir.path().join("missing.pem");
        let error = server_http(Some(&missing)).expect_err("a missing file is no CA");
        assert!(error.contains("cannot read"), "{error}");
    }

    /// A stand-in release host on the loopback that answers every request with `head` and then
    /// `body`, and then holds the connection open without closing it. A reader that waited for the
    /// end of a body it should have refused would wait past the test's timeout.
    fn holding_host(head: String, body: Vec<u8>) -> String {
        stand_in(head, body, true)
    }

    /// A stand-in release host on the loopback that answers every request with `head` and then
    /// `body`. With `hold`, it then keeps the connection open; without, it closes it.
    fn stand_in(head: String, body: Vec<u8>, hold: bool) -> String {
        use std::io::Write;

        // What `main` does before anything builds a client (SEC-tls13-transports-bounded).
        hivevm_tls::install_ring_provider();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}/artifact", listener.local_addr().expect("addr"));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut byte) {
                        Ok(1) => request.push(byte[0]),
                        _ => break,
                    }
                }
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
                if hold {
                    std::thread::spawn(move || {
                        // timed: holds the connection open past the test's deadline; nothing
                        // waits on this sleep.
                        std::thread::sleep(std::time::Duration::from_secs(60));
                        drop(stream);
                    });
                }
            }
        });
        url
    }

    /// Long enough for a loopback answer, short enough that a reader waiting on a held connection
    /// fails the test rather than hanging it.
    const PROMPTLY: std::time::Duration = std::time::Duration::from_secs(10);

    /// A response whose `Content-Length` states more than the cap is refused before a byte of its
    /// body is read: the stand-in sends the head alone and holds the connection, so a reader that
    /// went on to the body would never return. A download refused so writes no file.
    /// Verifies: Q-2
    #[tokio::test]
    async fn a_stated_length_over_the_cap_is_refused_up_front() {
        let url = holding_host(
            "HTTP/1.1 200 OK\r\ncontent-length: 1048577\r\n\r\n".to_string(),
            Vec::new(),
        );
        let error = tokio::time::timeout(PROMPTLY, get_bytes_within(&url, 1024 * 1024))
            .await
            .expect("refused without reading the body")
            .expect_err("a body stated over the cap is not read");
        assert!(
            error.contains("states 1048577 bytes, more than the 1048576"),
            "{error}"
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("artifact");
        let error = tokio::time::timeout(PROMPTLY, download_within(&url, &dest, 1024 * 1024))
            .await
            .expect("refused without reading the body")
            .expect_err("an artifact stated over the cap is not downloaded");
        assert!(error.contains("states 1048577 bytes"), "{error}");
        assert!(!dest.exists(), "nothing is written for a refused artifact");
    }

    /// A response that states no length is refused as soon as it passes the cap, not once it ends:
    /// the stand-in sends four times the cap and holds the connection, so a reader that read it
    /// whole would never return. A download refused so removes what it wrote. A body of exactly
    /// the cap is read whole.
    /// Verifies: Q-2
    #[tokio::test]
    async fn a_body_past_the_cap_is_refused_before_it_is_read_whole() {
        const CAP: u64 = 64 * 1024;
        let unstated = "HTTP/1.1 200 OK\r\n\r\n".to_string();
        let url = holding_host(unstated.clone(), vec![b'x'; 4 * CAP as usize]);
        let error = tokio::time::timeout(PROMPTLY, get_bytes_within(&url, CAP))
            .await
            .expect("refused before the end of the body")
            .expect_err("a body past the cap is not kept");
        assert!(error.contains("sent more than the 65536 bytes"), "{error}");

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("artifact");
        let error = tokio::time::timeout(PROMPTLY, download_within(&url, &dest, CAP))
            .await
            .expect("refused before the end of the body")
            .expect_err("an artifact past the cap is not kept");
        assert!(error.contains("sent more than the 65536 bytes"), "{error}");
        assert!(!dest.exists(), "the truncated artifact is removed");

        // At the cap and no further: the stated length gives the body its end, though the
        // stand-in holds the connection.
        let at_cap = holding_host(
            format!("HTTP/1.1 200 OK\r\ncontent-length: {CAP}\r\n\r\n"),
            vec![b'x'; CAP as usize],
        );
        let body = tokio::time::timeout(PROMPTLY, get_bytes_within(&at_cap, CAP))
            .await
            .expect("answered")
            .expect("a body of exactly the cap is read");
        assert_eq!(body.len() as u64, CAP);
        tokio::time::timeout(PROMPTLY, download_within(&at_cap, &dest, CAP))
            .await
            .expect("answered")
            .expect("an artifact of exactly the cap is downloaded");
        assert_eq!(std::fs::metadata(&dest).expect("written").len(), CAP);
    }

    /// A download whose connection ends before the length it stated leaves no file behind: the
    /// truncated artifact is removed as one refused past its cap is.
    /// Verifies: Q-2
    #[tokio::test]
    async fn a_download_cut_short_leaves_no_file() {
        let url = stand_in(
            "HTTP/1.1 200 OK\r\ncontent-length: 1000\r\nconnection: close\r\n\r\n".to_string(),
            vec![b'x'; 10],
            false,
        );
        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("artifact");
        let error = tokio::time::timeout(PROMPTLY, download_within(&url, &dest, 1024 * 1024))
            .await
            .expect("answered")
            .expect_err("a body cut short is no artifact");
        assert!(error.contains("cannot download"), "{error}");
        assert!(!dest.exists(), "the truncated artifact is removed");
    }

    /// A refusal whose reason states more than [`MAX_REFUSAL`] is reported by its status alone,
    /// without reading the reason: the stand-in sends the head and holds the connection.
    /// Verifies: Q-2
    #[tokio::test]
    async fn a_refusal_over_its_cap_keeps_the_status_and_drops_the_reason() {
        let url = holding_host(
            format!(
                "HTTP/1.1 403 Forbidden\r\ncontent-length: {}\r\n\r\n",
                MAX_REFUSAL + 1
            ),
            Vec::new(),
        );
        let response = http()
            .expect("client")
            .get(&url)
            .send()
            .await
            .expect("answered");
        let error = tokio::time::timeout(PROMPTLY, expect_ok(response, &url))
            .await
            .expect("refused without reading the reason")
            .expect_err("a 403 is no success");
        assert_eq!(error, format!("{url} answered 403 Forbidden"));
    }
}
