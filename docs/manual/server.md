# The Server

[← User Manual](README.md) · [The Client →](client.md)

The Server is the control plane: it holds the configuration the fleet should run, tracks what every
Agent reports back, distributes software, and exposes all of it as an OpenAPI-described REST API. It
runs on Linux, as an ordinary foreground process — unlike the Client, it does not install itself as
a service.

- [What the Server does](#what-the-server-does)
- [Running it](#running-it)
- [Configuration reference](#configuration-reference)
- [Where the Server keeps its state](#where-the-server-keeps-its-state)
- [Moving the records into PostgreSQL](#moving-the-records-into-postgresql)
- [Several instances](#several-instances)
- [Upgrading to one data directory](#upgrading-to-one-data-directory)
- [Mutual TLS: proving who is on the connection](#mutual-tls-proving-who-is-on-the-connection)
- [Enrolment: a new host, approved by an operator](#enrolment-a-new-host-approved-by-an-operator)
- [Configurations: what the fleet runs](#configurations-what-the-fleet-runs)
- [Packages and Deployments: distributing software](#packages-and-deployments-distributing-software)
- [The REST API](#the-rest-api)
- [Authentication](#authentication)
- [Upgrading to admission by certificate alone](#upgrading-to-admission-by-certificate-alone)
- [TLS](#tls)
- [The fleet's own telemetry](#the-fleets-own-telemetry)
- [Moving the fleet: connection settings](#moving-the-fleet-connection-settings)
- [What the Server does not do](#what-the-server-does-not-do)

## What the Server does

- **Distributes Configurations and packages through Deployments — when you say so**: a
  Deployment's Selector aims, saving stores, an explicit rollout act of the Deployment releases,
  and every push is gated on a content hash so nothing the Agent already runs is sent again.
- **Tracks the fleet**: which Agents exist, what they report, whether they are connected, healthy,
  and in sync, which Deployment claims them and what it would release, and which packages they
  have installed.
- **Distributes packages**: versioned Sets of uploaded, signed artifacts, held by a Deployment
  beside its Configurations — released only by an explicit rollout act,
  and only ever forwards: a Package reaches an Agent when it is an upgrade over the version that
  Agent reports installed, never when it would move it back or leave it where it is.
- **Restarts a Managed Process on request** — an Agent backed by a Supervisor accepts a restart
  command, and the Agent's view follows it to its end.
- **Offers new connection settings**: a heartbeat interval or an entirely different endpoint,
  which each Agent verifies by connecting before it switches.
- **Admits an Agent on one proof**: a client certificate in the TLS handshake. It signs Agent
  certificates as a local CA, and enrols a new host only on an operator's approval.
- **Serves two listeners over TLS 1.3**: OpAMP over both transports and the package download on
  one, the REST API, the OpenAPI document and its docs page, and a rudimentary UI on the other.

## Running it

```console
$ server --config /etc/opamp/server.toml
$ server --version
```

The Server is two programs, and both read the same `server.toml` and serve the same planes:

- **`server`** keeps its state in files under `data_dir`, and nowhere else.
- **`server-ha`** does all that `server` does, and adds PostgreSQL ([`[database]`](#database)), S3
  ([`[blobs]`](#blobs)) and [several instances](#several-instances). It alone has the commands
  `migrate-to-postgres`, `blobs-to-s3` and `audit-verify --config`.

`server` refuses to start where the file or the environment names PostgreSQL or S3: it names the key
and `server-ha`, and creates or opens nothing. This manual writes `server` in the commands both
have; `server-ha` takes them alike.

| Flag | Meaning |
|---|---|
| `--config <path>` | The TOML configuration file. Without it, the file `FLEET_SERVER_CONFIG` names; without both, `server.toml` in the working directory when it exists, and otherwise none — the Server then starts from its defaults and its environment ([Configuration from the environment](#configuration-from-the-environment)). A file named by `--config` or `FLEET_SERVER_CONFIG` that does not exist fails startup, naming the path. The defaults hold no `[tls]`, so a Server configured by nothing refuses to start and names `[tls]`. |
| `--version` | Print the version and exit — the full string, `1.2.3+<commit>` for a release and `1.2.3-dev+<commit>` for a build on the way to one. |

Any other argument prints usage and exits with status 2. Logging goes to stderr and is controlled by
the `RUST_LOG` environment variable (default `info`); everything else is in the configuration file
and the `FLEET_SERVER__…` variables over it. `server pki status` reads the same configuration, from
the same places.

On Linux the Server allocates from two malloc arenas, so that its memory does not grow with every
read of the whole fleet, as a rollout makes; the environment variable `MALLOC_ARENA_MAX` sets
another count.

Under a steady fleet an instance's memory levels off at what its Agents and its database pool hold.
Each of the pool's connections keeps its buffers at the size of the largest statement it has
sent. A presence batch is written in pieces of about 1 000 Agents, so its statements no longer grow
with the Agents an instance holds, nor with the larger share it carries while another instance is
down. What the buffers come to at that bound has not been measured yet. The operator's acts keep
little beyond their answer:

| Act | What an instance keeps |
|---|---|
| A label set on an Agent | about 0.5 KiB the first time the Agent is labelled; a later set replaces it |
| A revocation | 100 to 200 bytes, for as long as the revocation is kept |
| A saved Configuration | nothing once the act is answered; revisions no Agent is assigned are collected |
| A rollout | on the instance that serves it, about 0.6 KiB for each Agent it releases, at the size of the largest rollout and not added up across rollouts: about 3 MiB at 5 000 Agents |
| An Agent reconnecting | nothing |

Stopping the Server is `SIGTERM`/`Ctrl-C`. Both listeners close at once, and the WebSocket sessions
are closed spread over `drain_secs` (default 20 seconds), so their Agents do not all reconnect in
the same instant; what is still open 2 seconds later is cut, and then the fleet's records are
written. Configurations and packages are persisted to disk, so a restart resumes with the same
fleet state; Agents reconnect on their own, each after a delay drawn over 30 seconds.

The Server refuses to start without `[tls]` and `[tls] client_ca_file`, and the refusal names what
is missing. It also refuses an `[auth]` section, and a credential key in `[connection_offer]`: the
Agent plane admits by client certificate alone (see
[Upgrading to admission by certificate alone](#upgrading-to-admission-by-certificate-alone)). For
a fleet, `opamp-fleetctl pki init` makes every certificate the Server and a new host need
([Setting up a fleet](setup.md#1-make-the-certificates)); for a first run on one machine,
[`scripts/dev-pki.sh`](../../scripts/dev-pki.sh) makes a development set with it, and a
`server.toml` that uses it; the [quick start](README.md#quick-start-a-closed-loop-on-one-machine)
walks through it.

There are **two listeners, split by audience**: the one
the fleet talks to, and the one you talk to. Both serve TLS 1.3 and nothing older, with the same
certificate. A Server opens both. Of several instances on one database, each may open one of them
alone ([Planes on instances of their own](#planes-on-instances-of-their-own)).

**The Agent plane** — `listen`, `127.0.0.1:4320` by default. Serving the fleet is one deliberate
line, `listen = "0.0.0.0:4320"`.

| Path | What it is |
|---|---|
| `/v1/opamp` | The OpAMP endpoint. `GET` upgrades to WebSocket, `POST` is the plain-HTTP exchange — the same path serves both. |
| `/api/v1/packages/{agent_type}/{version}/file` | An artifact's bytes: the one `/api/v1` route that belongs to the Agents, because the `download_url` in a package offer is a path the Client resolves against *its own* endpoint. It sits outside the Operator plane's `[rest.auth]` and behind the same TLS handshake as `/v1/opamp`, so a downloading Client presents its client certificate. A certificate from the client CA is required; a bootstrap certificate is answered `401`. A host is served only the artifact offered to one of its own Agents, and every other request is answered `404` ([A host fetches only what its Agents are offered](#a-host-fetches-only-what-its-agents-are-offered)). |

The Agent plane asks every peer for a client certificate in the TLS handshake. A peer without one
fails the handshake and reaches no route (see
[Mutual TLS](#mutual-tls-proving-who-is-on-the-connection)).

**The Operator plane** — `[rest] listen`, `127.0.0.1:4321` by default:

| Path | What it is |
|---|---|
| `/api/v1/…` | The REST API. |
| `/api/v1/openapi.json` | The OpenAPI document — the contract to generate a client from. It describes this plane, so the artifact download above is not in it. |
| `/api/v1/docs` | Interactive API documentation (Redoc, vendored and served from this origin, so it works offline). |
| `/` | The bundled UI: one embedded page, no frontend toolchain. It is deliberately rudimentary — the API is the product. |
| `/ui.css` | The bundled UI's stylesheet, embedded beside the page: one quiet look, in light or dark as the operator or the system chooses. |

The Agent plane has no credential; the Operator plane has one of its own,
[`[rest.auth]`](#the-operator-plane-restauth). This port carries the authority to reconfigure and
re-package the whole fleet, so its default address is the **loopback**. There `[rest.auth]` is
optional, and the address is what protects the plane. Reach it from another host through an SSH
tunnel (`ssh -L 4321:127.0.0.1:4321 <server-host>`), or publish it deliberately with
`[rest] listen = "0.0.0.0:4321"`. Off the loopback `[rest.auth]` is required, and a Server without
it is refused at startup with a message naming both keys.

Each plane holds a bounded number of connections: `max_connections` for the Agent plane and
`[rest] max_connections` for the Operator plane. A connection past the cap is closed on accept,
before the TLS handshake, and the connections already held keep working. See
[Bounds on every listener](#bounds-on-every-listener).

### In a container

The Server ships as two images, one for each program, and nowhere else:

| Image | For a Server whose state is | Entrypoint | SBOM, a release asset |
|---|---|---|---|
| `ghcr.io/mbrigl/opamp-fleet-server` | in files under `data_dir` | `/usr/local/bin/server` | `server_<version>_linux_<arch>.cdx.json` |
| `ghcr.io/mbrigl/opamp-fleet-server-ha` | in PostgreSQL, in S3, or in both; it runs on files too | `/usr/local/bin/server-ha` | `server-ha_<version>_linux_<arch>.cdx.json` |

The two differ in the program alone, and what follows holds for both. Each is built for
`linux/amd64` and `linux/arm64`, tagged with each release's exact version and with nothing else —
there is no `latest`. Deploy it **by its digest**, which the release notes name, not by its tag: the
attestation names the digest, and a tag is only a name for it. Verify the digest before you deploy
it:

```console
$ gh attestation verify oci://ghcr.io/mbrigl/opamp-fleet-server@sha256:<digest> \
    --repo mbrigl/opamp-fleet \
    --signer-workflow mbrigl/opamp-fleet/.github/workflows/release.yml
```

The image holds the binary the release built and checked for its version, on
`gcr.io/distroless/cc-debian13:nonroot` pinned by digest: glibc, CA certificates and time zone
data, and no shell and no package manager. Its SBOM is the one for the image's architecture; the
base's own packages are not in it and are named by the `org.opencontainers.image.base.digest`
annotation.

| Property | Value |
|---|---|
| Entrypoint | the program, as above; arguments after the image name are the Server's, such as `--config` |
| User | UID and GID `65532`, numeric; no capability is needed, both ports are above 1024 |
| Data directory | none is set; `/var/lib/opamp-fleet` is a volume owned by `65532`, for a Server that keeps state on its disk to be given as `data_dir` |
| Working directory | `/`, which `65532` cannot write, so the `server.toml` read without `--config` is never one on the volume |
| Ports | `4320` (Agent plane) and `4321` (Operator plane) |
| Environment it sets | `FLEET_SERVER__LISTEN=0.0.0.0:4320`, `FLEET_SERVER__REST__LISTEN=0.0.0.0:4321`, and nothing else |
| Configuration, certificates, keys, secrets | none; you mount them as files |

Because both planes listen off the loopback inside the container, the Server requires `[tls]` and
`[rest.auth]` there, also in an instance that opens one plane alone: every instance checks the
whole configuration. The image carries neither, so started with nothing mounted it names the
missing key and stops — it never serves in the clear or without authentication. Mount the
certificates, the keys and every password or credential file read-only, and name their paths in the
configuration. The image works with a read-only root filesystem; the Server
writes under its data directory alone.

A Server on PostgreSQL and S3, which is `server-ha`, keeps nothing on its disk: give it no
`data_dir` and no volume, and any instance can take another's place. A Server that keeps state on
its disk — on the filesystem record store, or with the filesystem blob store — needs
`data_dir = "/var/lib/opamp-fleet"`, in `server.toml` or as `FLEET_SERVER__DATA_DIR`, and the volume
there. Given none, it falls back to `fleet-data` under `/`, which `65532` cannot write, and stops
naming `data_dir`; it never writes outside the volume.

```console
$ docker run -d --name opamp-fleet-server --read-only --stop-timeout 30 \
    -p 4320:4320 -p 4321:4321 \
    -e FLEET_SERVER__DATA_DIR=/var/lib/opamp-fleet \
    -v opamp-fleet-data:/var/lib/opamp-fleet \
    -v /etc/opamp-fleet:/etc/opamp-fleet:ro \
    ghcr.io/mbrigl/opamp-fleet-server@sha256:<digest> \
    --config /etc/opamp-fleet/server.toml
```

`--stop-timeout 30` gives a stop more than `drain_secs` (20 seconds by default) and the 2 seconds
after it. Docker's own default of 10 seconds ends the Server with `SIGKILL` before it has written
the fleet's records; an orchestrator's grace period needs the same room.

A bind mount for the data directory must be writable by UID `65532`. There is no `HEALTHCHECK` — the
image has no shell to run one and the Server has no health endpoint — so probe a TCP connection to
`4320`, the Agent plane, for liveness and readiness. An instance that opens the Operator plane alone
has nothing listening there: probe `4321` on it ([Planes on instances of their
own](#planes-on-instances-of-their-own)). The `debug` variant of the base, which has a shell, is for
inspecting a problem locally; it is not published.

To build the image yourself from a checkout, on a system whose glibc is no newer than Debian 13's,
copy the binary under the name the Containerfile expects. The `post-quantum` feature, which the
released image has, lets the Server check ML-DSA-65 signatures and offer the post-quantum TLS key
exchange ([TLS](#tls)); without it the build carries no ML-DSA and no ML-KEM code:

```console
$ cargo build --release -p fleet-server --bin server --features post-quantum
$ mkdir -p image && cp target/release/server image/server-linux-amd64
$ docker buildx build --platform linux/amd64 --load -t opamp-fleet-server:dev \
    --target server -f packaging/container/Containerfile image
```

For `server-ha`, build `-p fleet-server-ha --bin server-ha`, copy `target/release/server-ha` to
`image/server-ha-linux-amd64`, and name `--target server-ha`.

## Configuration reference

The full annotated example is [`config/server.toml`](../../config/server.toml). Every key is shown
below with its default. `[tls]` with its `client_ca_file` is required; every other key is
optional. An unknown key fails startup rather than being ignored.

### Configuration from the environment

Every key can also be set by an environment variable, which is how a container is configured
without a file. The configuration is built from the defaults, then the file, then the variables,
each later one winning per key. A variable is `FLEET_SERVER__` followed by the key's path, its
segments joined by `__` and upper-cased:

```console
FLEET_SERVER__DATA_DIR=/var/lib/opamp-fleet
FLEET_SERVER__TLS__CERT_FILE=/run/secrets/server.pem
FLEET_SERVER__REST__LISTEN=0.0.0.0:4321
FLEET_SERVER__CONNECTION_OFFER__HEARTBEAT_INTERVAL_SECS=30
FLEET_SERVER__REST__AUTH__BASIC_USERS_FILE=/run/secrets/basic-users.toml
```

- **A value is a TOML value.** `30` is an integer, `true` a boolean, `["a", "b"]` an array, and
  `{ … }` an inline table that sets the whole table. A value that is not TOML is the string it is,
  so a path needs no quotes; a string that looks like another type is quoted: `"1234"`.
- **A variable is checked as strictly as a key.** One that names no key, has an empty segment
  (`FLEET_SERVER__REST____TLS`), or holds a value of the wrong type fails startup, naming the
  variable. So does any `FLEET_SERVER__…` variable in the environment of a process that starts the
  Server.
- **The environment carries paths to secrets, never secrets.** Every secret is a file named by a
  `*_file` key. The two tables keyed by names you choose, `[rest.auth.basic_users]` and
  `[telemetry_offer.headers]`, are reached from the environment only through `basic_users_file` and
  `headers_file`; a variable that sets either table fails startup, naming the file key.
- **The log says which keys the environment set.** At startup the Server logs, at `info`, the
  name of every key a variable set, and never its value. A key set in both places takes the
  variable's value.

`FLEET_SERVER_CONFIG`, with one underscore, names the file and sets no key. No other variable
configures the Server.

### Top level

| Key | Default | Meaning |
|---|---|---|
| `listen` | `"127.0.0.1:4320"` | The **Agent plane**, as `address:port`: the OpAMP endpoint and the package downloads. `4320` is the protocol's default port. Serve the fleet with `"0.0.0.0:4320"`. |
| `max_connections` | `10000` | The connections the Agent plane holds at once. A connection past it is closed on accept. Raise it together with the process's file-descriptor limit for a larger fleet. `0` is refused at startup. |
| `max_new_connections_per_sec` | `200` | The new Agent-plane connections taken a second, each a full TLS handshake and admission. A connection past it completes its handshake and is answered `503` with a `Retry-After` of 1 to 30 seconds, then closed. `0` is refused at startup. |
| `planes` | `["agent", "operator"]` | The planes this instance opens: `"agent"`, `"operator"`, or both. An empty array, an unknown name or a name given twice is refused at startup. One plane alone is for an instance of several on one database, and only an instance that may share its database opens one alone: on the filesystem store, with `[blobs] store = "fs"`, or with a CA key in a file, a `planes` without both is refused at startup, naming that key. Set it only once every instance of the fleet runs a release that knows it; see [Planes on instances of their own](#planes-on-instances-of-their-own). |
| `drain_secs` | `20` | How long a stop spreads the closing of the WebSocket sessions over, from `0` to `300`; `0` closes them all at once. What is still open 2 seconds after it is cut. An orchestrator's stop timeout must be longer, or the fleet's records are not written. |
| `data_dir` | `"fleet-data"` | Where the Server keeps **all** of its state, one directory per domain: see [Where the Server keeps its state](#where-the-server-keeps-its-state). Created owner-only when missing. `config_dir` and `packages_dir` are gone: a file naming either fails startup with a message that names the command `migrate` ([Upgrading to one data directory](#upgrading-to-one-data-directory)). |
| `max_message_size_bytes` | `67108864` (64 MiB) | The largest OpAMP message accepted or sent, in either direction and on either transport. The protocol requires a limit and recommends this value; a fleet of status reports needs far less. An oversized HTTP request is answered `413`, an oversized WebSocket message closes the connection with `1009`. After a close frame of its own the Server reads on until the peer closes, for at most one second. A request or message that has begun and delivers less than 64 KiB in a minute is answered `408`, or closes its connection with `1008`. The same floor holds what the Server writes: a peer with bytes waiting must take 64 KiB of them in each minute of waiting. Time in which nothing waits does not count. Below that its connection ends, without a close frame. The Server logs a warning naming the peer and records the cut in [the audit record](#the-audit-record) as `write.stalled`. |
| `max_package_size_bytes` | `1073741824` (1 GiB) | The largest artifact the package-upload route accepts. A package is a program, not a message — an `otelcol-contrib` binary is a few hundred megabytes — so this bound is far larger, and it applies to that one route. The upload has no deadline, but like every request body it must deliver 64 KiB in each minute once it has begun, or it is answered `408`. With `[blobs] store = "s3"` it is at most `5368709120` (5 GiB), what one copy in the bucket moves, which places every upload; past it, startup fails naming the key. |
| `max_total_package_bytes` | `17179869184` (16 GiB) | The total size of all stored artifacts before a new upload is refused `507`. Where `max_package_size_bytes` bounds one artifact, this bounds the whole store, so no caller fills the disk by uploading many artifacts under distinct names. Identical bytes are stored once and counted once. `0` is refused at startup. |
| `max_agents` | `100000` | The most Agent records the fleet holds at once. A report bearing a **new** `instance_uid` past this ceiling is answered `Unavailable` rather than admitted, so an admitted peer minting fresh self-asserted UIDs cannot exhaust memory and disk; Agents already known keep reporting. With PostgreSQL it bounds the records in the database, counted as each is created, so it holds for all instances together; set it alike on each. The defence against an anonymous flood is [admission](#authentication) by client certificate; this is the backstop behind it. `0` is refused at startup. |
| `stale_after_secs` | `90` | How long an Agent that declares `ReportsHeartbeat` may be silent before the fleet view marks it **stale**. Ignored when `[connection_offer]` names a heartbeat interval — then the budget is three of those. With PostgreSQL the budget adds `[database] presence_interval_secs`. Only heartbeating Agents can go stale: one that promised no periodic report is never late. |

### `[rest]`

The Operator plane's listener. Absent means the default.

```toml
[rest]
listen = "127.0.0.1:4321"   # "0.0.0.0:4321" publishes the plane, and then needs [rest.auth]
max_connections = 256
```

| Key | Default | Meaning |
|---|---|---|
| `listen` | `"127.0.0.1:4321"` | Where the REST API, the API docs, and the UI are served, over the TLS of `[rest.tls]`, or of `[tls]` without it. It must differ from `listen` above — two equal addresses are refused at startup by name, rather than surfacing later as *address already in use*. An address other than `127.0.0.1` or `::1` requires `[rest.auth]`. |
| `max_connections` | `256` | The connections the Operator plane holds at once. `0` is refused at startup. |

#### `[rest.auth]`

Basic authentication over that whole plane — see
[Authentication](#the-operator-plane-restauth). Optional on a loopback `listen`, required on any
other.

```toml
[rest.auth.basic_users]
fleet-admin = "$argon2id$v=19$m=19456,t=2,p=1$…"
```

| Key | Default | Meaning |
|---|---|---|
| `basic_users` | *(empty)* | Accepted Basic credentials, `user = "<Argon2id hash>"` — see [Credentials are kept as hashes](#credentials-are-kept-as-hashes). A section without one, or an entry that is not such a hash, fails startup. |
| `basic_users_file` | *(none)* | A TOML file holding the `basic_users` table — its lines are `user = "<Argon2id hash>"`, with no section header. Make it readable by the Server's account alone. Never beside `basic_users`: both fail startup, naming both. The one way the environment names the users ([Configuration from the environment](#configuration-from-the-environment)). |

#### `[rest.tls]`

Optional. The certificate and key that plane serves in place of `[tls]`'s, typically from your
organization's PKI so that its browsers trust the UI as they are — see
[The UI's own certificate](setup.md#the-uis-own-certificate). The Agent plane keeps `[tls]`'s.

```toml
[rest.tls]
cert_file = "ui.pem"
key_file = "ui-key.pem"
```

| Key | Default | Meaning |
|---|---|---|
| `cert_file` | — | Required. PEM chain, the leaf first and any intermediates after it. |
| `key_file` | — | Required. PEM private key of the leaf. A key that does not match the certificate refuses the start, naming both files. |

Nothing else belongs in the section — a `client_ca_file` is refused, since this plane asks for no
client certificate. A new pair takes effect when the Server restarts; `server pki status` lists
it, and the running Server warns before it ends.

### `[packages]`

Optional. The operator's public package-signing keys, against which the Server checks every
entry's signatures — as feedback, never as a gate.

```toml
[packages]
verification_key = "<hex-encoded Ed25519 public key>"
verification_key_ml_dsa = "<hex-encoded ML-DSA-65 public key>"
```

| Key | Default | Meaning |
|---|---|---|
| `verification_key` | unset | The hex-encoded Ed25519 public key — the same value as the Clients' `[packages] verification_key`, as `opamp-fleetctl package keygen` prints it. With it, each entry's signature is checked when it is written and when the store is loaded, and each floor's when it is written and when it is listed, and reported `valid` or `invalid`; without it, `unchecked`. An `invalid` signature is stored and offered all the same: each Client's own check decides what is installed. A key that is not hex, or not 32 bytes, fails startup naming it. |
| `verification_key_ml_dsa` | unset | The hex-encoded ML-DSA-65 public key — the same value as the Clients' `[packages] verification_key_ml_dsa`, as `opamp-fleetctl package keygen --ml-dsa` prints it. With it, each entry's and each floor's ML-DSA-65 signature is checked as `verification_key` checks the Ed25519 one, and reported `valid` or `invalid` in `signature_ml_dsa_state`; without it, `unchecked`, and `missing` where there is no such signature. An entry's is checked when it is written and when the store is loaded, a floor's when it is written and when it is listed. An `invalid` one is stored and offered all the same; the log warns when one is written, and for an entry when the store is loaded too. The audit entry of a floor written with an ML-DSA-65 signature names its state. A key that is not hex, or not 1 952 bytes, fails startup naming it. The key needs a Server built with the `post-quantum` feature, as the released image is; built without it, the key fails startup naming the feature, and every ML-DSA-65 signature is still stored, offered and served, reported `unchecked`. |

### `[blobs]`

Optional. Where the artifacts' bytes are kept: one file per
artifact under `data_dir/blobs/`, the default, or one object per artifact in a bucket of an
S3-compatible object store, which the program `server-ha` has ([Running it](#running-it)). Both are
supported in production; the bytes pass through the Server in
both directions, and no Agent ever reaches the store.

```toml
[blobs]
store = "s3"

[blobs.s3]
endpoint = "https://s3.example.org"
bucket = "fleet-artifacts"
region = "eu-central-1"
prefix = "fleet/"
access_key_id = "<key id>"
secret_access_key_file = "/run/secrets/s3-secret-access-key"
```

| Key | Default | Meaning |
|---|---|---|
| `store` | `"fs"` | `"fs"` or `"s3"`, which the program `server-ha` alone takes. Any other value fails startup naming the key; so do `"s3"` without a `[blobs.s3]` section and a `[blobs.s3]` section beside `"fs"`. |
| `s3.endpoint` | — | Required with `"s3"`. The store's URL, `https://`. `http://` is accepted to `127.0.0.1` or `::1` alone; any other fails startup naming the key. |
| `s3.bucket` | — | Required with `"s3"`. The bucket. The Server does not create it: one that does not exist or cannot be listed fails startup, naming it and the error. |
| `s3.region` | — | Required with `"s3"`. The region the requests are signed for; a store without regions takes any, such as `us-east-1`. |
| `s3.prefix` | empty | Where in the bucket the Server's keys live: empty, or ending in `/`. Artifacts are kept at `<prefix>blobs/<sha256>`, an upload in progress at `<prefix>staging/<lease>/<random>`. Letters, digits, space and `- _ . / ! ' ( ) & $ @ = ; : + ,` only: any other character, which the S3 client would percent-encode, fails startup naming the key. |
| `s3.ca_file` | unset | One PEM root for a store whose certificate no public root signs. |
| `s3.access_key_id` | unset | The key ID of a static key pair. Set together with `secret_access_key_file` or not at all; one without the other fails startup naming both. |
| `s3.secret_access_key_file` | unset | The file holding that key pair's secret, readable by the Server's account and at most its group (`0600`, or `0640`/`0440` as an orchestrator mounts a secret for a group); one others can read, or its group can write, fails startup naming the key. The secret is never written into `server.toml`. |

Without a key pair the Server uses its platform's workload identity, in this order: a web identity
token (`AWS_WEB_IDENTITY_TOKEN_FILE` with `AWS_ROLE_ARN`), the container credentials of ECS or EKS
(`AWS_CONTAINER_CREDENTIALS_RELATIVE_URI`, or `AWS_CONTAINER_CREDENTIALS_FULL_URI` with
`AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE`), and the instance metadata service. Those are the only
`AWS_*` variables it reads: endpoint, bucket, region, prefix and every TLS or HTTP option come
from its configuration alone, so `AWS_ENDPOINT` or `AWS_ALLOW_HTTP` in its environment change
nothing, and no proxy variable is honoured. The connection is TLS 1.3 on the public roots and
`ca_file`.

Every request to the store is bounded: a connection may take 10 seconds, and a request fails once
the store is silent for 30 seconds — before its answer begins, the upload of one 8 MiB part
included, or between two pieces of a download, which therefore runs as long as bytes keep coming.
A request that failed is tried again at most twice, and not once a minute has passed since the
first attempt. A store that stops answering fails the act that needs it, as a failed write does.

In the bucket, an upload in progress lives under `<prefix>staging/<lease>/`, `<lease>` being the
lease of the instance that writes it, or `fs` on the filesystem record store. Those of a lease that
is no longer live are interrupted uploads. An instance deletes them with every sweep of the
artifacts no entry names: when it starts, and after an entry is replaced or deleted, a Package
deleted, or an upload fails. It deletes them also whenever it takes over a lapsed lease, and never
those of a live one. What a lease released at an orderly shutdown left therefore goes with the next
sweep on any instance; it costs storage only until then. On the filesystem record store, every
staging object goes at startup. Any other key under `<prefix>` that is not `blobs/<sha256>` fails
startup naming it.

At startup the Server lists the bucket for each artifact's size and downloads nothing: unlike the
filesystem store, it does not hash the artifacts again. An object altered in the bucket is served,
and the Client's own hash and signature checks refuse it. The bucket, its credentials, policies,
retention and backups are the operator's.

On PostgreSQL every sweep and cleanup of the artifacts takes an advisory lock, so one instance
deletes at a time. It decides from the entries the database stores, so it keeps an artifact that an
entry written through another instance names. An upload takes the same lock shared in the
transaction that writes its entry, and checks there that its artifact is stored, so no sweep runs
between the check and the commit; an upload whose artifact a sweep deleted first is refused: upload
it again. A `DELETE` of a Package or of one of its entries answers only once its sweep is done,
which waits up to 60 seconds for the lock while another instance sweeps. A sweep marks in the
database, on the session that holds its lock, each artifact it is about to delete, and renews each
mark there right before its deletion; an upload of a marked artifact is refused too, until the sweep
is done and has taken its marks away. When a sweep's session ends, as at a database failover, its
lock is gone with it: the sweep deletes nothing more and logs it, and what it would have deleted
stays until a later sweep. Marks a sweep could not take away, as while the database did not answer,
its instance tries again every `lease_renew_secs`. The marks of an instance whose lease is no longer
live, or of a start that took none yet, go with the next sweep on any instance once they were last
renewed more than 130 seconds before: the 15 seconds a renewal may take to answer, the 100 seconds
the one call to the bucket after it may take, and 15 seconds to spare. Two cases are not covered,
and in each the next start fails naming an entry whose artifact a sweep deleted, which is then
uploaded again. A sweep deletes nothing more once more than 15 seconds have passed since it renewed
the mark of the artifact it deletes next, a suspend of its host included; but an instance suspended
for longer than 130 seconds while a call to the bucket is in flight may still delete an artifact
whose mark another instance took away meanwhile, since that call goes on once the host runs. A
failover to a replica the marks had not reached, with asynchronous replication, leaves the new
primary without them: across a failover the marks hold only with synchronous replication. An
upload waits for the lock up to 5 seconds, a sweep up to 60. Each sweep in progress holds the lock
on a database session of its own, beside the pool's `pool_size`, which the database's
`max_connections` must allow for. The lock
is taken on PostgreSQL with the filesystem blob store too, where the instance is alone and it
decides nothing. A start whose sweep cannot have the lock fails, naming the lock; a sweep after an
act logs it, and what it would have deleted stays until the next start.

An instance that stops while an upload streams leaves the parts of an unfinished multipart upload,
which are not objects: the Server neither lists nor deletes them. Expire them with a lifecycle rule
on the bucket that aborts incomplete multipart uploads under `<prefix>staging/`, for example after a
day:

```json
{
  "Rules": [
    {
      "ID": "abort-incomplete-multipart-uploads",
      "Status": "Enabled",
      "Filter": { "Prefix": "<prefix>staging/" },
      "AbortIncompleteMultipartUpload": { "DaysAfterInitiation": 1 }
    }
  ]
}
```

```sh
aws s3api put-bucket-lifecycle-configuration --bucket <bucket> \
    --lifecycle-configuration file://lifecycle.json
```

**Switching to `"s3"`** copies what is missing: at the first start with `"s3"`, every artifact a
Package entry names that the bucket lacks is read from `data_dir/blobs/`, hashed — a file whose
content does not match its name fails the start, naming it — uploaded and logged. The files are left
where they are, and the Server does not write to `data_dir/blobs/` again; removing them once the
bucket holds every artifact is yours. A large `data_dir/blobs/` makes that first start as long as
its upload. Nothing is copied back: switching from `"s3"` to `"fs"`, an entry whose artifact
`data_dir/blobs/` lacks fails the start, naming the entry.

That copy at startup is the filesystem record store's. A Server on PostgreSQL and S3 has no
`data_dir`, so a Server already on PostgreSQL with the filesystem blob store moves its artifacts
once, with every instance stopped:

1. Start this release once on the old `server.toml`, the one that names `data_dir`, and stop it.
   That start brings the schema up to this release, which `blobs-to-s3` needs, and links the
   audit files under `data_dir/audit/` as the archive of the record
   ([The audit record on PostgreSQL](#the-audit-record-on-postgresql)); a start without
   `data_dir` would never link them.
2. Change `server.toml` to how the Server will start: `[blobs] store = "s3"` with its `[blobs.s3]`
   section, and no `data_dir`.
3. Upload the artifacts from the old directory:

   ```sh
   server-ha blobs-to-s3 --data-dir /var/lib/opamp-fleet/fleet-data \
       --config /etc/opamp-fleet/server.toml
   ```

   It refuses while any instance holds a live lease, and holds the bucket's sweep lock for its whole
   run: an instance started meanwhile fails its start, naming the lock. It uploads every artifact a
   Package entry
   names that the bucket lacks, hashed as above, then checks that the bucket holds the artifact of
   every entry, and fails naming an entry whose artifact it does not hold. It only reads the
   directory, and a second run uploads nothing again.
4. Start the Server. The old directory is no longer read; removing it is yours.

### `[database]`

Optional. Where the Server keeps its records: one file per record under `data_dir`, the default, or
one PostgreSQL database, which the program `server-ha` has ([Running it](#running-it)). Both are
supported in production. On files the Server loads every record
at startup and answers from memory. On PostgreSQL it loads no Agent at startup: it keeps in memory
the Agents connected to it, each read at its first report, and reads the fleet the API lists from
the database. Either way the store is the durable copy, written before an act is answered. On
PostgreSQL one write does not wait for the database's disk: the record of an Agent first heard of.
A crash of the database may lose the records created last, and each such Agent's next report
creates its record again; nothing the Server wrote after one, its take, its binding or an audit
entry, outlives it, since each of those waits for the disk. Several instances may share one
database: see [Several instances](#several-instances).

```toml
[database]
store = "postgres"

[database.postgres]
host = "db.example.org"
port = 5432
dbname = "fleet"
user = "fleet"
password_file = "/run/secrets/fleet-db-password"
```

| Key | Default | Meaning |
|---|---|---|
| `store` | `"fs"` | `"fs"` or `"postgres"`, which the program `server-ha` alone takes. Any other value fails startup naming the key; so do `"postgres"` without a `[database.postgres]` section and a `[database.postgres]` section beside `"fs"`. |
| `lease_renew_secs` | `10` | With `"postgres"` alone: how often an instance renews its lease, from 1 to 3600. Set with `"fs"`, it fails startup naming it. |
| `lease_secs` | `30` | With `"postgres"` alone: how long after its last renewal a lease lapses, at least three renewals and at most 3600. Set with `"fs"`, it fails startup naming it. |
| `presence_interval_secs` | `30` | With `"postgres"` alone: how often an instance writes, in one batch, where each Agent it carries is connected and when it was last heard from, from 10 to 60. The report that connects an Agent to an instance writes it at once, so no other instance forgets an Agent that has just connected. A heartbeat reaches the database at most once per interval and Agent, so the staleness budget grows by this interval. A batch written later than this interval after it was due is logged as a warning with `late_ms`: the database is not keeping up with the fleet's presence. Set with `"fs"`, it fails startup naming it. |
| `pool_size` | `16` | With `"postgres"` alone: the connections an instance's pool holds at most, from 2 to 256. At most half of them create the records of new Agents at once, so the other half serves every other call while creations wait for one another. The database's `max_connections` must allow `pool_size` for each instance, plus one session for each sweep in progress, one for a prune of the audit record in progress, one that listens for notifications, and, with `[audit] key_label`, one that holds the lock of the instance that signs the audit record's checkpoints. Set with `"fs"`, it fails startup naming it. |
| `postgres.host` | — | Required with `"postgres"`. The database's host name or IP address — what its certificate must name. |
| `postgres.port` | `5432` | Its port. |
| `postgres.dbname` | — | Required with `"postgres"`. The database. The Server does not create it. |
| `postgres.user` | — | Required with `"postgres"`. The role the Server signs in as. The Server does not create it. |
| `postgres.password_file` | — | Required with `"postgres"`. The file holding the role's password, readable by the Server's account and at most its group (`0600`, or `0640`/`0440` as an orchestrator mounts a secret for a group); one others can read, or its group can write, fails startup naming it. The password is never written into `server.toml`. |
| `postgres.ca_file` | unset | A PEM file of the roots the database's certificate is verified against, for a database no public root signs. Without it, the public roots. |
| `postgres.tls` | `true` | `false` connects without TLS, which is accepted when `host` is `127.0.0.1` or `::1` alone; any other host fails startup naming both keys. |

A missing key fails startup naming it. The connection is TLS 1.3, the database's certificate
verified and its host name checked — what libpq calls `verify-full`. Every setting comes from the
configuration alone: `PGHOST`, `PGSSLMODE` and the other `PG*` variables in the Server's environment
change nothing. A database that cannot be reached at startup stops the start, naming the host and
the database; one lost while the Server runs fails the acts that need it, as a failed write does.
Every call is bounded: it fails when no pooled connection is free within 5 seconds (a new Agent's
record waits up to 15 seconds for one, so a connecting fleet does not send it away), when the
database does not answer it within 15 seconds (a rollout gets 20 ms more per record it writes), and
the database itself ends a statement after 10 seconds, a wait for a lock after 5 and a transaction
left open by a client that went away after 60. TCP keepalives notice a database host that is gone
within about half a minute.

The role needs the right to create tables and functions in its default schema: at every start the
Server applies the migrations of its schema the database has not yet seen, in one transaction, and
records them in the table `fleet_schema`. A migration only adds, and each names the oldest Server
that understands the schema it leaves. A database whose schema needs a newer Server stops the start,
naming both versions, and is left unchanged. A Server of 0.7.1 is refused that way once this release
has started on its database: back the database up before the upgrade, since going back to 0.7.1
afterwards means restoring it. The Server creates tables and indexes, and the trigger, with its
function, that keeps the count of the Agents' records `max_agents` is decided by, and nothing else:
the database, the role, its rights and extensions, replication and backups are the operator's.

Every Server on PostgreSQL is an instance: before it opens a listener it takes a lease in the
database under an instance id of its own, renews it every `lease_renew_secs`, and keeps its
listeners open only while it can prove it. One that cannot renew before its lease lapses ends every
session, closes the listeners it opens, and takes a new lease under a new instance id once the
database answers again.

An instance measures its lease on a clock that counts the time its host was suspended
(`CLOCK_BOOTTIME`). Once it runs again after a suspend longer than its lease, it serves nothing: it
answers `503` to a request on a plane it opens and to a message of an Agent, within 100 milliseconds
it ends every session and closes the listeners it opens, and it opens them again under a new lease
and a new instance id, as after losing the database. A virtual machine that its hypervisor pauses
without the guest's clocks counting the pause is not covered: such an instance serves on until its
next renewal, at most `lease_renew_secs` later, finds its lease lapsed.

A lease's expiry is the database's own time. A step forward of the database's clock past what is
left of a lease lapses it: its instance can no longer renew it, so it ends every session, closes the
listeners it opens and takes a new lease under a new instance id, as after losing the database, and
another instance may take the lapsed lease over and close its audit chain. A step longer than
`lease_secs` does this to every instance at once, so the database's clock is to be slewed, not
stepped, while the Servers run.

Each line an instance logs begins with `instance_id=<id>`, so the logs of several instances say
which one acted. The instance makes its id as soon as its configuration names PostgreSQL, before
it opens the database, and takes its first lease under it; between a lost lease and the next, the
lines name the lost one. Only the lines logged before the configuration is read name none, since
the store is not known yet. The take, the failed renewal, the loss and the release of a lease name
the instance id as a field of their own, `instance_id`, and so does a takeover, beside
`taken_over`, the instance id of each lease that had lapsed or whose instance is gone. A new lease
after a lost one names the lost id as `lost`, and if its take removed the instance's own lapsed
lease, names that as `lapsed` rather than as a takeover. On the filesystem store the log names no
instance.

An instance whose blobs are files (`[blobs] store = "fs"`) or whose CA key is a file (`[client_ca]
key_file`, `[enrolment] bootstrap_ca_key_file`) must be alone on its database schema: it holds a
lock on the schema it works in — its role's default — while it runs, and a second instance started
against the same database and schema stops, naming the key that makes it alone. The lock lives on
a connection of its own; when that connection ends while the Server runs — the database
restarted, the session was ended, the host is gone — the lock is gone with it, and the Server logs
an error naming the database, ends every session, refuses every write from then on, and exits.
Restart it once the database answers. With the blobs in S3 and no CA key in a file, any number of
instances share one database.

With `"postgres"` and the filesystem blob store, `data_dir` holds the artifacts (`blobs/`), the file
of [its lock](#one-server-per-data-directory) (`server.lock`), and an `audit/` a Server wrote there
before as the archive, and nothing else; the audit record is in the database. With `"postgres"` and
[`[blobs] store = "s3"`](#blobs) the Server keeps nothing on its disk: it creates no data directory,
and a `data_dir` in the file or the environment stops the start, naming the key. A record of the
filesystem store found there — `agents/`, `configurations/`, `revocations.json` and the rest — stops
the start, naming it and `server-ha migrate-to-postgres`. A backup takes the database and `data_dir`
together.

### `[tls]`

Required. The Agent plane serves HTTPS and WSS in TLS 1.3 with this certificate and key, and so
does the Operator plane unless [`[rest.tls]`](#resttls) names its own. A
Server without the section is refused at startup with a message naming it. `client_ca_file` is
required too. It belongs to the Agent plane alone, which asks every peer for a client certificate
in the handshake (see [Mutual TLS](#mutual-tls-proving-who-is-on-the-connection)).

```toml
[tls]
cert_file = "cert.pem"
key_file = "key.pem"
client_ca_file = "client-ca.pem"   # the CA every Agent's certificate chains to
# cert_file_ml_dsa = "server-ml-dsa.pem"
# key_file_ml_dsa = "server-ml-dsa-key.pem"
```

`cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the Agent plane's ML-DSA-65 chain
and key. The Agent plane presents it to a Client whose trust file holds the ML-DSA server CA. It
presents the classical chain to every other peer, foreign agents included. The Operator plane never
serves it. Only a build with the `post-quantum` feature takes the pair, as the release artifacts
are built. The Server refuses to start, naming the keys:

- in a build without the feature, naming the feature;
- when the key is not ML-DSA-65, or not the certificate's;
- while `client_ca_file` holds no ML-DSA CA;
- while `[client_ca]` names no ML-DSA pair: a Server that serves the ML-DSA chain also signs ML-DSA
  requests.

`client_ca_file` holds every client CA the handshake trusts, the ML-DSA one included. An ML-DSA
CA there that shares its subject with a classical CA there stops the start, naming the file. Two
classical CAs of one subject, as a move to new CA keys holds, start.

### `[telemetry_offer]`

Optional. Where Agents send their own telemetry — see
[The fleet's own telemetry](#the-fleets-own-telemetry). At least one endpoint is required if the
section is present.

```toml
[telemetry_offer]
metrics_endpoint = "https://collector.example:4318/v1/metrics"
[telemetry_offer.headers]
Authorization = "Bearer a-telemetry-token"
```

The headers can instead come from a file, `headers_file = "/run/secrets/telemetry-headers.toml"`,
holding the lines of the `headers` table with no section header. Never beside `headers`: both fail
startup, naming both. It is the one way the environment names the headers.

### `[client_ca]`

Optional. Present makes the Server a local CA that signs Agent certificate requests — see
[Issuing certificates](#issuing-certificates-the-csr-flow).

```toml
[client_ca]
cert_file = "client-ca.pem"
key_file = "client-ca-key.pem"     # or: key_label = "client-ca", a key on the [pkcs11] token
validity_days = 30
```

The CA's key is named by exactly one of `key_file`, PKCS#8 PEM, and `key_label`, the label of a
private key on the [`[pkcs11]`](#pkcs11) token. Both or neither stop the Server at startup, naming
the two.

`validity_days` is the life of every client certificate the Server issues, 30 by default. It runs
from 1 to 90, so a copied key opens nothing after 90 days at the most. A value above 90 stops the
Server at startup, naming `[client_ca] validity_days` and the bound; so does 0.

`cert_file_ml_dsa` and `key_file_ml_dsa`, both or neither, are the ML-DSA-65 client CA. Its key is
a PKCS#8 PEM file in the `seed` form, never a label on the token. `validity_days` holds for both
CAs. Only a build with the `post-quantum` feature takes the pair. The Server refuses to start,
naming the keys, when the key is not ML-DSA-65 or not the certificate's. While the pair is named,
`[tls] client_ca_file` must hold both CAs the Server signs with.

The Server signs a request by its key's kind: an ML-DSA-65 key with the ML-DSA CA, a classical key
with the classical one. It answers `BadRequest`, signing nothing, to a request for an ML-DSA-65
key without an ML-DSA CA, and to one for an ML-DSA-44 or ML-DSA-87 key. A Host moves to ML-DSA
when its Client asks for an ML-DSA-65 key at a renewal of its classical certificate. The Server
signs that move at once only when all of these hold:

- it signed the classical certificate, and its register holds it under the same key;
- the certificate's chain of renewals goes back to an enrolment an operator approved;
- the Host holds no ML-DSA certificate yet.

It answers every other move `BadRequest` for now: one from a certificate an operator provisioned,
from a chain that began outside the register, or a further move of a Host that has moved. An
ML-DSA renewal of an ML-DSA certificate is signed when the register holds that certificate.

Without it, every host holds a certificate an operator provisioned, and such a certificate is
served an uploaded artifact only when it names its host as a URI SAN,
`urn:opamp-fleet:host:<id>`. A certificate that names no host fetches nothing from the download
route. A Server started without `[client_ca]` says so once at startup.

### `[enrolment]`

Optional. Present lets a new host enrol, with a bootstrap certificate from the bootstrap CA, with
an [enrolment token](#enrolment-tokens), or either — see
[Enrolment](#enrolment-a-new-host-approved-by-an-operator). It needs `[client_ca]`, which signs
the approved request, and at least one of `bootstrap_ca_file` and `token_listen`; with neither
the Server does not start.

```toml
[enrolment]
bootstrap_ca_file = "bootstrap-ca.pem"           # optional: hosts enrol by bootstrap certificate
bootstrap_ca_key_file = "bootstrap-ca-key.pem"   # optional: the Server issues bootstrap certificates
max_pending_per_bootstrap = 256                  # optional: requests of one bootstrap certificate
token_listen = "0.0.0.0:4322"                    # optional: the enrolment listener, for tokens
```

A fleet that enrols by token alone names no bootstrap CA:

```toml
[enrolment]
token_listen = "0.0.0.0:4322"
```

`bootstrap_ca_file` is the bootstrap CA's certificate. Only with it does the Agent plane trust
bootstrap certificates; without it the Agent plane trusts the client CA alone, a certificate the
client CA did not issue directly is refused, and issuing a bootstrap certificate answers `409`
naming `bootstrap_ca_file`. Members whose certificates come from an intermediate below the client
CA need that intermediate in `[tls] client_ca_file`.

`bootstrap_ca_key_file` is the CA's key, PKCS#8 PEM; `bootstrap_ca_key_label` names it on the
[`[pkcs11]`](#pkcs11) token instead, and the two are never set together. With either the Server
issues bootstrap certificates on request
([Bootstrap certificates](#bootstrap-certificates-issued-by-the-server)); without both, hosts enrol
with bootstrap certificates made elsewhere from the same CA. A key that is not the CA's, or that is
the client CA's, is refused at startup, and so is either key setting without `bootstrap_ca_file`.

`max_pending_per_bootstrap` is the most requests of one bootstrap certificate, by its issuer and
serial, the pending queue holds at once: 256 by default, a quarter of the queue, from 1 to 1024.
Anything else fails startup naming the key. Raise it when one bootstrap certificate enrols more
than 256 hosts in one window and you would rather not approve them in batches.

`token_listen` opens the **enrolment listener** on that address, where a host asks with an
[enrolment token](#enrolment-tokens) instead of a bootstrap certificate. Without it the Server
issues no token and opens no third port. An address equal to `listen` or `[rest] listen` fails
startup, naming the key. `max_pending_per_bootstrap` bounds the requests of one token too.

### `[pkcs11]`

Optional. Names the PKCS#11 token the CA keys and the audit key may live on — see
[CA keys on a PKCS#11 token](#ca-keys-on-a-pkcs11-token).

```toml
[pkcs11]
module = "/usr/lib/softhsm/libsofthsm2.so"   # the PKCS#11 library the Server loads
token_label = "fleet"
pin_file = "/etc/opamp-fleet/token-pin"      # the user PIN; never in server.toml itself
```

The PIN file may be read by its owner and its group, and written by its owner alone; one that
others may read, or its group may write, stops the Server at startup, naming it. So do a module
that does not load, a token no slot carries, a PIN the token refuses, and a key label the token
does not hold. A `key_label`, `bootstrap_ca_key_label` or `[audit] key_label` without `[pkcs11]`
stops it too. A module, or a directory above it, that its group or others may write is named by
a warning at startup, as is a key that is not sensitive or could leave the token, or whose token
will not say ([CA keys on a PKCS#11 token](#ca-keys-on-a-pkcs11-token)). `[pkcs11]` is the same
whichever store keeps the records.

### `[admission_throttle]`

Optional; absent means the defaults shown. See
[Repeated failures are throttled](#repeated-failures-are-throttled).

```toml
[admission_throttle]
max_failures = 10
window_secs = 60
backoff_secs = 300
```

### `[agent_rate_limit]`

Optional; absent means the defaults shown. See
[How often a member may be heard](#how-often-a-member-may-be-heard).

```toml
[agent_rate_limit]
messages_per_sec = 10
burst = 300
gateway_messages_per_sec = 500
gateway_burst = 10000
```

### `[connection_offer]`

See [Moving the fleet](#moving-the-fleet-connection-settings). Either key or both is valid, but
not an empty section. The `endpoint` is `wss://` or `https://`; a `ws://` or `http://` endpoint
is refused at startup, on the loopback too. The section carries no credential: `bearer_token_file`,
`username`,
`password_file`, `bearer_token` and `password` are each refused at startup by name.

```toml
[connection_offer]
heartbeat_interval_secs = 30
endpoint = "wss://fleet.example:4320/v1/opamp"
```


## Where the Server keeps its state

Everything the Server knows survives a restart under one directory, `data_dir`, in a fixed layout —
or, with [`[database]`](#database) `store = "postgres"`, in the database, with only `blobs/`,
`server.lock`, and an archived `audit/`, left under `data_dir`. With the filesystem store the
layout is:

| Path | One file per | Holds |
|---|---|---|
| `configurations/<name>.json` | Configuration | Its saved revision and every revision still rolled out somewhere |
| `deployments/<name>.json` | Deployment | Its Selector, its Packages and its Configurations |
| `packages/<agent type>@<version>.json` | Package | Its identity and entries, each naming its artifact by SHA-256 and carrying its signature |
| `blobs/<sha256>` | artifact | The bytes, named by their SHA-256 — identical bytes are stored once; unused while [`[blobs]`](#blobs) keeps them in a bucket |
| `agents/<instance_uid>.json` | Agent | What it reported, its assignment, its labels |
| `hosts/<host>.json` | Host | What its certificate says, and which Agents it speaks for |
| `certificates/<issuer>-<serial>.json` | certificate | The register of what the client CA signed |
| `revocations.json` | — | The revocation list |
| `bootstrap/<issuer>-<serial>.json`, `.p12` | bootstrap certificate | Its record, and its PKCS#12 file when one was made |
| `enrolment.json` | — | The enrolment window, its pending requests and the rejected keys |
| `enrolment-tokens.json` | — | The enrolment tokens: each one's id, the SHA-256 of its secret and never the secret, its subject values, its end, `max_hosts` and the keys it filed |
| `package-floors.json` | — | The floor the operator signed for each Agent type, with its signature |
| `audit/audit-<first seq>.jsonl` | audit file | The audit record |
| `server.lock` | — | Nothing: the file the running Server [locks](#one-server-per-data-directory), no record |

`<issuer>` is the first 16 hex characters of the SHA-256 of the issuer's DER-encoded name, and
`<serial>` the certificate's serial in lowercase hex. A Host whose name holds a character outside
letters, digits, `.`, `_` and `-` has it written as `%XX` in its file name.

- **Owner-only.** The Server creates `data_dir` and every directory in it `0700` and writes every
  file `0600`: an Agent's reported configuration may hold credentials, and nothing here is another
  local user's business. The Server ships for Linux; built for Windows it sets no ACL, so give
  `data_dir` one that admits only the Server's account and the administrators.
- **One step per write.** Every record is written to a temporary file beside it and renamed into
  place, so a crash leaves the old document or the new one. The register, the revocation list,
  the Hosts, the bootstrap records, the enrolment window, the enrolment tokens, the floors and the
  audit reach the disk
  before the decision they answer is. A temporary file a crash left behind is removed at the next
  start.
- **Nothing else is read.** A file or directory the layout does not name, a file that does not
  parse, or one whose name disagrees with what it holds stops the start, naming the path — a store
  that merely looked empty would be worse. Every artifact is hashed again at startup — in a bucket,
  only listed — and an artifact no Package entry names is deleted then.
- **Backup** is a copy of `data_dir` taken while the Server is stopped; restoring it is putting the
  copy back. A copy taken while it runs may hold an Agent record or an audit line mid-write.
  `server.lock` may be in the copy or not; it makes no difference.

### One Server per data directory

A Server locks `data_dir` for as long as it runs. A second one on the same directory, with another
configuration, in another container or on another host that mounts it, fails its start, naming the
directory, and changes nothing there. Two Servers on one directory would undo each other's
revocations and break the audit record.

- **Stop the old Server before you start the new one**, in an update too: an orchestrator that
  starts the new container first sees it fail until the old one has ended. The second Server does
  not wait for the lock; the service manager starts it again.
- **Let the service manager keep trying.** A refused start ends at once, and systemd by its defaults
  gives up after five starts in ten seconds, so no Server runs once the old one has ended.
  [The unit in the setup](setup.md#2-configure-and-start-the-server) does not give up. Give a
  unit of your own the same `StartLimitIntervalSec=0` under `[Unit]`, and `RestartSec=5` and
  `Restart=on-failure` under `[Service]`.
- **The lock ends with the process**, after a crash too. `server.lock` stays, and means nothing
  while no process holds it: there is nothing to clean up before a start. Never delete it while a
  Server runs: the next one would make and lock a new file, and both would run.
- **The offline commands take it too.** `server migrate` and `server-ha migrate-to-postgres` fail
  when another process holds the directory they write into, and `server-ha migrate-to-postgres
  --from` and `server-ha blobs-to-s3` fail while a Server runs on the one they read. `server
  audit-verify` takes no lock and reads the record of a running Server.
- **The filesystem has to support locks.** Where it answers with an error, the Server does not
  start, and no key turns the lock off. The failed start may leave a `server.lock`, which the
  commands that read the directory cannot lock either: with no Server running, delete the file,
  then copy the directory to a filesystem with locks.
- **On NFS**, Linux carries the lock to the server, so two hosts see each other's. Mounted with
  `nolock`, `local_lock=flock` or `local_lock=all` they do not, and nothing stops a second Server on
  another host.
- **Going back to 0.8.14 or earlier**: stop the Server and delete `server.lock` first. Those
  releases refuse it as a file outside the layout. They take no lock either, so during the first
  update to this release make sure that the old Server has ended.

## Moving the records into PostgreSQL

An existing `data_dir` is copied into PostgreSQL once, while the Server is stopped, by `server-ha`
([Running it](#running-it)) with the `server.toml` that names the database in
[`[database]`](#database):

```sh
server-ha migrate-to-postgres --from /var/lib/opamp-fleet/fleet-data \
    --data-dir /var/lib/opamp-fleet/fleet-data-pg --config /etc/opamp-fleet/server.toml
```

- It refuses a database that holds any of the Server's tables, and a `--data-dir` that is not
  empty or lies inside the old `data_dir`, and checks the database before it creates anything. A
  `--data-dir` that holds `server.lock` alone counts as empty. Where the old `data_dir` is a whole
  volume, as [in a container](#in-a-container), mount a second one for the new.
- With an S3 bucket in [`[blobs]`](#blobs) it takes no `--data-dir`, as a Server on PostgreSQL and
  S3 keeps nothing on its disk, and refuses one, naming the flag:

  ```sh
  server-ha migrate-to-postgres --from /var/lib/opamp-fleet/fleet-data \
      --config /etc/opamp-fleet/server.toml
  ```
- It reads every record of the old `data_dir` as a Server's start would, so a record a start would
  refuse stops the copy, naming it, before anything is written into the database. It only reads
  the old `data_dir`, in place: what a start would repair there — a missing directory, a leftover
  temporary file, a mode — it leaves as it is, and it copies no record elsewhere to read it, so the
  private keys in it are not written a second time.
- With the filesystem blob store it copies `blobs/` into the new `data_dir` byte for byte. With S3
  it uploads into the bucket every artifact of the old `blobs/` that a Package entry names and the
  bucket lacks, hashed as the switch to `"s3"` hashes it: a file whose content does not match its
  name stops the copy, naming it, and so does an entry whose artifact neither holds. Then it
  applies the schema and writes every record in one transaction. What it uploaded stays in the
  bucket when the copy fails, and a second run finds it there.
- It copies no audit entry. The old `audit/` stays where it is as the closed archive, which no
  Server writes to again, and the copy records the `seq` and the hash of its last entry: the first
  audit chain in the database names that entry as its `predecessor`, and
  `server-ha audit-verify --config <server.toml> --archive <old data_dir>/audit` checks the link.
  Keep the archive as long as you keep the record; deleting it is yours. An archive whose chain
  breaks, or that ends in a torn line a crash left, stops the copy, naming the file: cut the torn
  line from it, keeping a copy, so the record ends on its last whole entry. A torn line that a
  start on the filesystem store already followed with `audit.chain_broken` holds, and needs
  nothing; a repair that names no `last_whole` is reported as a repair without a link (see
  [the audit record](#the-audit-record)).
- It copies rather than moves: the old `data_dir` stays as the backup. It prints what it copied,
  and exits non-zero when it could not copy all of it, leaving the database without the Server's
  tables and the new `data_dir` empty but for `server.lock`: run it again on the same directory.
- Where the connection to the database ends before the last step is answered, the copy says that
  this answer is lost: the database then holds every record or none. Run the same command again. If
  it refuses, naming the Server's tables, they are from the first run. With S3 that copy is whole.
  With a new `data_dir`, whose artifacts the copy removed, empty the database and run it once more.

Then set `data_dir` to the new directory and `[database] store = "postgres"`, and start `server-ha`;
`server` refuses this configuration. With S3 there is no new `data_dir`: the `server.toml` the copy
reads names none, as a Server on PostgreSQL and S3 refuses one. Moving records back from PostgreSQL
to files is not provided.

## Several instances

Several Server instances serve one fleet when they share one PostgreSQL database and one S3
bucket. Each holds a lease in the database ([`[database]`](#database)), every change one instance
makes is decided in the database and reaches every other, the instance an Agent connected to last
carries it, and no instance keeps anything on its disk. Each instance needs:

- the program `server-ha`, or its image ([In a container](#in-a-container));
- `[database] store = "postgres"` and `[blobs] store = "s3"`, with the same database, role, bucket
  and prefix as the others, and no `data_dir`, in the file or the environment;
- no CA key in a file: no `[client_ca]` and no `[enrolment] bootstrap_ca_key_file`. With either,
  an instance runs alone
  ([A CA key in a file means a standby](#a-ca-key-in-a-file-means-a-standby));
- the same `server.toml` as the others, so that `max_agents` and the rest agree, and the same
  `[tls]` certificate, which names the address the Clients connect to. Only `planes` may differ
  between instances, set in each one's environment
  ([Planes on instances of their own](#planes-on-instances-of-their-own)).

In front of the Agent plane, that address is a TCP load balancer that passes the TLS connection
through unopened, since the client certificate in its handshake is what admits an Agent, and keeps
the peer's address, on which the [admission throttle](#repeated-failures-are-throttled) keys. It
probes each instance with a TCP connection to the port `listen` names, `4320` by default: an
instance without a lease has closed its listeners and is sent no Agent. Its pool holds the
instances that open the Agent plane. The Operator plane of any instance that opens it shows the
whole fleet and acts on it.

Give the balancer **source-address affinity** on the Agent plane, so that it sends one peer
address to one instance for as long as that instance is up:

- **The throttle and the rate limits count per instance.** The admission throttle and
  [`[agent_rate_limit]`](#how-often-a-member-may-be-heard) keep their counts in each instance's
  memory, so a host whose connections are spread over three instances is allowed three times as
  much, and one that reaches another instance starts there with a full allowance.
- **A plain-HTTP Client's poll on a new connection may reach another instance.** A poll that
  reaches another instance than the poll before takes the Agent there, a write to the database and a
  notification to every instance, and moves its holder. An Agent whose holder changes more than
  ten times in a minute is logged as `likely a duplicate instance_uid on two connections`, which
  is how a Client polling more often than every six seconds reads without affinity.
- **A Gateway's connections share its address,** so under affinity they all reach one instance.

With `[enrolment] token_listen`, every instance that opens the Agent plane opens the enrolment
listener beside it. Put a TCP balancer that passes TLS through and keeps the peer's address in
front of it too, with source-address affinity: a refused token counts in the admission throttle
of the instance that refused it. The enrolment tokens live in the database. So every instance
admits the same tokens, and a token deleted through any instance admits nothing more on every
other at once. An instance counts a key a token files in the same step as it checks `max_hosts`,
holding the token's row, so hosts asking at once through several instances never file more keys
than the token allows. Each request that carries a token, wrong ones included, costs one query on
the database pool the instance shares with its lease and all its other work. A flood of guesses
that the throttle has not yet held back can so delay the lease's renewal and the fleet's writes;
keep the listener's port open only to the hosts that enrol. While a live lease names a Server
older than 0.8.11, which cannot read a request by token, every instance answers a token `503`
and files nothing; enrolment by token resumes once the last older instance has stopped.

When an instance is lost, the balancer sends its addresses to the others.

### Planes on instances of their own

Every instance opens both planes unless `planes` names fewer. Where operators' requests must not
wait for an instance busy with the fleet, as while the Agents of a lost instance reconnect to the
others, give the planes instances of their own. One `server.toml` serves them all, and each
instance's environment names its planes:

```console
# hosts a, b and c, behind the Agent plane's balancer
FLEET_SERVER__PLANES='["agent"]'
# hosts d and e, behind the Operator plane's balancer or named by the operators directly
FLEET_SERVER__PLANES='["operator"]'
```

- **Each plane needs an instance that opens it, two to survive the loss of one.** Every instance
  reads its database's leases at its start and at each renewal, and logs `no live lease serves
  the Agent plane: no instance on the database opens it`, or the same of the Operator plane, once
  while no live instance opens that plane. It refuses nothing.
- **Probe each instance on a plane it opens.** On one that opens the Agent plane, probe `4320`,
  the port `listen` names. On one that opens the Operator plane alone, nothing listens there:
  probe `4321`, the port `[rest] listen` names. Either probe fails while the instance holds no
  lease.
- **The Operator plane needs no affinity.** Every instance that opens it reads the fleet from the
  database, and a page's `Link` may be followed on any of them.
- **Every instance checks the whole configuration**, whichever planes it opens: an instance of the
  Agent plane alone still refuses to start without `[rest.auth]` when `[rest] listen` is off the
  loopback, and still reads the `[rest.tls]` files. At startup it logs the planes it opens and the
  one it leaves closed, such as `opening the Agent plane; the Operator plane stays closed`.
- **An instance that must be alone opens both.** On the filesystem store, with `[blobs] store =
  "fs"`, or with a CA key in a file, an instance serves alone, and a `planes` without both stops
  it at startup, naming `planes` and the key that makes it alone.
- **Set `planes` only once every instance runs a release that knows it.** An older release refuses
  it as an unknown key. Until then every instance opens both planes: finish the
  [rolling update](#a-rolling-update) to this release first, then give the instances their planes
  one at a time, so that each plane keeps an instance that opens it throughout.

What the Agent-plane instances do in a failover is unchanged. A test runs it: of three instances of
the Agent plane alone, one is killed under 10 000 simulated Agents, and until its Agents are
carried again, every page of 100 Agents and every revocation sent to an instance of the Operator
plane alone has to be answered within 2 seconds.

Each Agent's view names the instance that carries it: `holder`, the instance id of its lease, and
`holder_host`, the host name that lease records. Both are empty while no instance with a live
lease holds the Agent, as after its instance stopped and before it reconnected. The Agents tab
shows the holder in an Agent's details, and `GET /api/v1/agents?holder=<instance id>` lists what
one instance carries, `holder=none` what none does: what a lost instance took with it.

### What a failover does

- **An instance stops in order** (`SIGTERM`). It closes the listeners it opens at once and ends its
  WebSocket sessions spread over `drain_secs`. Then it writes where its Agents are, closes its
  audit chain and releases its lease, and every other instance reads its Agents as disconnected at
  once. Each WebSocket Client reconnects after a delay drawn over 30 seconds, a plain-HTTP Client
  at its next poll, and the balancer sends it to another instance, which takes the Agent at its
  first report.
- **An instance ends without stopping**, killed or its host gone. Its connections break and its
  Agents reconnect elsewhere in the same way. Its lease stays live until `lease_secs` after its last
  renewal, and until then an Agent that has not reconnected still reads as connected through it.
  At the first renewal after that, another instance takes the lapsed lease over: it logs
  `took over the lease of an instance that is gone` with `taken_over=<instance id>`, closes that
  lease's audit chain with `reason` `lease_lapsed`, and deletes that lease's staging objects in
  the bucket.
- **An instance loses the database.** Once it cannot renew before its lease lapses, it ends every
  session it carries and closes the listeners it opens, so the balancer sends it no Agent. When the
  database answers again, it takes a new lease under a new instance id and opens them again.

A request in flight on an instance that ends without stopping is not answered: read through
another instance whether it took effect before making it again.

### Stopping an instance

An instance stops on `SIGTERM`. It closes the listeners it opens at once, answers the requests
already in flight, and ends each WebSocket session at an instant drawn over `drain_secs`, 20 seconds
by default; what is still open 2 seconds after that is cut. Each of its Agents then waits a delay
drawn over 30 seconds before it reconnects, so the Agents of a stopped instance reach the others
spread over `drain_secs` and 30 seconds more. Each instance takes at most
`max_new_connections_per_sec` new connections a second and answers the rest `503` with a
`Retry-After`, after which they come back.

Once its sessions are ended, the instance writes where its Agents are: it waits for the batch
being written and writes one last one, each bounded by one call's bound, 15 seconds and 20
milliseconds for each Agent it writes. Then it closes its audit chain, waiting up to 5 seconds for
the record to be written out, and releases its lease. Where the database answers, these writes take
well under a second, and a stop takes `drain_secs` and a few seconds more; a database that answers
slowly can hold each write to its bound. Whatever stops the instance must wait longer before it
sends `SIGKILL`: Docker's default of 10 seconds is too short, which `--stop-timeout 30` mends for
a database that answers ([In a container](#in-a-container)); an orchestrator's grace period, 30
seconds by default in Kubernetes, likewise fits the default `drain_secs`. Raise them with
`drain_secs`, and past the bounds above where the database may answer slowly at a stop. An instance
killed before it is done ends as one that ends without stopping: its Agents read as connected
through it until its lease lapses, and the instance that takes the lease over closes its chain.

### The database and the bucket

Every instance stands on the one database and the one bucket, so the fleet is served on after the
loss of an instance only while those two are served on. Making them redundant, backing them up and
restoring them is yours: the Server creates neither and copies neither.

**Replicate the database synchronously.** A failover of the database must lose no audit entry and
no revocation, so the standby it fails over to must hold every commit the primary answered. Name
the standbys in the primary's `synchronous_standby_names`, and keep `synchronous_commit` at `on`,
its default, or `remote_apply` for the database and the role the Server signs in as. With
asynchronous replication a failover loses what the standby had not received: a revocation the
Operator plane answered as made, the audit entries of the last decisions, and the marks of a sweep
in progress ([`[blobs]`](#blobs)). One write never waits, whatever the replication: the record of
an Agent first heard of is committed without waiting for the disk or a standby, so a failover may
lose the records created last, and each such Agent's next report creates its record again.

A primary waits for a synchronous standby at every commit, so while none answers, nothing the
Server writes commits but the records of new Agents, and to the instances that is an outage of
the database. Run two standbys and name them as `ANY 1 (…)`, so that the loss of one stops
nothing.

**Point `[database.postgres] host` at the primary through an address the failover moves,** such
as a virtual IP or a DNS name, and give every server that may become the primary a certificate for
that name. While the database fails over, the acts that need it fail, answered `500`, and a new
Agent's first report is answered `Unavailable` and sent again. Each instance connects again and
reads again everything it holds, since it cannot know what it missed meanwhile. A failover that
takes longer than `lease_secs` after an instance's last renewal is an
[instance that loses the database](#what-a-failover-does): it ends its sessions and closes its
listeners until it holds a new lease. An instance that must be alone loses its lock with its
session and exits ([`[database]`](#database)); its service manager starts it again.

**Back up the database and the bucket together, and restore them together.** The database holds
every record and the audit record, the bucket the artifacts the Package entries name. An entry
whose artifact the bucket lacks stops every start, naming the entry, and a Package deleted after
the database's backup has its artifacts deleted by the next sweep, so a bucket restored as it is
now may lack what the restored database names. Turn versioning on for the bucket and keep its
noncurrent versions, by a lifecycle rule, at least as long as the oldest database backup you
keep, or back the bucket up with a tool that restores it to a moment; then restore it to the
moment of the database's backup. The Server reads only the current objects, so the old versions
change nothing for it. An artifact the restored bucket holds and no entry names goes with the
next sweep.

To restore, stop every instance, restore the database and the bucket, and start one instance
taken out of the balancer's pool, so that no Agent reaches it until the steps below are done: its
probe connects as soon as it holds its lease. The leases the backup holds have lapsed, and that
instance takes them over and closes their chains, as after a failover. What happened since the
backup is gone from the database, the audit record included. What still holds it is the audit
record's copy in the instances' logs, under the target `audit`, so ship those logs off the
instances' hosts from the first instance on.

**A database restored from before a revocation admits the revoked certificate again,** and so it
does for the other trust withdrawn since the backup. Merge the log copies of every instance by
their `time`, and take the lines from a minute before the backup on: each instance stamps them by
its own clock, so keep the instances' clocks within that minute of one another. Then, through the
instance's Operator plane:

1. **Decide each revocation by its last line.** A revocation's `id` stands for its certificate, so
   revoking a certificate again after a lift gives the same `id`. For each `id` that a
   `revocation.revoked` or a `revocation.lifted` names, take the later of them: where it is
   `revocation.revoked`, revoke again by its `authority` and `serial`, which changes nothing
   where `GET /api/v1/revocations` lists it already; where it is `revocation.lifted`, lift it
   where that list holds it. A `revocation.revoked` with the outcome `unknown` counts as
   `revocation.revoked`: its store answered an error, and may have made it all the same. Where a
   lift and a revocation of one `id` lie within a minute of each other, their order is not
   certain: keep it revoked.
2. **Revoke the renewals signed since the backup.** With [`[client_ca]`](#client_ca) the register
   resolves a revocation to the renewals of its certificate, but a renewal signed since the backup
   is not in the restored register, and a certificate the register does not hold is admitted
   unless it is revoked itself. Each `issuance.signed` names the certificate it signed by
   `authority` and `serial`, and the certificate it renews by `predecessor_serial`. For each one
   since the backup, follow `predecessor_serial` through the lines since the backup to the first
   certificate not signed since it. The register keeps each ancestor of a certificate still
   valid, so the restored register holds that one and every certificate it descends from, except
   a certificate an operator provisioned: the register holds only what the Server signed, and a
   provisioned first certificate is named only as its renewal's predecessor. The database's
   `certificates` table names them all, the provisioned one among them:

   ```sql
   WITH RECURSIVE chain AS (
       SELECT issuer, serial, predecessor_issuer, predecessor_serial
         FROM certificates WHERE serial = '<serial>'
       UNION
       SELECT c.issuer, c.serial, c.predecessor_issuer, c.predecessor_serial
         FROM certificates AS c JOIN chain
           ON c.issuer = chain.predecessor_issuer AND c.serial = chain.predecessor_serial
   )
   SELECT serial FROM chain
   UNION
   SELECT predecessor_serial FROM chain WHERE predecessor_serial IS NOT NULL;
   ```

   Where that first certificate is a provisioned one the query finds no row for, it alone is the
   chain's rest. Where the serials of the lines since the backup or the query's answer name a
   certificate step 1 revoked, revoke the renewal by its own serial.
3. **Withdraw again the other trust withdrawn since the backup**, each by its last line. A line
   with the outcome `unknown` is an act whose store answered an error, and which may have been
   made all the same:
   - a Gateway mark a `host.gateway` names: clear it again where the outcome is `cleared` or
     `unknown`, whichever its `gateway` asked for, and set it again where it is `set`, with
     `PUT /api/v1/hosts/{host}/gateway`. A host enrolled since the backup is answered `404` until
     it has reported again; set its mark then;
   - a floor a `package_floor.set` names, `set` or `unknown`, unless a later
     `package_floor.removed` names its Agent type: set it again where the restored floor is lower
     or absent. The line names the version but not the signature; `opamp-fleetctl package floor`
     signs the same version with the same key into the same signature again
     ([the tools](tools.md#keeping-old-builds-off-the-fleet));
   - the requests decided since the backup, each whose `id` an `enrolment.rejected` names,
     `rejected` or `unknown`, or an `issuance.signed` names as its `request`. A request's `id`
     stands for its key, so one approved since the backup comes back pending when its host sends
     it again, and approved again it would sign a certificate for that key that no revocation
     names. Close the enrolment window first with `DELETE /api/v1/enrolment/window`, whatever the
     restored database holds, and reject each `id` with `POST /api/v1/enrolments/{id}/reject`. A
     rejection is answered `204` whether the queue holds the request or not, and it lasts: the
     request is refused whenever its host sends it again, in every later window and on every
     instance, and no approval signs its key;
   - the enrolment window, once those requests are rejected and not before: where the last
     `enrolment.window` from before the restore is `opened` and its `until_ms` is still ahead,
     open it again for the time left to that end; otherwise leave it closed.

The undecided requests are gone: the close drops those the restored database held, and it never
held those queued since the backup. Their hosts send them again and enrol in the next window.
Then put the instance into the balancer's pool and start the others.

**An act of steps 1 and 3 is made only with its line queued**
([The audit record](#the-audit-record)), so the record misses one only where its line was lost
after that: on the filesystem store, in a write that failed, which the next line counts as
`unrecorded_before`; and among the last lines before the database was lost, which are in neither
copy, since a line reaches the log only once the database holds it.

### A CA key in a file means a standby

An instance whose configuration names `[client_ca]` or `[enrolment] bootstrap_ca_key_file`, or
keeps its artifacts as files, runs alone: it holds the database's lock, and a second instance
started against the same database stops, naming the key, and exits non-zero. Failover is then a
standby on another host: an instance with the same `server.toml`, started again until it starts —
by its service manager's restart, or by hand. It starts once the database has ended the session of
the instance before it: at once when that process ends, and for a host that is gone, once the
database notices the lost connection. It then takes over that instance's lease, closes its audit
chain, and the Agents reconnect to it.

- **Let the service manager keep trying.** A refused start exits within a second.
  [The unit in the setup](setup.md#2-configure-and-start-the-server) tries again every five seconds
  and does not give up; give a unit of your own the settings
  [One Server per data directory](#one-server-per-data-directory) names. An orchestrator that waits
  longer between restarts after each failed one delays the takeover as long.
- **Bound how long the database takes to notice a host that is gone.** The database keeps the
  session of a host that vanished until its TCP keepalives give up, by the operating system's
  defaults about two hours. Set the database's `tcp_keepalives_idle`, `tcp_keepalives_interval`
  and `tcp_keepalives_count`, or `tcp_user_timeout`, to the wait you accept, such as 30 seconds
  idle, 10 seconds apart, 3 probes.

To run instances side by side, take the CA keys out of the files: either onto a token every
instance reaches ([From a standby to side by side](#from-a-standby-to-side-by-side)), or off the
Server altogether — without `[client_ca]` the Server signs no certificate and takes no enrolment,
and every host holds a certificate your own PKI issues, naming its host as
[`[client_ca]`](#client_ca) describes.

### From a standby to side by side

An instance whose CA keys are named by their labels on a [token](#ca-keys-on-a-pkcs11-token) need
not be alone: instances that name the same labels on a token each of them reaches serve at once.
With SoftHSM2 that is the instances of one host, since its token is files on that host; instances
on several hosts need a [network HSM](#a-network-hsm), or a token the HSM keeps identical on each
host.

1. **Make the keys on the token**, on the Server host, with `opamp-fleetctl pki token-init`
   ([Moving the CA keys to the token](#moving-the-ca-keys-to-the-token)).
2. **Give the hosts both client CAs.** Put the new `client-ca.pem` beside the old one in
   `[tls] client_ca_file`, and replace `[client_ca]`'s and `[enrolment]`'s key files with the
   sections of `token.toml.fragment`.
3. **Restart the instance** that held the database alone. It no longer takes the database's lock,
   and every host renews to a certificate the token's key signs at its ordinary renewal.
4. **Start the standby side by side**, with the same `server.toml`, and every further instance
   with it. Each names the same `[audit] key_label`: an instance whose label differs from that of a
   live lease, a label against none included, stops at its start, naming the key.
5. **Take the old CA out** of `client_ca_file` once the last certificate it signed has ended:
   `[client_ca] validity_days` after step 3.

### The audit key on instances that already run

Every instance on one database names the same `[audit] key_label`, or none, so the
[audit key](#signed-checkpoints-of-the-chain-heads) is not turned on one instance at a time. Each
lease records its instance's label, and an instance whose label differs from that of a live lease
stops at its start, naming both; a lease of 0.8.0 or 0.8.1 names none. To turn the key on for
instances that already run side by side, stop every instance
([Stopping an instance](#stopping-an-instance)), then start them all naming the same label. With
the label, allow the database's `max_connections` one more connection for each instance, for the
lock of the instance that signs. Turning the key off and changing the label take the same stop
of every instance. A Server alone, on PostgreSQL or on the files, takes either at its next start.

Off, the Server writes no checkpoint, and `audit-verify --audit-key` then fails on the first entry
written more than three minutes after the newest one; check the record without `--audit-key` from
then on. A new label for a new key signs checkpoints the old key's PEM does not verify, and
`audit-verify` takes one key, so while the record holds checkpoints of both, it fails on those of
the other key, whichever PEM it is given.

### A new binding on several instances

A host's first report on one instance binds its Agent to the Host and writes the Host, and the
instance announces both right after the commit rather than in it, so a fleet that connects at once
is not let in one commit at a time across the database. Another instance holds the binding and the
Host once the announcement arrives, a moment later, and, where it never arrives because the instance
that wrote them ended in between, at its next lease renewal (`lease_renew_secs`). Admission does not
wait for it: every instance asks the database at each binding, so no host is let speak for an Agent
another host holds. A Host's valid until moved forward by an issuance or a prune is announced after
the commit too. A revocation, a release, a re-key, a Gateway's mark, a Host forgotten and a
certificate registered or removed are announced in their commit. A Gateway's mark through any
instance finds a Host the database holds, or a host a certificate in the register names, though
that instance has not heard of it yet; a host the database does not know is answered `404`. Every
lease renewal reads the certificate register, the revocation list and the Hosts again, which takes
about a fifth of a second for 10 000 Hosts with a certificate each. A first report whose call loses
its answer has its instance read the Hosts again at once; a binding that lands after that read is
taken up at the Agent's next report or the next renewal.

### An approval whose commit fails

An approval writes the certificate it signed into the register, with the Host it mints, in the
transaction that decides the request. When that commit fails, on a lost connection to the
database, a timeout, or a commit elsewhere on the database server that holds the notification lock
for more than five seconds, the approval answers `500`, nothing is registered, and the request
still waits. Approving it again signs it once more, so one certificate for its key is valid. An
instance that cannot tell whether its commit landed reads the request back under a lock on its
row: decided with its certificate, the approval stands. A refusal the database answers with an
`ERROR` at the commit needs no read back; a `FATAL` there is read back, as the commit may have
landed.

The audit record says what came of each signature. `enrolment.approved` names a certificate that
was issued by its `serial`. `issuance.undecided` names one that was not with the outcome
`rolled_back`, with its `serial` and its `request`. For a signature neither names, or one named
with the outcome `unknown`, `GET /api/v1/certificates` answers while the certificate is valid:
it was issued if it is listed.

### An act whose answer is lost

An act on PostgreSQL whose call loses its answer, on a dropped connection to the database or the
bound of a call, is answered `500`, though its commit may have landed. The instance that made it
reads again what the act names, at once and again when the act's own notification arrives, so
its memory holds what was committed once it lands: a label, a floor, a revocation and every other
act. An act answered `500` is read back, or made again: setting a label or a floor and adding a
revocation again changes nothing more.

A re-key is the Agent's, not an operator's. Its report is answered without a new identity when
the instance cannot tell whether the move landed; the instance reads the Agent's row back first,
under a lock that waits for the move, and assigns the new identity where it landed. Where that
read back fails too, the instance reads it back again when the move's own notification arrives
or at the Agent's next report on it, and assigns the new identity at that next report. Until it
knows, a report under the old identity that it holds no record of is answered `Unavailable`, and
the Agent retries. The Agent's session stays open: the instance keeps the Agent under its old
identity until a read back holds, trying again while the database does not answer, and a session
that ends meanwhile has its disconnect written to the row under the new identity once it holds.
An Agent that reconnects to another instance before it was assigned the new identity is taken up
there under its old one; its row under the new identity reads as disconnected once its session
here ended and the read back held, or, if the instance stops first, once its lease has lapsed,
and is forgotten by the silence bound.

### From one Server on files to three instances

1. **Run this release** on the one Server, on files. Every instance below, and the copy, is
   `server-ha` ([Running it](#running-it)).
2. **Make the stores.** A PostgreSQL database and a role that may create tables in its default
   schema, replicated as [The database and the bucket](#the-database-and-the-bucket) says, and a
   versioned bucket with the lifecycle rule of [`[blobs]`](#blobs), both reachable from each
   instance's host. Ship each instance's log off its host from its start on: its audit lines are
   what a restore of the database needs.
3. **Choose the CA's place.** With a CA key in a file, every instance after the first is a
   [standby](#a-ca-key-in-a-file-means-a-standby); for instances that serve at once, put the CA
   keys on a [token](#ca-keys-on-a-pkcs11-token) every instance reaches, or issue the hosts'
   certificates outside the Server first.
4. **Write the `server.toml` the instances start with**: `[database] store = "postgres"` with its
   `[database.postgres]` section, `[blobs] store = "s3"` with its `[blobs.s3]` section, no
   `data_dir`, and no `[audit] max_file_bytes` or `keep_files`, which are the filesystem store's.
5. **Stop the Server and copy its records** with `server-ha migrate-to-postgres --from <data_dir>
   --config <server.toml>`, as in
   [Moving the records into PostgreSQL](#moving-the-records-into-postgresql).
   It uploads the artifacts into the bucket, and the old `data_dir` stays as the backup and as the
   archive of the audit record. A Server already on PostgreSQL with its artifacts as files first
   starts this release once on its old `server.toml`, with `data_dir`, and stops, then moves them
   with `server-ha blobs-to-s3` instead ([`[blobs]`](#blobs)).
6. **Start the first instance**, and check the record with `server-ha audit-verify --config
   <server.toml> --archive <data_dir>/audit`.
7. **Put the balancer in front** under the address the Clients connect to, with source-address
   affinity ([Several instances](#several-instances)). To give the Clients a new address, offer it
   with `[connection_offer] endpoint`
   ([Moving the fleet](#moving-the-fleet-connection-settings)).
8. **Start the second instance** on another host, with the same `server.toml`.
9. **Start the third instance** on a third host, with the same `server.toml`
   ([A third instance](#a-third-instance)).

### A third instance

A third instance starts as the second did: on a host of its own, with the same `server.toml`,
behind the same balancer, which sends it Agents once its probe connects. Nothing moves the Agents
the others carry. A WebSocket stays on the instance it reached, so the third instance fills with
the Agents that connect anew: new hosts, and the Agents of an instance that stops or is lost.

With three instances, the loss of one gives each of the other two half of its Agents, where with
two the one left takes them all. Size them so that one instance fewer still carries the fleet:

- **Connections.** Each instance holds at most `max_connections` Agent-plane connections, 10 000 by
  default, and closes one past it on accept. A fleet that two of three instances must carry holds
  at most twice that, a Gateway counting once for each connection of its pool.
- **New connections.** Each instance takes at most `max_new_connections_per_sec` new connections a
  second, 200 by default, which bounds how fast the Agents of a lost instance come back.
- **The database's connections.** It must allow `pool_size` connections for each instance,
  whichever planes it opens, one
  more that listens for notifications, one for each sweep in progress, one for a prune of the
  audit record in progress, and, with `[audit] key_label`, one that holds the signer's lock of the
  audit record's checkpoints: 60 for three instances at the defaults with an audit key, counting
  one sweep and one prune each, of PostgreSQL's default `max_connections` of 100, three of which it
  keeps for superusers. A rolling update that starts a new instance before it stops an old one
  needs one instance's share more.
- **Peers that share an address.** Affinity sends every host behind one address translation, and
  every connection of a Gateway, to one instance, so such a group weighs on one instance alone.

Two tests in `crates/fleet-server-ha/tests/g20.rs` measure G-20, three instances on one host with 8
CPUs, and a third runs the failover with the planes on instances of their own ([Planes on instances
of their own](#planes-on-instances-of-their-own)). In the failover, 10 000 simulated hosts of one
Agent each and a Gateway of ten connections carrying ten Agents each connect, and one instance is
killed, in another run frozen: every Agent it carried was connected to another instance within
`lease_secs` and two heartbeat intervals, at about 435 new Agents a second. In the load test, three
instances carry 100 000 Agents, ten on each connection, for ten minutes, with no presence batch
written late and no notification left unread. `scripts/check-g20.sh` runs them on a machine with 8
CPUs and 8 GiB of memory, as does the *G-20* workflow on demand, which has not yet run on a hosted
runner.

### A rolling update

Two consecutive releases serve one database side by side, so the instances are replaced one at a
time while the others serve the fleet:

1. **Read the release's notes** for what each change needs done, and back the database up.
2. **Stop one instance** with `SIGTERM` and let it finish
   ([Stopping an instance](#stopping-an-instance)). Its Agents reconnect to the others.
3. **Start the new release in its place**, with the same `server.toml`. The first instance of the
   new release migrates the schema, and an instance that starts meanwhile waits for it. Wait until
   it serves: it logs `serving the OpAMP endpoint and package downloads over TLS`, and the
   balancer's probe connects. An instance of the Operator plane alone logs `serving the REST API,
   the API docs, and the UI over TLS`, and its probe goes to `4321`.
4. **Do the same with each other instance**, one at a time.

An orchestrator's rolling update does this when it replaces one instance at a time and gives each
the grace period of [Stopping an instance](#stopping-an-instance).

The migrations of a release name the release before it as the oldest Server that understands the
schema they leave, so the instances of that release that still run serve on it; what a release
stops using goes with a later one. Each lease records the release of its instance; a lease of
0.8.0, which records none, counts as 0.8.0. An instance stops at its start, naming both releases
and changing nothing, while a live lease is of a release older than the oldest Server its
migrations leave: stop the instances of that release first. A lease that lapsed counts as none, and
so does the lease of an instance that had to be alone and whose process is gone. An instance whose
lease lapsed while a newer release migrated checks the schema as it takes its new lease, and on one
that needs a newer Server it stops, naming both versions, and exits with a failure, as at a failed
start.

- **Skipping a release** stops every instance of the older release first, since a newer release
  does not start beside them; a Server alone may skip releases. To skip a release from 0.8.0,
  scale the instances of 0.8.0 to zero before the newer release starts, so that none of them is
  restarted meanwhile: an instance of 0.8.0 checks the schema only at its own start and could take
  its lease just after the newer release checked the leases. Releases after 0.8.0 close that gap
  themselves.
- **From 0.8.4 to 0.8.5** is a rolling update. The first instance of 0.8.5 gives the Deployments'
  `packages` and `configurations` columns and the Hosts' `instance_uids` arrays a default, which
  changes no stored row. Each `ALTER TABLE` takes an `ACCESS EXCLUSIVE` lock on `deployments` and
  `hosts` for the moment it changes the catalogue, so every read and write of a Deployment or a
  Host waits for that moment; start it at a quiet moment. Its migration names 0.8.4 as the oldest
  Server, so an instance of 0.8.5 does not start beside a live lease of 0.8.3 or older: from such
  a release, scale its instances to zero first, as for a skip. Release 0.8.6 drops the three
  columns.
- **From 0.8.5 to 0.8.6** is a rolling update. The first instance of 0.8.6 drops the Deployments'
  `packages` and `configurations` columns and the Hosts' `instance_uids` arrays, which no
  statement of 0.8.5 names. Each `ALTER TABLE` takes an `ACCESS EXCLUSIVE` lock on `deployments`
  and `hosts` for the moment it changes the catalogue and rewrites no row; start it at a quiet
  moment. Its migration names 0.8.5 as the oldest Server, so an instance of 0.8.6 does not start
  beside a live lease of 0.8.4 or older: from such a release, scale its instances to zero first,
  as for a skip.
- **From 0.7.1** every Server stops first. An instance that shares the database starts, and
  migrates, only once nothing holds the database alone, as a Server of 0.7.1 does while it runs,
  and as `server-ha migrate-to-postgres` and `server-ha blobs-to-s3` do until they finish.
- **Beside 0.8.0**, for releases 0.8.1 to 0.8.4, four things differ from a fleet of one release.
  `max_agents` may be passed by the records the two releases create at the same moment, since
  0.8.0 counts under a lock the newer release does not take. When both create the record of the
  same new Agent at the same moment, the database ends one of the two as a deadlock after its
  `deadlock_timeout` (one second by default); that report is answered `Unavailable`, and the Agent
  reports again. And a Gateway's mark through an instance of 0.8.0 may be refused for a Host it has
  not heard of yet, or written for a host the database has forgotten; make marks through an
  instance of the newer release. And an instance of 0.8.0 reads no rejected key: through it a
  rejected key waits again, is listed and may be approved, so approve through an instance of the
  newer release, which refuses it. All four end with the last instance of 0.8.0.

The first start of this release on a database migrates it to the schema of the paged lists: it
adds columns to the Agents' table and builds three indexes over it, one of them over a digest of
every row, in the transaction that migrates. Every write of an Agent's record waits for it, for
a time that grows with the fleet and is not yet measured; start it at a quiet moment.

## CA keys on a PKCS#11 token

The client CA's and the bootstrap CA's keys may live on a PKCS#11 token instead of in files, with
the audit key beside them. The token signs; the Server builds every certificate and writes every
signature into the [audit record](#the-audit-record). No key is on the Server's disk, so a stolen
backup, disk image or database dump holds none, and instances that reach the same token serve side
by side ([From a standby to side by side](#from-a-standby-to-side-by-side)). The keys are P-256,
made on the token, sensitive and never extractable.

At startup the Server warns, naming the setting and the label, when a key it loads from the token
is not sensitive, is extractable, or was extractable once, as a key imported from a file or made
by another tool may be. It also warns when the module, or a directory above it, is writable by its
group or by others: such an account could have the Server load code of its own. Both are warnings,
not refusals; fix the key or the modes and start again to be rid of them.

A Server on the token names it in [`[pkcs11]`](#pkcs11) and each key by its label:

```toml
[pkcs11]
module = "/usr/lib/softhsm/libsofthsm2.so"
token_label = "fleet"
pin_file = "/etc/opamp-fleet/token-pin"

[client_ca]
cert_file = "/etc/opamp-fleet/client-ca.pem"
key_label = "client-ca"

[enrolment]
bootstrap_ca_file = "/etc/opamp-fleet/bootstrap-ca.pem"
bootstrap_ca_key_label = "bootstrap-ca"

[audit]
key_label = "audit"
```

`opamp-fleetctl pki token-init` writes these sections as `token.toml.fragment`
([`pki`](tools.md#pki)).

What the token protects against, and what it does not:

- **Copies of the Server's disk.** A backup, a snapshot or a dump holds no CA key.
- **Not a Server that is taken over while it runs.** It can have the token sign as long as it
  runs. The `pkcs11.signed` entries show afterwards what it signed.
- **The PIN file and, with SoftHSM2, the token directory are the keys.** Together they are a copy
  of every key on the token: keep them readable by the Server's account alone, and the token
  directory in the backup.

### SoftHSM2

SoftHSM2 is a token in software: free, installed from the distribution's package, and the one the
Server is built and tested against. It keeps its tokens as files on one host, encrypted under their
PINs, so it serves the Server instances of that host alone. The keys on it have no hardware
protection, and the Server says so at every start: a warning in its log and `pkcs11.software_token`
in the record.

SoftHSM2 reads its own configuration, `softhsm2.conf`, from the path in the environment variable
`SOFTHSM2_CONF`, or from `/etc/softhsm2.conf`. Its `directories.tokendir` names the directory of
the tokens. The Server neither reads nor writes either; `server.toml` names the module alone.

1. **Install it:** `apt-get install softhsm2`. The module is `/usr/lib/softhsm/libsofthsm2.so`.
2. **Give it a token directory** the Server's account alone reads, in `softhsm2.conf`:

   ```ini
   directories.tokendir = /var/lib/opamp-fleet-server/tokens
   objectstore.backend = file
   ```

3. **Initialise a token** as the Server's account, with a security officer PIN and a user PIN:
   `softhsm2-util --init-token --free --label fleet`. Put the user PIN in the PIN file.
4. **Make the keys** with `opamp-fleetctl pki token-init --pkcs11-module
   /usr/lib/softhsm/libsofthsm2.so --token-label fleet --pin-file <file> --out <dir>`.

In a container, mount the module with the libraries it loads, `softhsm2.conf` and the token
directory into it, set `SOFTHSM2_CONF`, and name the module's path in `[pkcs11] module`. The image
carries no module, and one that does not load in the container stops the Server at startup.

### A network HSM

Instances on several hosts reach one token through a network HSM, or through an HSM that keeps the
token identical on each host. Changing to one is a change of `[pkcs11] module` to the vendor's
library, and nothing else. The vendor's client configuration names the device's address, and the
module opens its own connection to it, over its own TLS. The Server neither builds nor sees that
connection: securing it, and the device, are the vendor's and yours. The Server does not copy keys
between tokens. An HSM that answers slowly delays every renewal and enrolment, and one that cannot
be reached refuses them as any signing error does.

### Moving the CA keys to the token

A key in a file cannot move onto a token without a copy staying outside it, so the move makes a
new client CA and bootstrap CA on the token, and the fleet moves to them at its ordinary renewal:

1. **Make the keys** on the Server host with `opamp-fleetctl pki token-init`.
2. **Trust both client CAs.** Name the old and the new client CA's certificate in
   `[tls] client_ca_file`, one after the other in the file.
3. **Sign with the token.** Replace `[client_ca] key_file` with `key_label`, and `[enrolment]`'s
   files with the new bootstrap CA's, as `token.toml.fragment` names them, and restart the Server.
   Every host's next renewal is signed by the token's key; a renewal from the old CA's certificate
   is accepted while the old CA is in `client_ca_file`.
4. **Hand out new bootstrap certificates.** Those of the old bootstrap CA stop passing the
   handshake once it is replaced.
5. **Take the old CA out** of `client_ca_file` once the last certificate it signed has ended:
   `[client_ca] validity_days` after step 3. Then delete its key file and every copy of it.

A new bootstrap CA on the token later is `opamp-fleetctl pki bootstrap-ca --pkcs11-module`, which
prints the new key's label for `bootstrap_ca_key_label`.

## Upgrading to one data directory

A Server before 0.5.5 kept its state in two directories, `config_dir` (default `fleet-configs`) and
`packages_dir` (default `fleet-packages`). This Server reads neither: a `server.toml` naming either
key stops it at startup. `server migrate` moves an installation once, offline. The whole path from
a 0.5 fleet, Clients included, is [Upgrading from 0.5](upgrade.md#from-05).

1. **Stop the Server.** The migration copies files; a Server still writing them would be copied
   half-way. The older Server takes no lock the migration could test, so this step is yours.
2. **Run the migration**, naming the two old directories and a new, empty one — it refuses a
   `data_dir` that is not empty, or that another process [holds](#one-server-per-data-directory):

   ```text
   $ server migrate --config-dir /var/lib/opamp-fleet-server/configs \
       --packages-dir /var/lib/opamp-fleet-server/packages \
       --data-dir /var/lib/opamp-fleet-server/data
   ```

   It copies and never moves: the old directories stay as they were, as your backup. It prints one
   line per thing it carried, dropped or listed:

   - **Trust data** — the certificate register, the revocation list, the Hosts, the bootstrap
     certificates with their PKCS#12 files, and the audit files — is carried whole. The audit lines
     are copied, not rewritten, and the migration checks that the chain holds.
   - **Packages**: each artifact becomes a blob. Each entry takes the signature the Deployments
     held for it; where two Deployments held different signatures for one entry it is carried
     **unsigned** and named — sign it again. A referenced entry (one an older Server fetched from a
     URL) is **dropped** and named; upload that artifact. An artifact whose bytes do not match the
     hash its entry recorded is **dropped** and named; upload it again.
   - **Deployments** keep their name, Selector and the Packages that were carried; their
     signatures now live on the entries. A Package that was not carried leaves them, named.
   - **Configurations** keep their content and lose their Selector. Each is **listed** with the
     Selector it had: put it into the Deployment whose Selector aims where that one did. A
     Configuration without an Agent type is **not carried**, because the Server refuses it at
     startup: it is listed by name, and its file stays in the old directory — save it again with
     its `service_name`.
   - **Agents** are carried with their labels inside their record. An Agent whose Package was
     released through a Deployment keeps that Package assigned through it. An older Server rolled
     every Configuration out by itself, never through a Deployment, so every Agent's Configuration
     pins are **dropped** and listed per Agent — also for an Agent that keeps its Package. The
     Agent keeps running the configuration it has: nothing is offered in its place until a
     Deployment holding those Configurations is rolled out to it.

   When it is done it opens the new directory as the Server will. It exits non-zero when it could
   not carry trust data or the new directory would not open — then empty the new directory, fix
   what it named, and run it again. Its `server.lock` may stay.
3. **Edit `server.toml`**: remove `config_dir` and `packages_dir`, and set
   `data_dir = "/var/lib/opamp-fleet-server/data"`.
4. **Start the Server**, put each listed Configuration into its Deployment, sign any entry named
   unsigned, and roll the Deployments out. Keep the old directories until you are satisfied, then
   delete them.

## Mutual TLS: proving who is on the connection

`[tls] client_ca_file` is required, and the Agent plane asks every peer for a client certificate
**in the TLS handshake**:

```toml
[tls]
cert_file = "cert.pem"
key_file = "key.pem"
client_ca_file = "client-ca.pem"
```

The handshake accepts a certificate that chains to `client_ca_file`, and, while `[enrolment]` is
configured, one that chains to the bootstrap CA. A peer that presents no certificate, or one that
chains to neither, fails the handshake and reaches no route. That covers the package download as
much as `/v1/opamp`. The Operator plane asks for no client certificate; a browser reaches it with
the password of [`[rest.auth]`](#the-operator-plane-restauth).

**The certificate is the whole of admission.** A connection is a member's when its certificate was
issued directly by the client CA, is valid, and is not
[revoked](#revocation-withdrawing-a-certificate); any other certificate that passes the handshake
makes an enrolment connection. No configuration admits a peer without a certificate. `/v1/opamp`
and the download route read no `Authorization` header: one a Client sends is ignored, never
refused, and no refusal carries a `WWW-Authenticate` challenge.

A certificate proves **fleet membership, not identity**. Its subject is the Server's, the client
CA's name with ` CA` turned into ` Certificate`, whatever the request asks for, and the Server does
not match it against an Agent's `instance_uid`: the Server itself may re-key an Agent at any time
(`AgentIdentification`), and a certificate that a re-key invalidates is an outage of your own
making.

### Issuing certificates: the CSR flow

Add a `[client_ca]` section and the Server becomes a local CA:

```toml
[client_ca]
cert_file = "client-ca.pem"
key_file = "client-ca-key.pem"
validity_days = 30
```

Use a **separate** CA, not the listener's certificate and key: a CA private key stored where the
server certificate lives means compromising the Server mints fleet members at will. Then point
`[tls] client_ca_file` at that CA's certificate, so the certificates it issues are the ones the
listener accepts.

With the section present the Server declares `AcceptsConnectionSettingsRequest`. A Client whose
certificate is two thirds through its validity generates a key **that never leaves its host**,
sends a signing request, and receives the certificate as an ordinary connection-settings offer. It
proves the new certificate by connecting with it before it replaces the one in force. A request
from a peer whose certificate chains to the client CA is signed at once: renewal is automatic. A
request from a host that holds only a bootstrap certificate waits for an operator, as the next
section describes. The Server signs a client-authentication certificate only, and drops any
alternative names the request asks for.

A request is exactly one PEM block labelled `CERTIFICATE REQUEST`, with nothing but whitespace
around it. Anything else — text before or after the block, a second block, another label — is
answered with the protocol's `BadRequest` error response naming that rule, as is a request that
does not parse or one arriving at a Server with no `[client_ca]`. A Gateway forwards no enrolment
request that breaks the rule.

### The first certificate on a host

A host needs a certificate before it can connect at all, and it gets one in one of two ways:

1. **An operator provisions it.** Sign a client certificate with the client CA and write it, with
   its key, into the Client's `[tls] cert_file` and `key_file`. The Client connects with it at
   once and renews it through the CSR flow.
2. **The host enrols.** It is given a bootstrap certificate, and an operator approves its request —
   see [Enrolment](#enrolment-a-new-host-approved-by-an-operator).

**Behind a Gateway, the Gateway's handshake admits the Agents it carries.** Mutual TLS is per hop:
the Gateway checks the Agents connecting to it against the client CA and the Server's revocation
list, and presents its own certificate to the Server. It forwards no `Authorization` header. A
Gateway that names the bootstrap CA's certificate as `[gateway.tls] bootstrap_ca_file` relays the
enrolment request of a host behind it (see
[Enrolment through a Gateway](#enrolment-through-a-gateway)).

**A certificate names its host.** The Server puts `urn:opamp-fleet:host:<id>` into every
certificate it signs: a host is minted when an operator approves an enrolment, a certificate an
operator provisioned is given one on its first renewal, and every renewal keeps it — the Client
proves with its current key which certificate it renews, through a Gateway too. A renewal of a
certificate the Server signed takes the host and the subject values from its register of the
certificates it signed, never from the certificate. A certificate the register does not hold, one
you provisioned, renews under the host derived from its issuer and serial, even when it names a
host id, and carries on its own subject values. A renewal of a
certificate whose issuer and serial the register holds under another key is refused. A Gateway
on a certificate you provisioned therefore needs its new host marked after its first renewal.
An Agent belongs to the host that first reported it, until it is forgotten or that host's last
certificate has ended: a connection with another host's certificate that reports for it is given an
`instance_uid` of its own instead. An Agent that comes back on a new connection before the Server
saw its old one end keeps its `instance_uid` when both present its host's certificate, or both
one certificate that names no host. Clones that share such a certificate and an `instance_uid`
therefore share one record. A host holds at most three valid
certificates. A Gateway carries other hosts' Agents, so mark it once its certificate names a
host. **A Gateway admits nobody until its host is marked:** only a marked host is handed the
revocation list a Gateway refuses by (see
[Revocation](#revocation-withdrawing-a-certificate)):

```console
$ curl --cacert ca.pem https://127.0.0.1:4321/api/v1/hosts
[{"host":"0192…","name":"edge-01","gateway":false,"instance_uids":["0192…","0193…"],"certificates":1,
  "subject":{"country":"","state":"","locality":"","organization":"","organizational_unit":"","organization_identifier":""},
  "approved_ms":1760000000000,
  "agents":[{"instance_uid":"0192…","client":true,"client_agent":"0192…","machine":"",…},…]}]
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d '{"gateway": true}' \
       https://127.0.0.1:4321/api/v1/hosts/0192…/gateway
```

A Gateway's certificate speaks for any Agent; behind it, fleet membership is all the Server
proves, and the Gateway's certificate may fetch the artifact offered to any Agent. A third-party
client that sends no renewal proof renews the certificate it presents, but not through a Gateway:
there the certificate presented is the Gateway's, and a request with neither a renewal proof nor
a bootstrap proof is refused, naming both. A third-party client behind a Gateway gets its next
certificate by enrolling directly or from the operator. A request with a bootstrap proof over a
member's certificate whose host is not marked as a Gateway is refused too, since a member does not
enrol, unless the proof names the certificate the connection presents: a Client on a certificate an
operator provisioned cannot tell it from a bootstrap certificate, and that request renews it.

### Hosts

A **Host** is what a client certificate of this Server names: one Client installation that
connects directly, a Gateway included. The Server writes it when an operator approves its
enrolment, with the time of the approval and the subject values of the certificate it was issued —
country (`C`), state (`ST`), locality (`L`), organization (`O`), organizational unit (`OU`) and
organization identifier. A host certificate the Server issues carries the values of the bootstrap
certificate the host enrolled with, and every renewal carries them on unchanged (see
[Bootstrap certificates](#bootstrap-certificates-issued-by-the-server)); a Host's values change
only when it enrols again. A certificate an operator provisioned with a host id makes its Host at
its first report, with the values of that certificate; its first renewal lands under a Host of its
own, derived from its issuer and serial. Each Host records how long it is valid:
the latest end of a certificate naming it that the Server issued or that the host presented, moved
forward by every issuance and every connection. Once that has passed, nobody can speak as the host
again, so a Host that is not marked as a Gateway is forgotten, and every Agent bound to it is
released for whichever host reports it next. A Gateway's Host stays until its mark is taken away,
since its certificate may be one you provisioned and the Server never saw. A Host written by an
earlier version takes the latest end the register holds for it, and stays until it next connects
when the register holds none.

Every Agent record names the Host it last arrived over: its own on a direct connection, the
Gateway's behind one. This places the Agent in the fleet view and decides which labels it inherits
(see [Labels](#labels-rollout-channels-without-touching-the-host)). It grants nothing: what a
certificate may report for and fetch is decided by the host register as above.

**The Hosts tab** of the bundled UI lists every Host: its name — the `host.name` its Client's own
Agent reports, else the host id — its subject values, whether it is a Gateway, its valid
certificates and when each ends, and how many Agents arrived over it. Marking a Gateway and revoking
a Host's valid certificates are presses on its row. Selecting a Host shows its Agents, grouped by
their Client Agent with that Client's Supervisor Agents beneath it. For a Gateway these are the
Agents behind it, grouped by the machine they report. `GET /api/v1/hosts` answers the same.

**A certificate lives 30 days by default** and is renewed at two thirds of that; a host is ejected
sooner by revoking its certificate ([Revocation](#revocation-withdrawing-a-certificate)).
An expired certificate locks a host out: a Client switched off longer than its validity enrols again
with a bootstrap certificate, or is given a new certificate by an operator.

## Enrolment: a new host, approved by an operator

Enrolment is how a fresh host obtains its first certificate without an operator signing one by
hand. It is armed by `[enrolment]`, and it needs `[client_ca]`, which signs the approved request:

```toml
[enrolment]
bootstrap_ca_file = "bootstrap-ca.pem"
bootstrap_ca_key_file = "bootstrap-ca-key.pem"
```

The **bootstrap CA** is a CA of its own, never the client CA; a bootstrap CA that shares a
certificate or a key with the client CA is refused at startup. A bootstrap certificate opens nothing
by itself. It needs an open enrolment window and an operator's approval, so one bootstrap
certificate may serve many hosts. Keep its validity short.
Without `[enrolment]` no bootstrap certificate passes the handshake.

### Bootstrap certificates, issued by the Server

With `bootstrap_ca_key_file` set, ask the Server for a bootstrap certificate, name whom it is
for, and name the password its PKCS#12 file is encrypted under. The subject takes six
attributes, each at most once; `organization` and `organizational_unit` are required, so every
Host names a customer and a site its Selectors can rely on, and the others are optional:

| Key | Attribute | Value |
| --- | --- | --- |
| `country` | `C` | two upper-case letters, an ISO 3166-1 alpha-2 code such as `AT` |
| `state` | `ST` | 1 to 64 characters without a control character |
| `locality` | `L` | likewise |
| `organization` | `O` | likewise; typically the customer |
| `organizational_unit` | `OU` | likewise; typically the site |
| `organization_identifier` | `organizationIdentifier` (2.5.4.97) | likewise, in any format; a customer or contract number, a UUID for instance |

A request without `organization`, without `organizational_unit` or without `password` is
answered `400` naming it, as is any other key. The certificate lists them in that order, the
country as a `PrintableString` and every other value as a `UTF8String`. The Server sets the common
name: the bootstrap CA's name with ` CA` turned into ` Certificate`. `validity_days` runs from 1
to 90, 10 by default, and never past the bootstrap CA's end.

#### The PKCS#12 file: `bootstrap.p12`

The `password`, 8 to 128 characters without a control character, is required, and the key is in
no answer at all. The Server makes the key, signs the certificate, puts both into one PKCS#12 file
encrypted under that password, keeps the file, and hands it out as often as it is asked, until
the certificate ends or is revoked. It keeps the certificate's serial, subject, key fingerprint
and end beside it. The answer carries the certificate and no `private_key_pem`, with
`Cache-Control: no-store`. A host or a tool that needs the pair as PEM takes it out of the file
with `opamp-fleetctl pki p12-extract` ([`pki`](tools.md#pki)).

A short password is quicker to break offline. Eight characters are out of practical reach of an
offline attack on one file, but should the file leak with a weak password, whoever opens it can
file enrolment requests while the window is open, and your approval of each request is then what
stands in the way. Choose a longer password where you can, and check each host before you approve
it. The rule applies when a certificate is issued: a file issued before opens with the password it
was issued under.

```console
$ cat request.json        # written with an editor, so the password stays out of the shell's history
{"subject": {"country": "AT", "organization": "Example Customer", "organizational_unit": "Vienna",
             "organization_identifier": "K-4711"},
 "validity_days": 14, "password": "correct horse battery staple"}
$ curl --cacert ca.pem -X POST -H 'Content-Type: application/json' -d @request.json \
       https://127.0.0.1:4321/api/v1/bootstrap-certificates
{"serial":"6723…","subject":"C=AT, O=Example Customer, OU=Vienna, organizationIdentifier=K-4711, CN=OpAMP Fleet Bootstrap Certificate",
 "not_before_ms":…,"not_after_ms":…,"certificate_pem":"-----BEGIN CERTIFICATE-----…"}
$ curl --cacert ca.pem -o bootstrap.p12 \
       https://127.0.0.1:4321/api/v1/bootstrap-certificates/6723…/p12
```

The file holds the certificate and its key and nothing else, not the server CA: a host gets
`server-ca.pem` from you as before. It is encrypted with AES-256 under a key derived from the
password (PBKDF2-HMAC-SHA-256, 600 000 iterations) and carries an HMAC-SHA-256 MAC, so OpenSSL 3
opens it with its defaults (`openssl pkcs12 -in bootstrap.p12 -info`). The Server keeps it beside
the certificate's record under `data_dir/bootstrap/`, as `<issuer>-<serial>.p12`, readable by its
own account only. **The password is kept nowhere** — not in the file's directory, not in a log, not
in the
audit — so give it to the host by another way than the file. Every download is recorded in the
audit as `enrolment.bootstrap_p12_downloaded` with the serial; a download is answered `503` while
the audit record cannot be written, and `404` for a certificate with no file, a revoked one, an
ended one, an unknown serial, or a certificate an older Server issued without a file. A
revocation removes the file before it is answered; lifting the revocation does not bring it back.

**Every host certificate issued from it carries its subject values.** Approving an enrolment
copies the six values from the bootstrap certificate the host enrolled with into the host
certificate, and every renewal carries them on unchanged, so the Host and its Agents carry them as
`fleet.host.*` (see [Hosts](#hosts)). The common name is never copied, nor anything the host's own
request names. A value fixed at issue stays until the host enrols again: put what is stable and
says whom the host belongs to into the subject, and nothing that changes. The values describe and
select; they authorize nothing. They show on every enrolment request the certificate carries, as
`bootstrap_subject` with its `bootstrap_serial`, so the approver sees whose request it is and what
the host certificate will carry. A bootstrap certificate of your own PKI whose subject breaks these
rules — an attribute twice, a value of the wrong string type or length, no organization or no
organizational unit — lists no `bootstrap_subject` but a `subject_refusal` naming the attribute:
approving it is refused `409`, so reject it and give the host a certificate that follows them. A
renewal carries the values of the certificate it renews as they are, without checking them again.
Every issuance is recorded in the audit as `enrolment.bootstrap_issued`, with `p12` saying a
file was made.

The UI's **Enrolments** tab does the same: it issues a certificate with the values you type, the
customer, the site and the password required and the country chosen from a list, and lists the
valid ones with a **Revoke** press. The password is typed twice. The row of each certificate
offers **Save bootstrap.p12** in this page and in every later one, until the certificate ends or
is revoked; the page never holds a private key. A certificate issued elsewhere offers nothing to
save.

```console
$ curl --cacert ca.pem https://127.0.0.1:4321/api/v1/bootstrap-certificates
[{"serial":"6723…","subject":"O=Example Customer, OU=Vienna, CN=OpAMP Fleet Bootstrap Certificate",
  "key_fingerprint":"…","issued_ms":…,"not_after_ms":…,"revoked":false,"p12":true}]
```

The list holds every valid bootstrap certificate the Server issued, oldest first; an ended one is
dropped, and so is every one of a bootstrap CA since replaced. Revoke one by its serial with the
authority `bootstrap`
([Revocation](#revocation-withdrawing-a-certificate)).

A revoked one stays in the list, marked revoked, until it ends. To drop it sooner, delete it —
**Delete** in its row, or:

```console
$ curl --cacert ca.pem -X DELETE https://127.0.0.1:4321/api/v1/bootstrap-certificates/6723…
```

Deleting removes the entry and any `bootstrap.p12` of it, answered `204`, and is recorded in the
audit as `enrolment.bootstrap_deleted`. **The revocation stays**: the certificate is still refused
for as long as it would be valid, and `GET /api/v1/revocations` still lists it. A request that
carries it shows *not issued here*. Only a revoked certificate is deleted; a valid one is answered
`409` — revoke it first — and an unknown serial `404`; while the audit record cannot be written,
nothing is deleted and the answer is `503`.

When issuing, the Server holds at most 10 000 valid ones, revoked ones included until they end or
are deleted, counted over every instance on one database, and answers a request beyond that
`409`. It answers `409` too while it holds no
`bootstrap_ca_key_file` or once the bootstrap CA has ended, `503` while the audit record cannot be
written, since no key is handed out unrecorded, and `400` for a subject attribute it does not know,
a value out of bounds,
`validity_days` outside 1 to 90, or a password outside 8 to 128 characters.

**The window is closed by default.** Open it for as long as you are enrolling hosts, from 1 to
86400 seconds:

```console
$ curl --cacert ca.pem -X POST -H 'Content-Type: application/json' \
       -d '{"open_for_secs": 3600}' https://127.0.0.1:4321/api/v1/enrolment/window
{"open":true,"until_ms":1790000000000}
$ curl --cacert ca.pem https://127.0.0.1:4321/api/v1/enrolment/window
$ curl --cacert ca.pem -X DELETE https://127.0.0.1:4321/api/v1/enrolment/window
```

`POST` opens the window, or moves its end to `open_for_secs` from now. `GET` says whether it is
open and until when. `DELETE` closes it early. The window's end and its pending requests — an
approved one with its certificate included — are written to `data_dir/enrolment.json` before the
act that changes them is answered, so a Server restart keeps an open window open until its end and
keeps its requests: a host whose approval it had not collected yet is handed its certificate after
the restart. A window whose end passed while the Server was down is closed when it starts. When it
closes, every enrolling connection is closed and every request expires, an approved one whose
certificate its host has not collected included; in the next window the same request waits again.
A rejected key does not expire: it is kept in `enrolment.json`, or in the database on PostgreSQL,
and its request is refused in every later window.

**While it is open, an enrolling host may send a certificate request and nothing else.** The
Server creates no Agent record for it and offers it nothing but the issued certificate. The request
waits in a queue of at most 1024, of which the requests of one bootstrap certificate hold at most
`max_pending_per_bootstrap`, 256 by default; with several instances on one database both bounds
count the queue they share. A request beyond either bound is answered
`Unavailable` and the host retries later; one beyond its bootstrap certificate's share is recorded
in the audit as `enrolment.refused` with `reason` `bootstrap_share` and the certificate's serial,
once per certificate and window. A re-sent request that already waits is never refused. The Client
keeps its pending key and re-sends the same request until it is answered.

**Match the request to the host by its fingerprint.** The enrolling Client logs the SHA-256
fingerprint of the key it generated:

```text
INFO certificate request generated; an enrolling host waits for an operator's approval key_fingerprint=3f9a…
```

The Server lists each pending request with that fingerprint as its `id`, beside its arrival time,
the peer address, and the bootstrap certificate's six subject values, fingerprint and serial. The
request's own subject is not listed: the host chose it, and nothing copies it.
The Client sends its request as soon as the Server's first answer says it signs certificates,
so the request is listed moments after the host connects:

```console
$ curl --cacert ca.pem https://127.0.0.1:4321/api/v1/enrolments
[{"id":"3f9a…","arrived_ms":1789996400000,"peer":"10.0.4.17","key_fingerprint":"3f9a…",
  "bootstrap_subject":{"country":"AT","state":"","locality":"","organization":"Example Customer",
                       "organizational_unit":"Vienna","organization_identifier":"K-4711"},
  "bootstrap_fingerprint":"…","bootstrap_serial":"6723…"}]
$ curl --cacert ca.pem -X POST https://127.0.0.1:4321/api/v1/enrolments/3f9a…/approve
$ curl --cacert ca.pem -X POST https://127.0.0.1:4321/api/v1/enrolments/3f9a…/reject
```

The UI's **Enrolments** tab shows the same queue: each request with its full key fingerprint, the
bootstrap certificate it carries — its subject values, and its serial and end when the Server
issued it — and an **Approve** and a **Reject** press on its row. Approving asks once more,
quoting the fingerprint to compare with the Client's log. The tab also says whether the window is
open, and opens and closes it.

Approving signs the request with `[client_ca]`, with the bootstrap certificate's subject values,
and offers the certificate on that host's connection. A bootstrap certificate from another PKI is
read under the same rules as one the Server issues, except that a value other than the country may
also be a `PrintableString`, as older PKIs write it; the host certificate carries it as a
`UTF8String`. An attribute that appears twice, a value of another string type or of the wrong
length, or a country that is not two upper-case letters makes the approval fail with `409` naming
the attribute, nothing is signed, and the request waits. Issue the host a bootstrap certificate
that fits, and reject the request. The host stores it as `client-cert.pem` in its state directory
and reconnects with it
as a member; from then on it renews by itself. Rejecting answers the request `BadRequest` and
closes the connection, and so is the same request answered whenever it is sent again, beyond the
window and on every instance: the rejection is of the key, it is kept, and no approval signs that
key. Nothing lifts it; a host rejected by mistake enrols with a new key, once its pending key and
request are deleted from its state directory
([the Client](client-connection.md#enrolment-the-first-certificate)).
An `id` the queue does not hold is rejected all the same, answered `204`, with the window open or
closed, and its request is refused when it arrives; an `id` that is not 64 lowercase hexadecimal
digits is answered `400`. Approving an unknown or expired id, or deciding a request already
decided, is answered `404`, and every enrolment route answers `404` while `[enrolment]` is not
configured. A bootstrap certificate that arrives while
the window is closed is answered `503`, and does not count toward the throttle.

A request whose subject or SANs name an `instance_uid` other than the host's own is answered
`BadRequest` and never enters the queue. The same holds for a renewal.

**A request proves the bootstrap certificate it rests on.** The Client adds a bootstrap proof to
its request: the certificate it enrols with, and a signature made with that certificate's key over
the key it asks to be certified. The Server checks the proof itself, that the certificate is valid
now, is not revoked, and that its key signed the request, and files the request under that
certificate: the subject values, fingerprint and serial listed are the proven certificate's. On a
direct connection the proof must name the certificate the connection presented. A request whose
proof names another certificate or does not verify, and one that carries a renewal proof beside
it, is answered `BadRequest` and never enters the queue. A request without a proof, as a
third-party OpAMP client sends it, is filed under the certificate the connection presented.

The bootstrap certificate stays in the host's `supervisor.toml`, unused once the issued pair is
stored. Approve only what you can match to a host you are setting up.

### Enrolment tokens

A provisioning tool such as cloud-init, an MDM or Ansible passes one string to a file more easily
than a PKCS#12 file and its password. An **enrolment token** is that string, `ofe1.<id>.<secret>`.
It is permission to ask, never admission: a host with it may file a certificate request, inside an
open window, and you still approve the host by its key fingerprint. One token serves a rollout: it
ends within 90 days and files at most `max_hosts` keys.

**The enrolment listener.** `[enrolment] token_listen` names its address. It serves TLS 1.3 with
the Agent plane's certificate and asks for no client certificate. It serves `/v1/opamp` over
WebSocket and plain HTTP, and every other path answers `404`. A request carries the token as
`Authorization: Bearer <token>`. Outside a window it is answered `503`. A missing, wrong, ended,
deleted or full token is answered `401`, which does not say which. Each `401`, and each `503`
outside a window, counts in the admission throttle of the peer's address, which the Agent plane
shares, and enough of them earn `429`. Hosts that keep re-sending with an ended, deleted or full
token, or outside a window, therefore throttle their address on the Agent plane too: behind one
NAT address that holds back the members there. Remove the token from such hosts' provisioning, or
open a window, before their retries add up. A header past 256 bytes is refused unread. Open the
port in the firewall to the hosts that enrol, as the Agent plane's.

**Issue a token** in the **Enrolments** tab, under *Enrolment tokens*: the six subject values of
[Bootstrap certificates](#bootstrap-certificates-issued-by-the-server), customer and site required,
the days it is valid, 1 to 90 and 10 by default, and the hosts, 1 to 1024 and 1 by default. The
tab shows the token once, with a **Copy** press. Copy it then: the Server keeps only the SHA-256
of its secret and shows it never again. **Done** removes it from the page. Through the API:

```console
$ curl --cacert ca.pem -X POST -H 'Content-Type: application/json' \
       -d '{"subject": {"organization": "Example Customer", "organizational_unit": "Vienna"},
            "validity_days": 14, "max_hosts": 20}' \
       https://127.0.0.1:4321/api/v1/enrolment-tokens
{"id":"q3Vt…","token":"ofe1.q3Vt….Xc9a…","subject":{…},"not_after":…,"max_hosts":20}
```

Write the token into a file on the host, readable by the Client's account alone, and install with
it ([Enrolling with a token](client-install.md#enrolling-with-a-token)). The Client sends it to the
enrolment listener and nowhere else, and deletes the file once it connected with its issued
certificate.

**The queue names the token.** A request by token is listed with the token's id and its subject
values, which the approval carries into the host certificate, as a bootstrap certificate's would
be: `token` and `token_subject` in `GET /api/v1/enrolments`, *Enrols with* in the tab. Its
`enrolment.queued` audit entry names the token's id. A key counts toward `max_hosts` when it enters
the queue; a rejected key still counts, and a re-sent request of a counted key is admitted.

**The list and the deletion.** The tab lists every token with its id, subject values, end, and the
keys filed of `max_hosts`, and never a secret (`GET /api/v1/enrolment-tokens`). **Delete** asks
first and deletes the token at once: the next request with it is answered `401`. Requests it filed
stay in the queue for you to decide. An ended token is listed until you delete it. Issuing and
deleting are on the audit record as `enrolment.token_issued` and `enrolment.token_deleted`, by the
token's id alone. No log line or audit entry holds a secret.

A token that leaks lets whoever holds it file requests until it ends or its hosts are used up, and
you reject those. Delete it, and issue another. A host behind a Gateway cannot enrol by token: a
Gateway admits no peer without a certificate.

### Enrolment through a Gateway

A host that reaches the Server only through a Gateway enrols through it, once the Gateway names
the public certificate of `bootstrap_ca_file` as `[gateway.tls] bootstrap_ca_file` (see
[Enrolment through a Gateway](client-gateway.md#enrolment-through-a-gateway) for its side). The
Gateway relays the host's request over its own certificate, so a request through a Gateway is a
certificate signing request with a bootstrap proof over the certificate of a host marked as a
Gateway. The Gateway relays it only when its proof embeds the very certificate the host presented
to the Gateway, so a host spends no other bootstrap certificate's share or tokens; a proof that
embeds the Gateway's own certificate, byte for byte, is the Gateway's own request and no
enrolment. The Server checks the proof itself, against the bootstrap CA of `[enrolment]` and the
revocation list, and decides the request as any enrolment: it is answered `Unavailable` without an
open window, counts against the queue and its bootstrap certificate's share, and waits for your
approval, which mints a host of its own and never the Gateway's. A proof whose certificate the
bootstrap CA did not issue directly, is no client-authentication leaf as the handshake requires
one (`clientAuth` where it names an extended key usage, not a CA), is not valid now, or is revoked,
is answered `BadRequest` and never queued.

The pending request names the Gateway's host in place of a peer address — `"gateway":"0192…"` in
`GET /api/v1/enrolments`, *via Gateway* in the **Enrolments** tab, and `gateway` in every audit
entry of it: `enrolment.queued`, `enrolment.refused`, `enrolment.approved` and
`enrolment.rejected`. The host collects its certificate in its next request after the approval,
and then reports through the Gateway as a member. The Server does not tell a Gateway whether a
window is open, so a holder of a bootstrap certificate reaches the Server through a Gateway that
trusts the bootstrap CA outside a window too; it is answered `Unavailable`, and the rate limit
bounds what that costs (see [How often a member may be heard](#how-often-a-member-may-be-heard)).

## Revocation: withdrawing a certificate

A certificate stays valid until it expires. To shut a host out sooner, revoke its certificate. The
Server refuses it from then on, on both
transports and on the package download, and closes at once every WebSocket session it admitted,
with close code `1008`. No other session is touched, and no restart is needed. A session whose
peer reads nothing, so that a send to it waits, ends at once as well, without a close frame. The
list lives in `data_dir/revocations.json` and survives a restart.

Every certificate the client CA signs is in a register, with the certificate the host presented
when it renewed. Its `key_fingerprint` is the one the request was listed and approved by:

```console
$ curl --cacert ca.pem https://127.0.0.1:4321/api/v1/certificates
[{"authority":"client","issuer":"CN=OpAMP Fleet Client CA","serial":"5c0f…",
  "subject":"CN=OpAMP Fleet Client Certificate",
  "key_fingerprint":"…","not_after_ms":1797772400000,"instance_uid":"0192…",
  "issued_ms":1789996400000,"predecessor":{"authority":"client","serial":"41ab…"},
  "host":"0192…"}]
```

Revoke a certificate by the CA that issued it — `client` for the client CA, `bootstrap` for the
bootstrap CA of `[enrolment]` — and its serial. A revocation reaches every renewal of that
certificate too, so revoking the one a host enrolled with is enough even after it renewed, and it
stays in force until the last of those renewals has expired. `GET /api/v1/bootstrap-certificates`
lists the serial of every bootstrap certificate the Server issued; colons, case and leading zeros
do not matter. A serial is at most 20 octets, 40 hex digits, as RFC 5280 allows; a longer one is
answered `400`, and a certificate with one is not admitted. A renewal
descends from the certificate its renewal proof names, through a Gateway too; a client that sends
no proof renews from the certificate its connection presented. Behind a Gateway that would be the
Gateway's certificate, with the Gateway's powers, so such a request is refused there: through a
Gateway only a renewal with a proof is signed. A revoked certificate's proof renews nothing.

```console
$ curl --cacert ca.pem -X POST -H 'Content-Type: application/json' \
       -d '{"certificate": {"authority": "client", "serial": "5c0f…"}}' \
       https://127.0.0.1:4321/api/v1/revocations
{"id":"9d2e…","kind":"certificate","revoked_ms":1790000000000,
 "certificate":{"authority":"client","serial":"5c0f…"}}
```

There is no credential to revoke. A request naming `"credential"` is answered `400`, naming the
field and saying that the Agent plane admits by client certificate alone. A credential entry
`revocations.json` holds is dropped when the list is loaded, with one log line giving the number
dropped, and the list is written back without it.

`GET /api/v1/revocations` lists every entry, and `DELETE /api/v1/revocations/<id>` lifts one; the
next connection is admitted again. The list holds at most 100 000 entries; an entry for a
certificate the register held is dropped once neither that certificate nor any renewal of it is
valid. The register holds at most 100 000 certificates and at most 10 000 in one renewal chain,
and keeps the last 1 000 places for enrolments.

Every WebSocket session also ends when the certificate that admitted it expires, with `1008` and
the reason `certificate expired`, or without a close frame while a send to its peer waits. A
Client renews at two thirds of the life and reconnects with the new certificate, so a healthy
fleet never sees this.

Behind a Gateway the Server sees the Gateway's certificate, not the Agent's, so the Gateway refuses
for it. Every host marked as a Gateway fetches the revoked certificates of the client CA from
`GET /v1/gateway/revocations` on the Agent plane every 30 seconds, renewals already resolved, and
refuses a downstream peer whose certificate is on it with `401`, closing its sessions with `1008`
and the reason `revoked`. A revocation therefore reaches a gatewayed Agent within about 30
seconds. A Gateway that has held no list younger than 300 seconds — its Server unreachable, or its
host not marked — answers every downstream peer `503` and closes their sessions with the reason
`revocation list stale`. Revoking the Gateway's own certificate ends every Agent it carries.

## The audit record

Every security decision leaves one entry in the audit record — in `data_dir/audit/` on the
filesystem store, in the database on PostgreSQL: each admission and refusal on the
Agent plane, each refused operator sign-in, each enrolment request, approval and rejection, each
certificate issued, each revocation and the session it ended, each request for the Gateways'
revocation list from a host not marked as a Gateway, each download a host may not fetch, each
operator act with the operator's name, each package an Agent reports installed or failed, and the
end of each command an Agent reports. A
plain-HTTP Agent's admission is recorded once an hour per address and certificate, a WebSocket
session every time. No line holds a secret in any form — an `Authorization` value is never
written, not even as a hash, whether an operator presented it or an Agent sent it unasked — nor a
key or a CSR body.

```console
$ tail -n1 /var/lib/opamp-fleet-server/audit/audit-1.jsonl
{"event":"revocation.revoked","id":"9d2e…","kind":"certificate","authority":"client",
 "serial":"5c0f…","outcome":"revoked","prev":"41b7…","seq":5113,"time":"2026-10-04T09:12:44Z"}
$ server audit-verify /var/lib/opamp-fleet-server/audit
5113 entries in 1 files, the chain holds
```

`audit-verify` also checks the record of a running Server, which may write a line or delete an old
file as the command reads. Where the chain breaks, the command therefore reads the record once more
before it reports the break. If it still names the last line of a running Server's record, run it
again: only a break that stays is one.

Each line carries the SHA-256 of the line before it, so a line edited or removed afterwards breaks
the chain where it happened; `audit-verify` names the first entry that does not follow. A crash
mid-write leaves a torn last line; the next start keeps it and first writes `audit.chain_broken`,
which chains on from it and names as `last_whole` the hash of the last whole entry before it. A
crash during that repair leaves a second torn line, and the start after it writes one
`audit.chain_broken` for both, linked to the last whole entry before them. `audit-verify` takes such
a repair as holding when `last_whole` matches. A torn line still at the end, one no
`audit.chain_broken` follows, a `last_whole` that names another entry, and a line with bytes that
are not UTF-8 anywhere but in a character cut short at its end fail. A repair of one torn line that
names no `last_whole` holds, and `audit-verify` names it as a repair without a link: the entries
before it are not bound by those after it, so check them against a copy taken earlier. Against an
intruder on the Server host the chain only helps with a copy taken before, so ship the directory off
the host. The record also goes to the Server's log under the target `audit`.

The Server takes no decision whose entry it cannot queue: when the record cannot be written — a
full disk, a failed device — or its queue of 10 000 entries is full, it admits no Agent and runs
no operator act, answering `503`, until it can. An operator act is recorded before it runs, as
`operator.act` with its method and path. The acts a restore repeats also hold a place in the
queue before they run, and are not made, answering `503`, where none is free: a revocation, a
Gateway mark set or cleared, a floor set, a request rejected, and the enrolment window closed.
Once made, the act writes its entry into that place: `revocation.revoked` names the certificate
by `authority` and `serial`, `host.gateway` the host and, as `gateway`, whether it is marked,
`package_floor.set` the Agent type and version. Where the store answered an error and may have
made it all the same, the entry has the outcome `unknown`; a window closed is closed on the
instance whatever its store answers, and its entry says `closed`. An orderly shutdown gives no
place once it begins to close the record, and waits up to its five seconds for those held. The
entry that says what another act did follows the act, and is dropped where the queue is full or
the record cannot be written by then; each of them grants trust, so a restore that misses it
errs toward withdrawing. On the filesystem store an entry in the queue is still lost when the
write it goes into fails, a held place's as well. The next entry that is written counts
what was dropped or lost as `unrecorded_before`. A certificate
request in that time is answered `Unavailable` with a time to retry, and the
Agent asks again. Refusals past ten a second from one address are counted into one line, not
dropped.
A connection the Server ended because its peer took what was written below the floor counts as
such a refusal. It is recorded as `write.stalled` with the outcome `cut`. The entry names the
peer's address, the `plane`, and as `write` whether a `response` or a `websocket` send stalled. On
the Agent plane it names the `host`, or the certificate's `serial` and the CA's role as
`authority`.
The end of a command an Agent reports is recorded once as `command.outcome`, with the outcome
`completed`, `failed` or `unsupported`, the Agent's `instance_uid`, the `command`, its
`command_id`, and the Agent's `error` where it gave one.
Every signature made with a key on the [token](#ca-keys-on-a-pkcs11-token) writes
`pkcs11.signed`, beside the entry of the decision that asked for it: the key's `key_label`, the
certificate's `issuer` and `serial`, and the `use_case` — `renewal`, `enrolment_approval`,
`member_csr` or `bootstrap_issue`. Its place in the record is held before the token is asked, so
the token signs nothing the record cannot take. A Server on a software token writes
`pkcs11.software_token` at every start.
The `[audit]` keys:

| Key | Default | Meaning |
|---|---|---|
| `max_file_bytes` | `67108864` (64 MiB) | With `[database] store = "fs"` alone: a file reaching this size is closed and the next one started. At least 1. |
| `keep_files` | `16` | With `[database] store = "fs"` alone: how many files are kept; the oldest past it is deleted. At least 1. |
| `retain_days` | `365` | With `[database] store = "postgres"` alone: how many days an entry is kept before it is pruned, from 1 to 36 500. |
| `key_label` | none | The label of the audit key on the `[pkcs11]` token, which signs the heads of the record's chains ([Signed checkpoints](#signed-checkpoints-of-the-chain-heads)). Every instance on one database names the same one, or none. |

A key of one record store set beside the other stops the Server at startup, naming the key.
`[audit.export]` is described [below](#exporting-the-record).

### Exporting the record

A chain shows a rewrite only against a copy the Server cannot reach. `[audit.export]` sends every
entry, once the store has written it, as an OTLP log record to a receiver of your own, such as an
OpenTelemetry Collector that forwards it to write-once storage. It is off by default: without the
section the Server opens no such connection, whatever `OTEL_*` variables its environment holds.

```toml
[audit.export]
endpoint = "https://collector.example:4318/v1/logs"
ca_file = "/etc/opamp-fleet/collector-root.pem"
```

| Key | Default | Meaning |
|---|---|---|
| `endpoint` | — | Required. The full OTLP/HTTP URL of the logs, its path included: the Server appends no `/v1/logs`. `https://`, or `http://` to `127.0.0.1` or `::1` alone; any other fails startup naming the section. |
| `ca_file` | unset | One PEM root for a receiver whose certificate no public root signs. |

The connection is TLS 1.3 on the public roots and `ca_file`, follows no redirect, and takes no
proxy. The Server presents no credential to the receiver: a request carries no header but
`Content-Type` and `Content-Encoding`, and no `OTEL_EXPORTER_OTLP_*` variable changes its
protocol, headers, compression or timeout. Each record's body is the line exactly as the store
holds it, with its `seq`, `time` and `prev`, so the receiver's copy can be checked link by link;
its attribute `audit.event` names the event, and its resource's `service.name` is
`opamp-fleet-server`. On PostgreSQL an entry held to try again after its lease lapsed is exported
once it is written into the next chain, and `audit.chain_opened` and the closing of a lapsed chain
are exported as well.

A receiver that is down or slow never holds up a decision. The export keeps up to 2048 entries
waiting and sends a batch it could not deliver again, until the receiver takes it. An entry that
finds the queue full is dropped and counted: the record says how many as `audit.export_dropped`
with `count`, about once a minute while any were dropped, and once more at shutdown. At shutdown
the export has five seconds after the record closes to deliver what is still waiting. What it
drops after the last count, and what is still waiting when the five seconds run out, reaches
neither the receiver nor a count in the record: the Server logs both numbers at `error`, and the
receiver sees a gap in `seq`.

### The audit record on PostgreSQL

On PostgreSQL the record is one chain per lease: each instance opens a chain of its own with each
lease it takes, named by the lease's instance id, and every entry names its chain. Its first entry
is `audit.chain_opened` with the host. An orderly shutdown closes the chain with
`audit.chain_closed`, `reason` `shutdown`, before the lease is released; when it cannot, the lease
is left to lapse. A closing write whose answer was lost is read back, and the lease is released
when the chain holds its closing entry. After the close the instance records nothing more: a
decision taken then is refused, and the shutdown logs at `error` how many went unrecorded. An
instance that takes over a lapsed lease — at its own start, or at any renewal — closes that lease's
chain with `reason` `lease_lapsed` and `closed_by` its own chain, and from then on the database
refuses the dead chain an entry. The live lease of an instance that had to be alone and whose
process is gone is taken over the same way before it lapses, with `reason` `holder_gone`.
Decisions an instance queued under a lease that lapsed before they were written go into the chain
of its next lease, each with `taken_under` naming the old chain; none is lost. A decision taken
while the instance held no lease, its lease lapsed by its clock and no new one taken yet, carries
`taken_under` `none` in whichever chain it is written into. Several chains are therefore no gap:
there is at least one per start.

```console
$ server-ha audit-verify --config /etc/opamp-fleet/server.toml \
    --archive /var/lib/opamp-fleet/fleet-data/audit
chain 6c1e…-9b0a on fleet-1: 812 entries, closed
chain 0d93…-41f2 on fleet-2: 5113 entries, open — its last entry is 5113 admission.admitted at 2026-11-01T09:12:44Z
the archive /var/lib/opamp-fleet/fleet-data/audit holds, and ends on entry 2047, the predecessor chain 6c1e…-9b0a names
2 chains, 1 open: the record holds
```

`audit-verify --config` reads the database with the Server's own credentials and changes nothing. It
walks every chain in `seq` order, lists each open one with its last entry — the chain of a lease
that is held, or of one that lapsed and no instance has taken over yet — and names the chain and the
first entry that fails, exiting non-zero: an entry altered or removed, entries missing from the end
of a closed chain, or an entry after its close. Without `--archive` it reports the predecessor as
not checked; an archive the database records that no chain names fails, and so does a chain that
names a predecessor while the database records no archive. Removing a whole chain together with its
record is not detected by the chains alone. Nor is a cut made with pruning: whoever can write to
the database can append one `audit.pruned` with a correct hash to an open chain and delete the head
of any chain up to the entry it names, young entries included, and the chains still hold. Only an
`audit.pruned` in a chain that itself holds links another or carries the predecessor on. A record
that holds shows that what is left is linked, not that nothing younger than `retain_days` was
removed. The [signed checkpoints](#signed-checkpoints-of-the-chain-heads) detect both: against
them, an `audit.pruned` counts only where a head a checkpoint signed after it is still there with
the hash the checkpoint names.

The record goes back `[audit] retain_days` (365 by default, at most 36 500). At its start and once a
day after, each instance removes from its own chain the entries the database stored more than that
many days ago, as far as every entry from the chain's start is that old; one instance at a time,
whichever holds the prune lock, does the same for every closed chain, and another that finds the
lock held leaves them to the next day. A chain that is still open because no instance took over its
lapsed lease is pruned once it is closed. A chain with a gap where the prune would cut it is left
whole and warned about, naming it, at every prune until the record is repaired. Before anything
goes, the instance writes an `audit.pruned` into its own chain for each chain it prunes, naming it
as `pruned_chain` with the `seq` and hash of the last entry removed (`last_seq`, `last_hash`);
`audit-verify --config` checks that what is left of each chain begins right after that entry. A
closed chain with no entries left keeps its record, listed as `0 entries, closed`, and its closing
hash must be one an `audit.pruned` names. An `audit.pruned` is pruned in its turn: the prune that
removes one records the links still needed again, and carries on the archive's predecessor once the
first chain's `audit.chain_opened` is gone. A prune runs in rounds of at most 100 000 entries, one
right after the other until nothing old is left, so a large record, such as the first prune after an
upgrade, drains in one go. Each round deletes from all its chains in one transaction, in batches of
a few thousand entries, and writes its own `audit.pruned` entries first, so a round that stops
part-way deletes nothing and the record verifies after every round. A round that does not end within
five minutes is rolled back, the prune stops with `cannot prune the audit record` in the log, and
the next start or day goes on from there. A day is 24 hours, whatever the database's time zone. A
Server before 0.8.0 does not know `audit.pruned`, and its `audit-verify --config` reports every
pruned chain as broken.

A Server that was on PostgreSQL before 0.8.0 kept its audit record in files under
`data_dir/audit/`. At its first start, before the database holds any chain or archive, it records
the last entry of those files as the archive, as `server-ha migrate-to-postgres` does, and the first
chain names it as its `predecessor`: check the link with `--archive <data_dir>/audit`. An empty or
missing `audit/` records nothing, and an instance without a `data_dir` has nothing to link. An
`audit/` whose chain breaks or that ends in a torn line stops the start, naming the file. Once the
database holds a chain, no start reads `audit/` again.

So when you upgrade, start the Server that holds the old `data_dir` first, and alone, and only
then the other instances. Whichever instance takes the first lease links its own `audit/`: one on
a new host, or one without a `data_dir`, links nothing, and the old record is then never named; a
copied or restored `data_dir` links the copy.

### Signed checkpoints of the chain heads

A chain shows an entry changed or removed in its middle, but whoever can write the store can cut a
chain's tail, remove a whole chain with its record, or rewrite a chain from any point on with fresh
hashes. With `[audit] key_label` naming the audit key on the [token](#ca-keys-on-a-pkcs11-token),
the Server signs, at its start, about once a minute after and at an orderly shutdown, a checkpoint
that names the head of every chain: the entry `audit.checkpoint`, written into the signing
instance's own chain. Whoever holds the store but not the token cannot sign one. A checkpoint
carries:

- `checkpoint_seq`, a number from 1 across the whole record, and `checkpoint_prev`, the hash of
  the checkpoint before it;
- `heads`: for each open chain, and each closed chain no checkpoint named closed yet, its `chain`
  (`fs` on the filesystem store), the `seq` and hash of its last entry, and whether it is
  `closed`. A chain named closed once is not named again;
- `key`: the audit key's `label` and the SHA-256 of its public half;
- `sig`: the token's ECDSA P-256 signature over the line without `sig`.

A checkpoint is skipped while no chain grew. No `pkcs11.signed` is written beside it: the
checkpoint is its own signature's entry. Signing never holds up a decision. The Server waits up to
2 seconds for the token's signature, while decisions keep queueing. A token that refuses to sign,
or does not sign in time, leaves `audit.checkpoint_failed` with the `error` (`timeout` for the
second), logged at `error`, and the next minute signs afresh. Decisions go on, and the chains stay
the record.

On PostgreSQL one instance signs at a time: the one that holds a lock on a database session of its
own, beside the pool. It checks that session every minute, and signs only while its lease is live.
When that session ends, the next instance that tries takes the lock over. Both ends of the session
count it dead after about 30 seconds without an answer: TCP keepalives after 10 seconds idle, every
5 seconds, 3 unanswered, and a TCP user timeout of 30 seconds. So the lock of a signer cut off from
the database passes on within about 30 seconds. The database holds at
most one checkpoint per number, and takes one only while it follows the newest. A second instance
that signed the same number writes `audit.checkpoint_failed`, so the checkpoints never fork. A
checkpoint is rotated and pruned with the record: an `audit.rotated` or `audit.pruned` that removes
checkpoints names the last one as `checkpoint_seq` and `checkpoint_hash`. A prune removes no
checkpoint while an older one is still held in a chain it does not prune, so the checkpoints left
always follow each other. Nor does it remove the checkpoint that named a closed chain closed
while that chain still holds entries, as no later checkpoint names it. A prune repeats its rounds
until one frees nothing more, so the chains an instance prunes, its own and, with the prune lock,
the closed ones, drain in one prune. After the signing passed between instances that both still
run, the checkpoints sit in both instances' chains, and each instance prunes its own chain at its
own time of day. The entries around the newer checkpoints may then outlive `retain_days` by up to
a day for each such change since the oldest checkpoint left.

`server pki status` prints the audit key's label, its public half as PEM and the SHA-256 the
checkpoints carry. Keep that PEM where the Server cannot rewrite it, and check the record against
it:

```console
$ server audit-verify /var/lib/opamp-fleet-server/audit --audit-key audit-key.pem
5113 entries in 1 files, the chain holds
2871 checkpoints, the newest 2871 of 2026-11-08T09:12:00Z signed by the key "audit"
checkpoint: {"checkpoint_prev":"8f0c…","checkpoint_seq":2871,"event":"audit.checkpoint",…}
$ server-ha audit-verify --config /etc/opamp-fleet/server.toml \
    --audit-key audit-key.pem --since saved-checkpoint
```

With `--audit-key`, on the files and with `--config` alike, `audit-verify` also checks:

- that each checkpoint's signature verifies against the key and names it;
- that the checkpoints follow each other by number and hash. The first one left follows the last
  one a rotation or prune removed, or is checkpoint 1;
- that every head any checkpoint names, not only the newest one's, is there: its chain reaches
  the `seq` named and has the named hash there, unless a rotation or prune removed it. A chain
  whose first entries are gone begins right after the last entry a rotation or prune names;
- that no entry was written more than three minutes after the newest checkpoint with no
  `audit.checkpoint_failed` between: a running signer would have covered it.

Only a signed removal counts. An `audit.rotated` or `audit.pruned` is honoured only where a
checkpoint signed after it names a head of its chain at or past it, and that head is still there
with the hash the checkpoint names: the chain's links from the removal to the head then show the
removal was there when the head was signed. One written after the newest checkpoint, or placed
inside a run that was cut, is listed as not honoured, so whoever can write the store cannot
explain away a removal by adding the entry that would. A rotation or prune is covered by the next
checkpoint, within a minute; `audit-verify` run in that minute names what it removed.

A Server older than the checkpoints, such as 0.8.x, does not know them. An instance that signs
refuses to start beside one, but nothing stops an older instance starting beside instances that
sign, or after a downgrade. Its prunes neither hold back from checkpoints nor name those they
remove. `audit-verify --audit-key` then fails until a prune by a current Server removes a later
checkpoint and names it, and a closed chain whose naming checkpoint the older Server pruned is no
longer named by any checkpoint. Do not run an older Server on a database whose record holds
checkpoints.

On the filesystem store, a repair without a link, which only an older release writes, binds
nothing before it to the checkpoints after it either: `audit-verify` names such a repair, and the
entries before it are to be checked against a copy taken earlier.

A record without any checkpoint fails, so one whose checkpoints were removed whole does not pass
as one that never had them. `audit-verify` names each failure by chain, entry and checkpoint, and
exits non-zero. It prints the newest checkpoint after `checkpoint: `. Save that line where the
Server cannot reach it, as the log copy and the export are, and give it as `--since <file>` next
time. The record must then still hold that checkpoint unchanged and go on from it, which also
detects a cut of the newest checkpoints together with their entries. A saved checkpoint that
rotation or pruning removed last is matched against the hash its removal names. One older than
that is reported as no longer held. Without `--audit-key`, `audit-verify` checks the chains alone
and says that it checked no signature.

Without `[audit] key_label` no checkpoint is written, and the Server logs at startup, at `warn`,
that the heads of the audit record are not signed. There is no key file for the audit key: a key
that whoever can rewrite the record can also read would sign the rewrite. What was written after
the newest checkpoint, up to a minute, is protected by the chain alone. A compromised Server can
have the token sign whatever it wrote; the export and the log copy show that afterwards.

## Configurations: what the fleet runs

A **Configuration** is content: a name, a body of text, the **Agent type** it is written for, and
an optional **role**. It has no Selector and is never rolled out by itself — a
[Deployment](#packages-and-deployments-distributing-software) holds it, and the Deployment's
Selector aims it. One Configuration may sit in several Deployments.

**Names** become file names here, config-map keys on the wire, and entry files on every Client
— including Windows ones. The grammar is therefore narrow: 1–32 characters, lowercase letters,
digits, and `-`, not starting or ending with `-`, and not a Windows reserved device name (`con`,
`nul`, `com1`, …).

**Saving never distributes**. `PUT` stores the Configuration and reaches nobody. A body naming a
`selector` is refused `400`: aim it by putting it into a Deployment. Distribution is the
Deployment's **rollout act** — `POST /api/v1/deployments/{name}/rollout` for every Agent it
claims, or the per-Agent press on the fleet view. Either act pins a snapshot: the Agent keeps
exactly the revision it was rolled out, so a later edit changes nothing anywhere — the fleet view
shows the newer save *waiting* per Agent — until the next act. An Agent that connects (or is
labelled into a Deployment) after the act waits the same way: nothing is distributed by
enrolment, by a Deployment edit, or by a label move.

**Nothing in use can be deleted**: deleting a Configuration that any Agent's assignment pins is
refused `409`, and the answer says how many Agents pin it. Roll those Agents out through a
Deployment that no longer holds it — they apply their config map without the entry — or forget
them, and then delete it. A deleted Configuration leaves every Deployment that held it.

**The type decides which Agents of the Deployment receive it**. `service_name` is required, and
must equal the `service.name` the Agent reports — compared raw. A `PUT` without it is refused
`400`, and a stored Configuration without it stops the Server at startup, naming the file. An
Agent that reports no `service.name` receives no Configuration. Content for several Agent types,
a certificate bundle for instance, is one Configuration per type. That is how one Deployment
serves several Agent types.

The examples on this page call the Operator plane on the loopback, over TLS. `--cacert ca.pem`
names the CA that signed the Server's certificate. Off the loopback, add the
[`[rest.auth]`](#the-operator-plane-restauth) credential with `-u`.

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' \
       -d '{"service_name": "otelcol-contrib", "body": "receivers: {}"}' \
       https://127.0.0.1:4321/api/v1/configurations/contrib-base
$ curl --cacert ca.pem -X PUT https://127.0.0.1:4321/api/v1/deployments/stable/configurations/contrib-base
$ curl --cacert ca.pem -X POST https://127.0.0.1:4321/api/v1/deployments/stable/rollout
```

**A Deployment may hold several Configurations.** An Agent receives every one that fits its type,
as named entries in one config map, and merges them itself. An Agent in no Deployment is offered
nothing and keeps running what it already runs — the Server never blanks an Agent by omission.

**The role marks content that is not configuration**. `role: "supplementary"` means the
Managed Process reads this content *by path* — a rule file, a lookup table — so the Client writes it
into the configuration directory under its own name but never passes it to the process as
configuration. An unset role means top-level configuration, which is what every Configuration was
before the option existed. Any other non-empty value travels to the Agent verbatim and is treated
like `supplementary`.

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' \
       -d '{"service_name": "otelcol-contrib", "body": "rules: []", "role": "supplementary"}' \
       https://127.0.0.1:4321/api/v1/configurations/ruleset
```

**Nothing is sent twice.** The Server composes the entries an Agent was **rolled out**, hashes
them, and compares that hash to what the Agent reports. Equal hashes mean nothing crosses the
wire. This is why repeating a rollout act with unchanged content is free, why a press that changed
only a Configuration sends no package offer (and the reverse), and why a role change *does* reach
the fleet once rolled out: the role is part of the hash.

**How a change travels.** The rollout act is the moment it starts — over WebSocket the Server
pushes it within a second; over plain HTTP it rides the Agent's next poll. The Agent then reports
the configuration back as applied or failed, with the hash it applied — visible on the Agent's
row as `remote_config_status`, `remote_config_error`, and `in_sync`.

**The fleet view shows what waits.** Per Agent, `GET /api/v1/agents` answers what is rolled out
to it (`assigned_deployment`, `assigned_configurations`, `assigned_package`) and what the next
press of its Deployment would change (`pending_configurations`, `pending_packages`, each with a
`change`: `new`, `update` — a newer save or version — `remove` — the Deployment no longer
releases it to this Agent, and the press applies the smaller set — or `kept` — the Deployment
releases nothing to this Agent any more, so the press leaves it with no assignment and it keeps
running what it runs). `pending_deployment` names the Deployment the press releases through when
the assignment names another one, even where the content stays the same. The Server never acts on
the waiting list by itself; the per-Agent
rollout (`POST /api/v1/agents/{instance_uid}/rollout`, with an empty body or
`{"deployment": "…"}` naming the Deployment that claims the Agent) is the operator's press.

## Packages and Deployments: distributing software

The Packages live in `data_dir/packages/` and their artifacts in `data_dir/blobs/` or the bucket
of [`[blobs]`](#blobs); the Server
declares the capability only while the store holds a Package. Two objects, and the split is the
whole of the model:

- A **Package** is *what* an Agent type runs at a version. Its identity is the **Agent type and
  the version**, the version a SemVer 2.0.0 version, and it holds one entry per platform — the Linux
  build, the macOS builds, the
  Windows build — each an uploaded artifact with its SHA-256 and the operator's **signature**.
  Nothing else: no name of its own, no Selector. It aims at nobody and is never rolled out.
- A **Deployment** is *where that goes*. A name, the **channel** it aims at, one Package per Agent
  type, and any number of [Configurations](#configurations-what-the-fleet-runs). It is the only
  thing that is rolled out, and one press releases its Packages and its Configurations together.

An Agent belongs to **at most one Deployment**. Two matching the same Agent is a conflict: that
Agent is offered nothing new — no Package and no Configuration — and the fleet view says so on its
row in `package_conflict`. There
is no most-specific-wins and no newest-wins — a rule that decides which artifact a host gets by
comparing every stored object against every other is a rule nobody can evaluate by looking at
anything.

### Channels are a partition, not a default

**A Selector is equality and cannot say "not".** "Everyone except the canary hosts" is not a
writable Selector, so disjoint channels come from *membership*: an attribute every Agent carries.

**The Server prescribes no key.** There is no reserved word and no special handling anywhere — a
Selector is equality over whatever the Agent reports, and the key is one you invent. What follows
are examples, not a schema.

```console
# at provisioning, in the host's supervisor.toml
[attributes]
channel = "stable"

# or from here, without touching the host
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d '{"labels": {"channel": "beta"}}' \
       https://127.0.0.1:4321/api/v1/agents/<uid>/labels
```

Which key you pick is a decision about *what the partition means*, and three shapes cover most
fleets:

| key | what it says about the host | how a release moves |
|---|---|---|
| `channel` | which stream of versions it follows — `stable`, `beta`, `nightly` | you change **what the channel carries**; the hosts stay where they are |
| `region` | where it runs — `eu-central`, `us-east` | a release follows the sun, one region at a time; or a version stays pinned where a jurisdiction requires it |
| `tenant` | whose it is — `acme`, `globex` | one customer's software moves on that customer's schedule, independently of everyone else's |

`channel` is the one to reach for when the partition is about *release risk*, which is the ordinary
case: a host subscribes to `stable` and stays there for years, while the Deployment named `stable`
is given one version after another. `region` and `tenant` describe the host instead of its
appetite, and both compose — a fleet can carry all three and aim a Deployment at
`{"tenant": "acme", "channel": "stable"}`, which is two equality pairs and needs nothing new.

What they have in common is the reason they work: each names a **property of the host**. A key that
named the Deployment instead — `deployment = "contrib"` — would put the same fact in two places, so
re-aiming a channel would mean editing every host in it. The Selector exists to avoid exactly that.

**A Deployment's Selector may not be empty** — an empty one matches every Agent, so it would
collide with every other channel the moment a second one exists, and it is what a forgotten field
looks like. The price is stated plainly: **there is no "roll out to everyone" any more.** A
fleet-wide delivery needs every Agent to carry the same value, and a freshly enrolled host
belongs to no Deployment until it is labelled. That host shows on the fleet view with no
deployment, which is the ordinary state after an enrolment and not a fault.

### Create the Package, upload its entries, sign them

The identity is the path. The Agent type is compared **raw** against the `service.name` the Agents
report — there is no canonical set of Agent types, so spell it exactly as they do. The create body
has no writable field; `{}` is the whole of it.

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d '{}' \
       https://127.0.0.1:4321/api/v1/packages/otelcol-contrib/0.109.0
$ curl --cacert ca.pem -X PUT --data-binary @otelcol-contrib_0.109.0_linux_amd64.tar.gz \
       "https://127.0.0.1:4321/api/v1/packages/otelcol-contrib/0.109.0/entries/linux/amd64"
```

Platform spellings are accepted and stored canonically, so the tokens off an upstream release's
file name work as they are: `macos` and `osx` mean `darwin`, `x86_64` and `x64` mean `amd64`,
`aarch64` means `arm64`, and `arm` and `armv7` mean `arm32`, the 32-bit ARM build; `armv6` is
not folded, since an ARMv7 build does not run on it. An `os`/`arch` this Server has never heard of
is stored as given rather than refused — the fleet may run a system nobody here anticipated.

An entry an older Server stored under a spelling this one folds, such as `linux/arm`, is served
under the folded platform, but it cannot be removed or signed on its own, and of two such
spellings in one Package only one is served: the one stored under the folded spelling, else the
first in order. The Server names each such entry in its log at startup. Delete the Package and
upload it again, and its entries are stored under the folded spelling.

**Every artifact is uploaded.** The Server holds what it offers and sends no request for a package
anywhere; a Client fetches from its own Server's origin alone (see
[the Client](client-packages.md#where-a-download-may-come-from)).

**Sign each entry** on its own route, with the hex signature `opamp-fleetctl package sign` prints:

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d "{\"signature\": \"$sig\"}" \
       https://127.0.0.1:4321/api/v1/packages/otelcol-contrib/0.109.0/entries/linux/amd64/signature
```

**The signature belongs to the entry.** What it covers — the Agent type, the version and the
artifact's SHA-256 — names no Deployment, so one signature serves every Deployment that holds the
Package. **The Server never offers an unsigned entry**: an entry without one is no candidate, and
the fleet view says the signature is missing. A signature for an entry that does not exist is
`404`, an empty or malformed one `400`. Uploading new bytes to an entry removes its signature,
because it covered the old hash. Supplying a signature on the artifact upload instead answers `400`
naming the route that takes it.

Each entry reports its `signature_state`: `missing`; `valid` or `invalid` when `[packages]
verification_key` is set; `unchecked` when it is not. An `invalid` one is stored, offered, and
shown on the Packages tab as a warning — **the Server only reports**, and each Client's own check
decides. A Client with the right key refuses that artifact, so the warning is the moment to sign
the entry again.

Beside it, each entry reports its `signature_ml_dsa_state` with the same four values: `missing`
without an ML-DSA-65 signature, `valid` or `invalid` when `[packages] verification_key_ml_dsa` is
set, `unchecked` when it is not. An ML-DSA-65 signature over other bytes than the entry holds is
`invalid`, and a Client with both keys refuses that artifact. The Packages tab shows both states.

A Package is one file, `data_dir/packages/<agent type>@<version>.json`, naming each entry's
artifact by its SHA-256; the bytes are `data_dir/blobs/<sha256>`. Two entries with identical bytes
share one blob, and a blob goes when the last entry naming it does. Every blob is hashed again at
startup, and one whose content does not match its name **fails the start naming it**, as does a
file in either directory this Server did not write — a store left over from an older layout would
otherwise open successfully and empty, which reads as "nothing uploaded yet".

A Package that no Deployment holds reaches nobody, and the package list says so — `in no
deployment` in the UI, an empty `deployments` array in the API. That is the state a Selector
matching no one used to be.

### A floor keeps every older build off the fleet

A signature never expires, so every build you once signed stays installable on a host that has not
run a higher version of its type — a long-ago `2.0.0-rc.1` while the fleet runs `1.9.4`. To keep
every build of a type below a version off the fleet, sign a **floor** with
`opamp-fleetctl package floor` ([the tools](tools.md#keeping-old-builds-off-the-fleet)) and store
it:

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' \
       -d "{\"version\": \"3.0.0\", \"signature\": \"$sig\"}" \
       https://127.0.0.1:4321/api/v1/package-floors/otelcol-contrib
$ curl --cacert ca.pem https://127.0.0.1:4321/api/v1/package-floors
$ curl --cacert ca.pem -X DELETE https://127.0.0.1:4321/api/v1/package-floors/otelcol-contrib
```

The Server keeps one floor per Agent type — in `data_dir/package-floors.json`, or in the database
— and serves all of them on the Agent plane at `GET /v1/package-floors` to every member, behind the
admission of `/v1/opamp`; a Gateway hands them on to the hosts behind it. Each Client verifies them
against its own `[packages] verification_key`, keeps the highest per type, and refuses any offer
below it, its own update included ([the Client](client-packages.md#a-signed-floor)).

- **A floor is raised, or removed and set anew.** A `PUT` whose version orders below the stored
  floor of its type is `409`; a version that is not SemVer, or a signature that is not 64 bytes of
  hex, is `400`.
- **The Server only reports.** With `[packages] verification_key` set, a floor is answered `valid`
  or `invalid` in its `signature_state`, and stored either way; each Client's check decides. With
  `[packages] verification_key_ml_dsa` set, its `signature_ml_dsa_state` is answered the same way;
  it is `missing` for a floor without an ML-DSA-65 signature.
- **`DELETE` only stops serving it.** A Client that has kept a floor keeps it; only its host lowers
  it. A floor set too high is therefore lowered host by host — or, needing no host access, by
  publishing the old content as a new, greater version.
- Every `PUT` and `DELETE` is recorded in the audit record as the operator's act, with its
  answer; one that changes a floor adds `package_floor.set` or `package_floor.removed`.

### Put it in a channel, roll it out

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' -d '{"selector": {"channel": "beta"}}' \
       https://127.0.0.1:4321/api/v1/deployments/beta
$ curl --cacert ca.pem -X PUT https://127.0.0.1:4321/api/v1/deployments/canary/packages/otelcol-contrib/0.109.0
$ curl --cacert ca.pem -X POST https://127.0.0.1:4321/api/v1/deployments/canary/rollout
```

**Nothing is offered before that last line.** Everything above stores; the **rollout act** is the
only thing that distributes, for the Package and the channel's Configurations alike. The press
replaces each Agent's assignment with one release: the Package the channel holds for its type,
when that is an upgrade, and every Configuration that fits its type, at its saved revision. A
Package the press cannot move — the Agent already runs it, or it would move it backwards — stays
pinned as it is. Five platforms' artifacts can be
uploaded, signed, put in a channel and then released together, and the window in which a
half-described release is already reaching the fleet does not exist. An Agent that enrols — or is
labelled into the channel — later waits, marked pending on its fleet row, for an act of its own.

**A channel holds at most one Package per Agent type**, because an Agent has one binary to replace.
A
second is refused `409` naming the one in the way; `?replace=true` is how you say you mean to swap
the version the channel runs. Adding the same one again is the same request arriving twice and
succeeds.

A rollout of a Deployment holding no Package and no Configuration is refused `409`, and so is one
holding a Package with an unsigned entry — naming each such Package and the platforms it is
unsigned for — and nothing is released. The UI marks such a package `⚠` on the channel's row.

**While a Package is rolled out to at least one Agent its entries are frozen**, signatures
included (the fleet is installing those bytes; uploads and signature writes answer `409`); ship a
change as the next version, which is a new Package. **The channel freezes nothing**: its Selector,
its Packages and its Configurations stay editable in every state, because an Agent's assignment
pins the Package and the revisions themselves. Swapping the version a channel holds, editing a
Configuration or taking one out is how a rollout proceeds: the hosts already released keep what
they have, and the change shows as waiting until the next press.

**Nothing in use can be deleted.** Deleting a Package or a Deployment that an Agent's assignment
pins is refused `409`, saying how many Agents pin it; roll those Agents out through a Deployment
without it, or forget them, first. A deleted Package leaves every Deployment that held it, and
**nothing is uninstalled** — an Agent keeps running what it installed.

### The canary shape

Two channels, disjoint by label, each holding its own version:

```console
$ curl --cacert ca.pem -X PUT -d '{"selector": {"channel": "stable"}}' … /api/v1/deployments/stable
$ curl --cacert ca.pem -X PUT -d '{"selector": {"channel": "beta"}}'   … /api/v1/deployments/beta
```

There are two ways to move, and with a `channel` key the second is the ordinary one:

- **Move a host** — change its label from `stable` to `beta`, and it takes what the beta channel
  holds.
  This is how a single machine is tried first.
- **Move the release** — give the `stable` channel the version `beta` already carries and press
  again.
  The hosts never move; the channel they subscribe to is handed the next version. This is how a
  rollout *finishes*.

**Widening the beta channel instead is not how it ends** — it would make both channels claim the
same
hosts, which is a conflict, not a rollout.

### Fit runs before aim, and it is mandatory

A Package built for another **Agent type** is not a candidate at all: its type is matched against
the `service.name` the Agent reports, so a Promtail artifact never reaches a Collector even from a
channel that claims it. Then an entry must exist for the **platform** the Agent reports. Only what
survives both is what its channel can release. **An Agent that reports no `service.name`, `os.type`,
or `host.arch` is offered nothing** — there is no artifact that can be known to be meant for it or
to run on it, and guessing is how a fleet-wide outage starts.

### Reading the counts

A Deployment carries three, because zero has three meanings and only the first is a mistake to go
hunting for:

| count | zero means |
|---|---|
| `claiming_agents` | the channel aims at nobody — a Selector naming an attribute nobody reports, or a value nobody carries |
| `targeted_agents` | everyone it claims already holds what a press would release; nothing to do |
| `conflicting_agents` | *non*-zero is the one to act on: another channel claims those Agents too |

On the other side, each Agent's row says which channel claims it (`deployment`) as well as which one
released what it runs (`assigned_deployment`). The two differ on purpose, and reading them together
tells apart four states that would otherwise be the same empty cell — because the next move differs
in each:

| the row shows | what it means | what to do |
|---|---|---|
| no `deployment`, no conflict | no channel's Selector matches this host | label it, or give it a `channel` attribute |
| a `deployment`, nothing assigned, nothing pending | the channel holds nothing this Agent can take — no Configuration for its type, and no Package for its type or its platform | put the right Configuration or Package in the channel, or upload the entry |
| a `deployment` and something pending | it is waiting for a rollout act | press it |
| `package_conflict` | two channels claim it | narrow one Selector |

**A rollout act never moves an Agent backwards.** The version an Agent reports
installed is part of matching: a Package reaches it only if the Package's version is **greater**,
compared as SemVer (major, minor, patch, then the pre-release rules). Equal is not greater — a
Package an Agent already runs reaches it with nothing — and a reported version nothing can order
is refused rather than guessed at. The bulk act leaves the package part of such Agents as it is;
a per-Agent press that would change nothing because of it answers `409` and says which version the
Agent reports.

**An Agent that reports no version for the package is held against the version it reports
*running*** — its `service.version`.
That is what makes the rule reach a Client installed from a `.deb`, an `.rpm` or an MSI, which has
installed no package and has none to report: no Client is offered the version it already runs, and
none is moved backwards. A `service.version` nothing can order (`1.19`, `24.04.1`) simply says
nothing, so an Agent whose program numbers itself its own way stays reachable. Its Packages are
numbered in the program's own space, written as SemVer: `1.19` becomes `1.19.0`, `24.04.1` becomes
`24.4.1`.

**A Package an older Server stored under a version that is not SemVer is kept and inert.** At
startup the Server logs one warning per such Package, naming it. It is nobody's candidate, and every
write to it — an entry, a signature, adding it to a Deployment — is answered `400`. It can be read,
and deleted once no assignment pins it; an assignment that already pins it stays in force and its
offer still goes out, which an upgraded Client refuses and reports. Republish the content under a
SemVer version, sign it again, and roll that out. The Client's own rules — no version below the
highest it has installed for the type — are in
[the Client's manual](client-packages.md#a-supervisor-never-goes-back).

**Where an Agent reports both, what it *runs* decides**. The Package must be greater
than the `service.version` the Agent reports, and the package status is not read beside it —
neither to admit a Package the running version refuses, nor to refuse one it admits. A statement
about the present outranks a record of an install, which outlives the binary it describes. So a
claim the Agent's own program denies never holds the package back, in either direction: a Client
reporting `supervisor 0.4.2` installed while reporting that it runs 0.4.0 — a state directory that
outlived its binary, a self-update that staged and did not take effect — is offered 0.4.1, where
the claim used to refuse it as a downgrade and strand the host for good. The `409` names the
version that decided and says that the claim was not consulted.

**Where a Supervisor reports what it installed, that decides.** A Supervisor-backed Agent
reports `supervisor.package.version`, the version of the Package its Supervisor last installed,
and the Package must be greater than that; neither `service.version` nor the package status is
read beside it. A repacked Package carries a version its program does not report: the second
repack of an upstream 2.14.3 is Package `2.14.4-0.r.2`, and the program still says `2.14.3`. Held
against the program, a host that installed the repack would stay a candidate for it on every
press; held against what its Supervisor installed, it is offered the repack once. An Agent
reports none before its Supervisor's first install, and the Client's own Agent reports none, so
for those the rules above apply. The `409` says that the Supervisor's installed version decided.

**What this costs, and whom it touches.** Where a program reports a version *above* the Package that
carries it, no Package below that number reaches it any more, and where it reports one below, a
Package between the two can move its package backwards — a Collector calling itself `0.98.0` under
an `otelcol` Package at `2.0.0` can be assigned a `1.5.0`. Nothing moves on its own: a rollout is
an explicit act and you see the version you press. This reaches only Agents that report a
`service.version` of their own and no installed Package's version — the Client itself, and a
Managed Process before its Supervisor's first install. Once a Supervisor has installed a Package,
the Package's version decides and the program's number is not read. **Number a Package the way
the program it carries numbers itself**, and neither case arises.

Versions are still kept side by side — a new version is a new Package, and the older artifact
stays in the store — but **taking a bad version back is not a rollout**:

- on the host, the version a package superseded is retained for `retain_previous_secs` and put
  back when the new one fails its health gate (see the Client manual, *Package updates: rollback
  and retention*);
- a Client that will not stay up after its own self-update goes back by itself;
- fleet-wide, what is left is publishing the older content **as a new, greater version** — which
  is honest about the fact that the fleet moves forward, and is the only thing the matching rule
  will carry.

**Deleting.** `DELETE /api/v1/packages/otelcol-contrib/0.109.0` removes the Package — its entries,
artifacts and metadata — and takes it out of every Deployment that held it; the entry route with a
platform removes just that one entry. Both, and `DELETE` on a Deployment, are refused (`409`)
while an Agent's assignment pins what they name: roll those Agents out through another Deployment,
or forget them, first. Nothing is uninstalled by any of them.

**Building and signing**. The helper that ships with the Client writes the
artifact, hashes it, and signs it:

```console
$ opamp-fleetctl package pack --out promtail-3.0.0.tar.gz ./promtail   # prints the sha256
$ opamp-fleetctl package keygen --out fleet-signing.pk8                # prints the public key
$ sig=$(opamp-fleetctl package sign --key fleet-signing.pk8 --agent-type promtail --version 3.0.0 \
      promtail-3.0.0.tar.gz)
```

`pack` writes `.tar.gz` or an AES-256-encrypted `.7z`, and names the member the way the receiving
Supervisor will look for it. A Client opens those two and `.zip`; an artifact that is none of the
three is taken to *be* the program. [The rollout walkthrough](rollout.md) puts the whole sequence
together.

The download route sits on the **Agent plane**, outside `[rest.auth]` and behind the same
TLS handshake as `/v1/opamp`. A downloading Client presents its client certificate, and it presents
it to this Server's own origin and to no other host. Guarding the Operator plane therefore cannot
break a rollout. The content hash and the signature are what protect an installed binary.

The route serves one range, so a Client whose connection breaks off fetches only the rest. A
`Range: bytes=<n>-` is answered `206` with the bytes from that offset, read from the blob store
there, on the filesystem and on S3 alike. A start at or past the end is answered `416`. Any other
range form, several ranges included, is answered `200` with the whole artifact. Each resumed
request is one more download: it takes a token from the host's bucket.

`keygen` prints the public key as hex — that value is the Client's `[packages] verification_key`.
A Client without it takes no package at all, its own update included, and says so at startup. Give
every Client the
key.

### A host fetches only what its Agents are offered

The download route serves an uploaded artifact only to a host whose certificate speaks for an
Agent that is offered that artifact — its Agent type, version and Platform — by a rollout. A host
speaks for the Agents that reported with its certificate, and a host marked as a Gateway for any
Agent. An artifact stays offered until the Agent's assignment changes, so an Agent that echoed its
offer and then failed to install can fetch it again. A version saved in a Deployment but not yet
released by a rollout is offered to no one and cannot be fetched by anyone.

Every other request for an artifact is answered `404` with the same status, body and headers as
a request for an artifact the store does not hold: an artifact released to another host's Agents,
one released to nobody yet, an entry that carries no signature, and any request over a certificate
that names no host. A malformed type, version or Platform is still answered `400`, and a
certificate that is not a member's still `401`. Each refused fetch leaves a `download.refused`
entry in [the audit record](#the-audit-record) with `check` `not offered`, the host, the
certificate's serial and the type, version and Platform asked for. The certificate is admitted
before the route decides what it may fetch, so a refused fetch leaves both a `download.admitted`
and a `download.refused` entry: a `download.admitted` says the certificate was let in, not that
an artifact was served. Such a refusal is no failed admission, so it does not count toward
[the throttle](#repeated-failures-are-throttled). Each download, served or refused, takes a token
from the host's bucket ([How often a member may be heard](#how-often-a-member-may-be-heard)); for
a Gateway, from its aggregate bucket.

A `404` for an Agent that was offered an artifact therefore means one of three things: its host's
certificate names no host (provision it with `urn:opamp-fleet:host:<id>`, see
[`[client_ca]`](#client_ca)), the Agent now reports another Agent type than the Package was built
for, or a later rollout changed what it is offered.

A Client behind a Gateway receives uploaded artifacts through the Gateway.
Its offer names the path on this route, which it resolves against its own endpoint, the Gateway.
The Gateway fetches each such artifact from this Server once, with its own certificate, as soon
as it relays an offer of it, and serves it on the same path only to the hosts whose Agents it
relayed that offer to. So the Gateway's host must be marked as a Gateway, and each artifact costs
this Server one download, counted against the Gateway's aggregate bucket and recorded under the
Gateway's host, however many Agents behind it install it. A Client that asks while the Gateway is
still fetching is answered `503` with `Retry-After: 30` and asks again. Every artifact is offered
as a path, which a Client behind a Gateway resolves against the Gateway. How
the Gateway holds what it fetches is in
[the Client's manual](client-gateway.md#the-package-cache).

## The REST API

The OpenAPI document at `/api/v1/openapi.json` is the contract; `/api/v1/docs` renders it. Every
error response carries a JSON body with an `error` field, so a generated client has something to
show. All of it is served on the Operator plane (`127.0.0.1:4321` by default), over TLS 1.3, and,
when [`[rest.auth]`](#the-operator-plane-restauth) is configured, needs Basic credentials.
`[rest.auth]` is required whenever the plane listens off the loopback.

| Method & path | What it does |
|---|---|
| `GET /api/v1/agents` | The fleet: every Agent, its attributes, capabilities, the Deployment that claims it, what is rolled out to it and what waits, package installations, health, sync state and, on PostgreSQL, its holder. Pages and filters — see [Lists that page](#lists-that-page). |
| `GET /api/v1/agents/attributes` | The distinct `key=value` pairs the fleet reports that a Selector can match, and the distinct `service_name` values, each sorted, at most 1000 of each: what the Deployment and Configuration forms suggest. |
| `POST /api/v1/agents/{instance_uid}/restart` | Queue a restart of that Agent's Managed Process, answered `202` with `{"command_id": "<uuid>"}`: a fresh UUID v7 that the command carries and that the Agent reports its status by. The restart becomes the Agent's `last_command` in `GET /api/v1/agents`, replacing the one before, with its `kind`, `state`, `error` and the time it reached its state as `at_ms`. Its state is `queued`, then `sent` once a connection took it, pushed or polled, then what the Agent reports: `executing`, then `completed`, `failed` or `unsupported`, `error` giving the reason of the last two. A status of another identifier changes nothing, and a command is never sent again for want of a status: an Agent that reports none, as one without `ReportsCommandStatus` does, stays at `sent`. Its end is recorded in [the audit record](#the-audit-record) as `command.outcome`. Delivered on the next exchange — pushed over WebSocket, on the next poll over plain HTTP. Over WebSocket, a command whose send the Server sees fail stays queued and goes out on the Agent's next exchange, so a Client before 0.8.16, or one restarted in between, may restart the process twice when the command reached it anyway and no status of it arrived before that exchange; a later Client answers the repeat with its status. A status the Agent reports under the command's identifier, `EXECUTING`, `COMPLETED`, `FAILED` or `UNSUPPORTED`, tells the Server the command arrived: the restart queued again, and any tries to queue it again, end, and it is not sent a second time. Where the store cannot take it back at once, the Server logs it and tries again, at intervals that grow to a minute, until it holds; a Server that stops before then loses it. While it tries, the Agent reads as having no restart queued, and the warning in the log is the sign; a restart requested or delivered meanwhile, or the Agent's forget, ends the tries, and a re-key of the Agent through this instance takes them to its new `instance_uid`. Two cases restart the process once more: a restart requested and delivered through another instance before this one heard of the request, and an Agent forgotten through another instance that no longer carried it here, which comes back under the same identity before the next try. A re-key of the Agent through another instance while this one tries is not seen: the restart is not tried again, the log warns `the restart is no longer tried, the Agent's row is gone` with the Agent's `instance_uid`, as it does for a forgotten Agent, and the Operator requests the restart again. A frame lost after the connection took it, and on plain HTTP any lost answer to a poll, is not seen: the Operator requests the restart again. Only Supervisor-backed Agents accept it; a Client's own Agent has no process to restart. |
| `PUT /api/v1/agents/{instance_uid}/labels` | Set this Agent's labels — see [Labels: rollout channels without touching the host](#labels-rollout-channels-without-touching-the-host). Body: `{"labels": {…}}`; an empty map clears them. |
| `DELETE /api/v1/agents/{instance_uid}` | Forget this Agent — see [Forgetting an Agent](#forgetting-an-agent) below. Reaches no host. `409` while it is still reporting. |
| `POST /api/v1/agents/{instance_uid}/rollout` | The per-Agent rollout act: releases the Deployment that claims this Agent to it, replacing its assignment. Empty body, or `{"deployment": "…"}` naming that Deployment. `409` when the Agent is in no Deployment, in a conflict, or in another one than named, when the Deployment holds nothing or a Package with an unsigned entry, and when the press would change nothing because the Package it holds is no upgrade (the reason names the version). |
| `GET /api/v1/configurations` | Every Configuration — the saved revision each, with the Deployments that hold it. |
| `GET /api/v1/configurations/{name}` | One Configuration. |
| `PUT /api/v1/configurations/{name}` | Create it, or replace its saved revision. Body: `{"body": "…", "service_name": "…", "role": "…"}` — `role` may be omitted; without `service_name` it is refused `400`, as is a `selector`. **Distributes nothing**. |
| `DELETE /api/v1/configurations/{name}` | Remove it, and take it out of every Deployment that holds it. `409` while an Agent's assignment pins it, saying how many. |
| `GET /api/v1/packages` | Every stored Package (never the artifact bytes), each with its entries — their hash, size, signature and `signature_state`, and their ML-DSA-65 signature where there is one, with its `signature_ml_dsa_state` — and the Deployments that hold it. |
| `PUT /api/v1/packages/{agent_type}/{version}` | Create a Package. The body has no writable field — `{}`. **Distributes nothing**. The version is SemVer 2.0.0: any other is answered `400`, naming it — `1.19.0` for upstream's `1.19`. |
| `GET /api/v1/packages/{agent_type}/{version}` | One Package. |
| `PUT /api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}` | Upload one platform's artifact (the raw body); new bytes remove the entry's signature. `409` while the Package is rolled out to an Agent. The signature is written through the entry's signature route. |
| `PUT` / `DELETE /api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}/signature` | Record or remove that entry's Ed25519 signature, and with it, optionally, its ML-DSA-65 one. Body: `{"signature": "<hex>"}`, or `{"signature": "<hex>", "signature_ml_dsa": "<hex>"}`; the pair is written as given, so a body without `signature_ml_dsa` removes a stored one, and `DELETE` removes both. `404` for an entry that does not exist, `400` for an empty or malformed signature, `409` while the Package is rolled out to an Agent, and `409` when another Server instance has replaced or removed the entry since this one read it: nothing is written, the Package read again through the same instance shows what the entry holds now, and the signature for those bytes is accepted. The answer is the Package, with the entry's `signature_state` and `signature_ml_dsa_state`. |
| `DELETE /api/v1/packages/{agent_type}/{version}/entries/{os}/{arch}` | Remove one entry. `409` while the Package is rolled out to an Agent. |
| `DELETE /api/v1/packages/{agent_type}/{version}` | Remove the Package, and take it out of every Deployment that holds it. `409` while an Agent's assignment pins it, saying how many. Uninstalls nothing. |
| `GET /api/v1/packages/{agent_type}/{version}/file?os=…&arch=…` | The artifact bytes — where an offered `download_url` points. **The one route on the Agent plane** (`:4320`), and never guarded by `[rest.auth]`: it is not in the OpenAPI document for the same reason. It requires a client certificate from the client CA in the handshake; a bootstrap certificate is answered `401`. It serves only an artifact offered to an Agent the host speaks for, and answers every other request `404`, as for an artifact that does not exist. |
| `GET /api/v1/package-floors` | Every floor the operator signed, one per Agent type, each with its version, signature and `signature_state`, and its ML-DSA-65 signature where there is one, with its `signature_ml_dsa_state` — see [A floor keeps every older build off the fleet](#a-floor-keeps-every-older-build-off-the-fleet). |
| `PUT` / `DELETE /api/v1/package-floors/{agent_type}` | Store or remove the floor of that Agent type. `PUT` body: `{"version": "…", "signature": "<hex>"}`, as `opamp-fleetctl package floor` prints it, with `"signature_ml_dsa": "<hex>"` beside it as `floor --ml-dsa-key` prints it on its second line; `409` for a version below the stored floor, `400` for one that is not SemVer or a signature that is not 64 bytes of hex. `DELETE` is `404` for a type without a floor, and lowers no floor a Client has kept. Every member fetches them all at `GET /v1/package-floors` on the Agent plane. |
| `GET /api/v1/deployments` | Every Deployment, with its channel, its Packages, its Configurations, and the three reach counts. |
| `PUT /api/v1/deployments/{name}` | Create one or re-aim it. Body: `{"selector": {…}}` — **never empty** (`400`). **Distributes nothing**. |
| `GET` / `DELETE /api/v1/deployments/{name}` | One Deployment; `DELETE` is `409` while an Agent's assignment names it, saying how many, and uninstalls nothing. |
| `PUT /api/v1/deployments/{name}/selector` | Re-aim it. Never distributes. |
| `PUT /api/v1/deployments/{name}/packages/{agent_type}/{version}` | Put a Package in the channel. `409` on a second of an Agent type it already holds; `?replace=true` swaps it. `404` for a Package nobody uploaded. |
| `DELETE /api/v1/deployments/{name}/packages/{agent_type}/{version}` | Take it out. Never refused for being rolled out: the next press drops it from the Agents' release. Uninstalls nothing. |
| `PUT /api/v1/deployments/{name}/removals/{agent_type}` | Uninstall that Agent type's Package from the channel's hosts: the channel no longer holds a Package for the type and lists the type under `removals`. **Distributes nothing**: the next press offers each Agent of the type it moves a package set without the package, on which the Client deletes the program and its data. Putting a Package of the type in again ends it, and at once the removal of each Agent a press offered it to. `404` for a type the channel holds no Package for, `400` for the Client's own type, `supervisor`. |
| `PUT` / `DELETE /api/v1/deployments/{name}/configurations/{configuration}` | Put a Configuration in the channel, or take it out. `404` for a Configuration the Server does not hold, or, on `DELETE`, one the channel does not hold. **Distributes nothing**. |
| `POST /api/v1/deployments/{name}/rollout` | Roll it out to every Agent it claims and would move — its Packages and Configurations in one release, the moment a rollout starts. Agents another Deployment also claims are skipped and reported as conflicts. `409` while the channel holds no Package, no Configuration and no type it uninstalls, and `409` naming each Package and platform while any entry of a Package it holds lacks a signature. |
| `GET` / `POST` / `DELETE /api/v1/enrolment/window` | Read, open or close the enrolment window — see [Enrolment](#enrolment-a-new-host-approved-by-an-operator). `POST` body: `{"open_for_secs": n}`, 1 to 86400. `404` while `[enrolment]` is not configured. |
| `GET /api/v1/enrolments` | The pending enrolment requests, oldest first, each with its `id` — the fingerprint the enrolling Client logs. |
| `POST /api/v1/enrolments/{id}/approve` | Sign that request and hand the host its certificate. `404` for an unknown or expired id. `409` while another instance is deciding that request; asked again once it is decided, `404`. |
| `POST /api/v1/enrolments/{id}/reject` | Refuse that request's key for good and close its connection. An `id` the queue does not hold is rejected before its request arrives, `204` as well. `400` for an `id` that is not 64 lowercase hexadecimal digits, `404` for a request already decided. `409` while another instance is deciding that request; asked again once it is decided, `404`. |
| `GET` / `POST /api/v1/bootstrap-certificates` | List the valid bootstrap certificates the Server issued, or issue one — see [Bootstrap certificates](#bootstrap-certificates-issued-by-the-server). `POST` body: `{"subject": {…}, "validity_days": n, "password": "…"}`, `subject.organization`, `subject.organizational_unit` and `password` required (`400` naming the one missing); the answer carries the certificate and never its key, which is in the PKCS#12 file. `409` without `[enrolment] bootstrap_ca_key_file`. |

The package routes answer `404` while package delivery is not configured on this Server.

### Whom a rollout actually reaches

The counts live on the **Deployment**, because that is what aims (see *Reading the counts* above).
A Package carries no count of its own — it aims at nobody — and answers the question by naming the
channels that hold it. A Package in no channel is stored and unreachable, which is the state a
Selector
matching nobody used to be.

`targeted_agents` is the Agents a rollout act would change — their release differs from what their
assignment pins; `claiming_agents` is who is in the channel
whatever they run; `conflicting_agents` is who this channel cannot reach because a second one claims
them too. It answers for the fleet **as reported so far**: a channel aimed at hosts that have not
connected yet legitimately reaches nobody, which is why these are counts to be read rather than
errors to be raised.

### Labels: rollout channels without touching the host

A Deployment's Selector aims it at the Agents whose attributes match it — and the
attribute a staged rollout actually wants, `channel = "beta"`, is one you invent. Until now it could
only be invented in `[attributes]` in `supervisor.toml`, so moving a host between channels meant
editing a file **on that host** and restarting it.

**Labels are that attribute, set from here**:

```console
$ curl --cacert ca.pem -X PUT -H 'Content-Type: application/json' \
       -d '{"labels": {"channel": "beta"}}' \
       https://127.0.0.1:4321/api/v1/agents/<instance-uid>/labels
```

A label is matched exactly like a reported attribute, by the Selector of the Deployment the Agent
belongs to — which carries its Configurations and its Package alike. So trying a new collector
binary on a few hosts is a Deployment aimed at `channel = beta` plus this call on the hosts that
should get it first — and moving a host back is the same call with the value it had.

The same call carries any other partition: `{"labels": {"region": "eu-central"}}` or
`{"labels": {"tenant": "acme"}}`. The Server treats all of them identically, because it knows none
of them — see [Channels are a partition](#channels-are-a-partition-not-a-default).

It takes effect at once: a connected Agent is pushed whatever its new channel gets, rather than
waiting
for its next poll.

**A label may not restate an attribute the Agent reports** — that is refused with `409`, naming the
key. Reported attributes are not annotations: `os.type` and `host.arch` decide which artifact fits
the machine and `service.name` decides which packages fit it at all. If a
label could outrank them, a slip here would offer a host a binary built for another one. Where an
Agent reports something wrong, the fix belongs in that host's `supervisor.toml`, where the wrong
value
comes from.

If an Agent *starts* reporting a key that was labelled earlier, the reported value wins and the
fleet row marks the label as shadowed — set, and matching nothing.

**A label whose key starts with `fleet.` or `supervisor.` is refused with `400`,** naming the key.
`fleet.` is the Server's own space. `supervisor.` is a Supervisor's: the kinds its Client carries
and the version of the Package it installed, which a label must not let a Selector match as if the
Supervisor had stated them. A label the Agent's record already holds in either space is ignored:
no Selector and no package match reads it, no Agent inherits it, and the fleet row lists it in
`ignored_labels`, which the Agents tab shows as an amber *ignored* chip. The UI's label editor
leaves it out, so the next label set saved removes it; nothing else needs doing.

**Label the Client once.** A Client presents an Agent for itself — the one that reports
`supervisor.kind.*` — and one per Supervisor. The labels set on the Client's own Agent hold for its
other Agents too, below their own labels: a Supervisor Agent labelled `ring = late` stays in that
ring whatever its Client is labelled. The Server tells a Client's Agents apart by the Host they
arrived over. Behind a Gateway it groups them by the `host.id` they report, or by `host.name`
where they report no `host.id`. Where such a group holds more than one Client Agent — two Clients
on one machine behind one Gateway — no Agent of it inherits anything, and the fleet view marks them
as ambiguous. The Agents tab shows inherited labels on each Agent, marked as such.

**What a Selector matches** is each Agent's effective description, the same for every Deployment.
For each key it takes the first source that has it:

1. `fleet.host.country`, `fleet.host.state`, `fleet.host.locality`, `fleet.host.organization`,
   `fleet.host.site` (the organizational unit) and `fleet.host.organization_id` — the subject
   values of the Host the Agent arrived over directly. An Agent behind a Gateway has none.
2. What the Agent reported: identifying attributes, then non-identifying ones. A reported
   attribute whose key starts with `fleet.` is left out and listed in `ignored_attributes` on its
   fleet row, so no Agent can claim another Host's values.
3. The Agent's own labels.
4. The labels of its Client Agent.

**Labels are yours, not the Agent's.** They never travel to it; the Agent only ever experiences the
effect, which is the configuration and the software it is offered. They are part of the Agent's
record on the Server and survive a restart. They follow the Agent when the Server re-keys it, and
**forgetting an Agent removes them**: an Agent that comes back starts with the labels of its Client
Agent only, so label the Client Agent rather than each Agent where you can.

### Forgetting an Agent

A host that was decommissioned leaves a row behind, and nothing ages it out. `DELETE
/api/v1/agents/{instance_uid}` — the `✕ forget` action on a fleet row — drops what this Server knows
about that Agent.

**It does nothing on the machine.** No process is stopped, nothing is uninstalled, and nothing is
revoked: a certificate proves *fleet membership* and its host, never which Agent is speaking, so
forgetting one Agent has nothing of it to take away. To shut a host out, [revoke its
certificate](#revocation-withdrawing-a-certificate). A Client that is still running and still
pointed at this
Server reports again within its polling or heartbeat interval and the row comes back. Forgetting
tidies the view; **to remove an agent for good, stop it on the host** (`supervisor service
uninstall`) and then forget it here.

It is refused with `409` while the Agent is still reporting — connected, and heard from within the
staleness budget. That is not caution for its own sake: the record holds the hashes that tell this
Server not to re-offer what an Agent already has, so forgetting a live Agent has its configuration
sent again, and a Managed Process restarts whenever a configuration arrives. Stop the agent first,
or wait for it to fall silent. An Agent that is already disconnected can be forgotten at once.

An Agent that went quiet on a connection still open, as behind a Gateway, has its session ended:
a WebSocket that carried it alone is closed with code `1000` and the reason `forgotten`, and one
that carries other Agents too, as a Gateway's does, stays open for them. With PostgreSQL any
instance may forget it: the instance decides from the presence stored in the database, and the
instance that carries the Agent ends its session within a second.

The same applies to one that comes back later: it is offered its configuration, its connection
settings, and its packages afresh. The packages cost nothing — the Client re-installs nothing whose
content hash it already has — but the configuration is applied again, which for a managed agent is
one restart. That is the price of forgetting something that was not really gone.

**Its labels go with it.** They are part of the Agent's record, so an Agent that comes back is
labelled only by what its Client Agent's labels give it. The Host it arrived over stays until
no certificate naming it is valid (see [Hosts](#hosts)).

**Its binding goes with it.** The Agent's `instance_uid` is released from the Host it was bound
to, so its next report binds it to the host whose certificate carries that report. Forgetting an
Agent that still runs elsewhere lets the next host that reports it take it.

Nothing expires on its own: there is no retention sweep and no inactivity timeout, so a row stays
until someone forgets it.

## Authentication

The Agent plane admits by **client certificate alone**; see
[Mutual TLS](#mutual-tls-proving-who-is-on-the-connection). It has no credential of its own, and
`server.toml` has no `[auth]` section: one that is present is refused at startup, naming `[auth]`.
`/v1/opamp` and the download route read no `Authorization` header and send no
`WWW-Authenticate` challenge. A refusal behind the handshake — a revoked certificate, or a
bootstrap certificate on the download route — is answered `401`.

The Operator plane is the one with a credential, [`[rest.auth]`](#the-operator-plane-restauth)
below. It never reaches an Agent's host.

### Credentials are kept as hashes

No credential in `server.toml` authenticates on its own, so a copy of the file — in a backup, a
diff, configuration management — admits no host and signs in no operator. An operator's Basic
password is listed by its Argon2id hash, with at least `m=19456`, `t=2` and `p=1`. A value in clear
or a weaker hash is refused at startup, naming the section and the user without repeating the
value. Make each entry with the Server itself:

```console
$ server hash-credential --basic
secret:
$argon2id$v=19$m=19456,t=2,p=1$…
```

`--basic` is the one scheme; it reads the password from standard input, without showing it on a
terminal, and prints the hash to paste.

The package download route sits outside `[rest.auth]`: it is guarded by the client certificate
the handshake requires, and its content hash and signature protect what it serves.

### Repeated failures are throttled

`[admission_throttle]` limits how often one peer address may fail admission:

```toml
[admission_throttle]
max_failures = 10      # failures within the window that start a back-off
window_secs = 60
backoff_secs = 300     # how long the address is answered 429
```

Every `401` on `/v1/opamp` and on the download route counts as a failure of the peer's IP address,
as does every `401` and every `503` outside a window on the
[enrolment listener](#enrolment-tokens).
An address that reaches `max_failures` within `window_secs` is in back-off for `backoff_secs`.
During the back-off each request is answered `429` with `Retry-After` set to the seconds remaining,
before anything else is checked. A WebSocket upgrade is refused the same way before it completes.
A successful admission clears nothing — behind a shared address a member's success would wipe a
guesser's count — so failures only age out of the window. On the Agent plane a `401` follows a
handshake that succeeded, so the throttle bounds what a refused host that keeps retrying costs in
handshakes, revocation lookups and audit entries. The Operator plane counts its own `401`s the same
way, in a table of its own. `0` for any of the three keys is refused at startup.

### How often a member may be heard

A certificate admits a member; `[agent_rate_limit]` bounds how often it is heard after that:

```toml
[agent_rate_limit]
messages_per_sec = 10            # tokens a host's or an Agent's bucket gains per second
burst = 300                      # that bucket's capacity; a new bucket starts full
gateway_messages_per_sec = 500   # tokens a marked Gateway's aggregate gains per second
gateway_burst = 10000            # the aggregate's capacity
```

Each message on `/v1/opamp`, over either transport, takes one token before anything else is done
with it, and so does each request on the package download route once the certificate is admitted.
A message that cannot be decoded is counted too. The bucket is:

- the host the certificate names;
- the certificate's issuer and serial, for a certificate an operator provisioned that names no
  host yet;
- the peer address, an IPv6 one by its /64, on an enrolment connection: one bootstrap certificate
  may serve the whole fleet;
- for a host marked as a Gateway, two buckets, and a message takes a token from both: the bucket
  of the Agent it names, sized by `messages_per_sec` and `burst`, and the Gateway's aggregate,
  sized by the `gateway_` keys. A message naming no valid `instance_uid`, an undecodable one and
  a download count in the aggregate alone. A message carrying an enrolment request through the
  Gateway takes from neither, so enrolments never spend what the Gateway's members need. Once the
  bootstrap certificate its proof names parses and a bootstrap CA of `[enrolment]` issued it, it
  takes a token from that certificate's bucket, sized by `messages_per_sec` and `burst`, and one
  from the Gateway's enrolment aggregate, sized by the `gateway_` keys, so one bootstrap
  certificate cannot spend another's tokens. One that fails that check takes a token from the
  Gateway's bucket for unchecked enrolments alone, sized by `messages_per_sec` and `burst`, and is
  answered `BadRequest`. Marking or unmarking a Gateway takes effect at its
  next message.

A message past the limit is not processed: no record changes and no certificate is signed. It is
answered with the message's own `instance_uid` and `error_response` `Unavailable` with
`retry_info` of 30 seconds, on plain HTTP in the body of a `200`. The connection stays open. A
Client waits the 30 seconds, and the next message the Server processes from that Agent is asked
for a full report, so nothing is lost. A download past the limit is answered `429` with
`Retry-After: 30`; it is no failure toward `[admission_throttle]`, and the Client waits it out
before it asks again, for up to 30 minutes per download. Beyond this limit the Server
honours the protocol's error and retry semantics as well, and answers malformed input with
`BAD_REQUEST`.

Every refusal is recorded as `agent_rate.throttled`, naming the host (or the serial and the CA's
role), the `instance_uid`, the `bucket` that was empty (`agent`, `host` or `gateway`; for an
enrolment request through a Gateway `bootstrap` for its certificate's bucket, `enrolment` for the
Gateway's enrolment aggregate, `unchecked_enrolment` for its bucket for unchecked enrolments) and
the `route` (`hivevm-opamp` with its `transport`, or `download`). Past ten a second from one address
they are counted in `agent_rate.throttled.aggregated`.

The default `burst` lets one full report from each of the 256 Agents a host may speak for through
after a reconnect. `messages_per_sec` times the offered `[connection_offer]
heartbeat_interval_secs`, or 30 seconds without one, is how many Agents one host can report for at
that interval; the Server logs a warning at startup naming both keys when that is below 256. The
buckets live in memory: the subjects and aggregates up to the certificate register's 100 000, the
Agents behind Gateways up to `max_agents`, and a full table forgets the bucket used least
recently. `0` for any key is refused at startup; no value switches the limit off.

### Lists that page

`GET /api/v1/agents`, `GET /api/v1/hosts`, `GET /api/v1/certificates` and
`GET /api/v1/revocations` grow with the fleet. Without `limit` each answers its whole JSON array,
as before, while at most 10 000 entries match its filters; a longer one is answered `400`, naming
`limit`, and never cut short. With `limit` (1 to 1000, a larger value read as 1000) each answers
one page, the same array of the same entries:

- `X-Total-Count` names how many entries match, on every answer.
- `Link: <…>; rel="next"` names the next page: the same route and parameters with a `cursor`.
  The last page has none. A cursor is opaque; pass it back unchanged, to any instance. One that
  does not parse, or comes with another `sort` or other filters, is answered `400`. A `cursor`
  without `limit` answers a page of 1000.
- An entry whose sort value changes while you page may show twice or not at all; one that does not
  change shows once.
- A parameter the route does not take is answered `400`, naming it.

The Agents sort by `sort` — `name` (the default), `connected`, `health` (unhealthy first, then not
reported, then healthy), `config`, `version`, `os`, `seq` or `seen` — with `order` `asc` or `desc`,
ties by Instance UID. They take `q`, a case-insensitive substring of what the Agents tab's filter
searches (the names, the Instance UID, the OS and platform, the versions, the configuration and
health status, the attributes, labels, inherited labels and Host values, the capabilities, the
package statuses, and `connected`, `disconnected` or `stale`; not the Configurations a rollout
would release); `selector`, `key=value` pairs separated by commas, matched as a Deployment's
Selector matches; `connected` and `stale`, `true` or `false`; `service_name`; and, on PostgreSQL,
`holder`, an instance id or `none`. On the filesystem store `holder` is answered `400`.

```console
$ curl -s --cacert ca.pem -D - \
       'https://127.0.0.1:4321/api/v1/agents?limit=100&selector=ring%3Dcanary&sort=seen&order=desc'
```

The Hosts sort by host id and take `q` over the host id and its subject values, and `gateway`.
The certificates sort by when they were issued, the revocations by when they were made; both take
`q` over the serial, the subject and the host.

### The Operator plane: `[rest.auth]`

`[rest.auth]` guards **the whole Operator plane** — `/api/v1/…`, the OpenAPI document, the API docs,
and the UI at `/`. With it, every request needs Basic credentials and anything else is answered
`401` with a `WWW-Authenticate: Basic` challenge. On a loopback `[rest] listen` the section is
optional, and the plane's address is what protects it. On any other address it is required: a
Server without it is refused at startup with a message naming both keys.

```toml
[rest]
listen = "0.0.0.0:4321"          # publishing it requires the section below

[rest.auth.basic_users]
fleet-admin = "$argon2id$v=19$m=19456,t=2,p=1$…"
```

Basic, and only Basic, because the audience is a browser and `curl`: the browser answers the
challenge by itself, so the bundled UI needs no login page, no session, and no cookie. Several users
are how a credential is rotated — add the new one, hand it out, remove the old — or how one
operator's is withdrawn without touching anyone else's.

**The operator tools carry it in the URL** they are given, which needs no new flag:

```console
$ curl --cacert ca.pem -u fleet-admin:secret https://127.0.0.1:4321/api/v1/agents
$ opamp-fleetctl package fetch … --server https://fleet-admin:secret@127.0.0.1:4321
```

Two limits worth stating plainly. It is **authentication, not authorization**: everyone listed can
do everything the plane offers — there are no roles, and one Server still manages one fleet. And
Basic sends a reusable password on **every** request. The plane always serves TLS 1.3, so the
password never crosses the network in cleartext, and `server.toml` holds only its Argon2id hash.

## Upgrading to admission by certificate alone

The Agent plane admits a Client by its client certificate alone and reads no `Authorization`
header: a Client or Gateway that sends one is admitted on its certificate, and the header is
ignored. A Client sends no credential, so a Server that still demands one answers it `401`.
**Upgrade the Server first, then its Clients and Gateways.**

1. **Delete the credential from `server.toml`.** Remove the `[auth]` section, and the credential
   keys `bearer_token_file`, `username`, `password_file`, `bearer_token` and `password` from
   `[connection_offer]`; a `[connection_offer]` left with neither `heartbeat_interval_secs` nor
   `endpoint` goes whole. The Server refuses to start while either remains, and says which:

   ```text
   server.toml: [auth] is refused — the Agent plane admits by client certificate alone; remove the section
   server.toml: [connection_offer] bearer_token_file is refused — the Agent plane admits by client certificate alone, so no credential is offered; remove the key
   ```

   A file the offered credential was read from can be deleted. `[rest.auth]` stays as it is.
2. **Start the Server.** Every Client that holds a valid certificate keeps connecting. A credential
   revocation in the persisted list is dropped when it is loaded, with one log line, and the list
   is written back without it.
3. **Upgrade the Clients**, through the self-update or by package. A Client sends no credential,
   ignores a leftover `[auth]` in `supervisor.toml` with a notice at startup, and drops an
   `Authorization` header a credential rotation left in its persisted connection settings,
   rewriting the file without it (see [the Client](client-connection.md#a-leftover-auth)). A Gateway
   forwards no `Authorization` and shares its upstream connections among every Agent it carries.

## TLS

`[tls]` is required, and it turns **both listeners** into HTTPS/WSS listeners: with its certificate
and key, or on the Operator plane with those of [`[rest.tls]`](#resttls) when that section is set.
There is no plaintext port beside either of them. Every connection speaks TLS 1.3 alone, with the
three TLS 1.3 suites of the `ring` provider; a peer that speaks only TLS 1.2 cannot connect. Clients
use `wss://` or `https://` endpoints, and Clients trusting a private CA set `ca_file` in their own
`[tls]` section.

**Which suite a connection takes.** The Server prefers the suites with a 256-bit key, which keep
their margin against a later quantum computer: AES-256-GCM first, then ChaCha20-Poly1305, then
AES-128-GCM. It chooses by this order, not by the client's, so a client that lists AES-128-GCM
first still gets AES-256-GCM when it offers it. A client that offers only AES-128-GCM still
connects. A client without AES hardware that prefers ChaCha20-Poly1305, such as a Go program on
an older ARM or MIPS board, now gets AES-256-GCM too. The order holds in every build, and no
setting changes it.

**Post-quantum key exchange.** A Server built with the `post-quantum` feature, as the released
image is, also offers the hybrid key exchange X25519MLKEM768: ML-KEM-768 beside X25519, so a
connection recorded today stays confidential against a later quantum computer. A peer that offers
the hybrid gets it, wherever in its list it stands: a Client built with the feature, Chrome from
version 131 on the Operator plane, a Go client from Go 1.24. Every other peer gets X25519 or P-256,
whichever it lists first; one that starts with X25519 needs no extra round trip. Nothing is
configured, and no peer is refused for lacking the hybrid. The Server's own connections out, to its
stores, mirrors and telemetry, offer it first, then X25519, P-256 and P-384. A build without the
feature offers the classical groups alone.

**No P-384 for the key exchange.** In every build the Server and a Gateway take no P-384, so a peer
restricted to P-384 cannot connect: its TLS handshake fails. Allow such a Client, or a proxy in
front of the Server, X25519 or P-256 as well. Certificates with a P-384 key are not affected.

The same section names the CA a **client certificate** must chain to:
see [Mutual TLS](#mutual-tls-proving-who-is-on-the-connection).

### Bounds on every listener

Each plane is bounded before a request is parsed:

- **A connection cap per plane**: `max_connections` (default 10 000) for the Agent plane and
  `[rest] max_connections` (default 256) for the Operator plane. A connection past the cap is
  closed on accept, before the TLS handshake, while the ones already held keep working.
- **A rate of new connections** on the Agent plane: `max_new_connections_per_sec` (default 200).
  A connection past it is answered `503` with a `Retry-After` drawn from 1 to 30 seconds, over
  HTTP/1.1 so the connection closes after the answer.
- **The TLS handshake** must complete within 10 seconds. After it, a peer has 30 seconds to send
  its first request, and after each answer 30 seconds for the HTTP/1 request headers of the next,
  so an idle HTTP/1 connection closes 30 seconds after its last answer. A peer that sends nothing
  in that time is hung up on, and its place under the cap is freed.
- **HTTP/2** allows 100 concurrent streams per connection. A keep-alive ping goes out every 30
  seconds, and a peer that leaves one unanswered for 20 seconds is dropped.
- **A package download** holds a thread of the Server only while it reads the next 64 KiB from
  the blob store. It reads that chunk when the peer's connection can take it. A download whose peer
  reads nothing therefore holds no thread and at most one chunk.

Only the caps and the rate are keys, because they depend on the size of the fleet. The other bounds
are the same in every deployment.

## The fleet's own telemetry

`[telemetry_offer]` is where the fleet's Clients send their own metrics, logs, and
traces. Each signal is independent, and each is offered only to Agents that declare they can report
it:

```toml
[telemetry_offer]
metrics_endpoint = "https://collector.example:4318/v1/metrics"
traces_endpoint = "https://collector.example:4318/v1/traces"
logs_endpoint = "https://collector.example:4318/v1/logs"
[telemetry_offer.headers]
Authorization = "Bearer a-telemetry-token"
```

The endpoints are **full OTLP/HTTP URLs with path**. This Server appends no `/v1/metrics` for you:
guessing a receiver's routing is how telemetry disappears into a `404` nobody looks at.

**Nothing is configured on the Client.** The capability an Agent declares means "I can report to the
destination *you* name", so this section is the only place a destination comes from — and with no
section, no Agent sends anything.

What arrives: process metrics every 10 seconds (CPU, memory, uptime) for each Client's own process
*and* for every process it supervises; each Client's own log output as OTLP records; and a trace per
fleet operation — `package.install`, `config.apply` (a Managed Process's configuration, and a
Client's Supervisor set), `connection.settings.apply`, and `self.update`. Each carries its phases as
child spans and ends with the outcome the Client reported to this Server, so *which phase* a rollout
failed in is a question the trace answers. Nothing else is traced: the Clients' own message handling
would be a continuous stream with no outcome in it, and would bury the operations that have one.

A log record written during one of those operations carries that trace's id, so a backend holding
both signals can show the lines that explain a failure beside the span that failed. Each Agent's
Resource carries its identifying attributes, so one host's several Agents stay apart at the
receiving end.

Two limits worth knowing before you point this somewhere:

- **A cleartext destination is refused anywhere but the loopback**.
  `http://` is accepted only to the IP literals `127.0.0.1` and `::1`. The rest of `127.0.0.0/8`,
  the private ranges `10/8`, `172.16/12`, `192.168/16` and `fc00::/7`, link-local and carrier-grade
  NAT addresses are refused. The judgement is made on the parsed **address**: a host name over
  `http://` is refused, `localhost` included, and no name is resolved. The Agent refuses such a
  destination and reports the refusal back on the offer; it never warns and sends anyway. Every
  other destination is `https://` in TLS 1.3, so a Collector on the LAN, or one reached by name,
  needs TLS 1.3 in front of it. A destination that speaks only TLS 1.2 fails the handshake.
- **A Collector's internal telemetry does not come this way.** The Client must not touch a Managed
  Process's configuration, so what it reports about a Collector is what it can see from
  outside. Configure the Collector for its own internals as you would without OpAMP.

## Moving the fleet: connection settings

`[connection_offer]` is how the fleet is moved to a new heartbeat interval or a new endpoint
without touching every host. The Server compiles the section into one hash-gated offer, and every
Agent that accepts connection settings gets it, **verifies it by actually connecting**, and
switches only on success. An Agent that cannot connect with the offered settings keeps the ones it
has and reports the failure. An offer goes only to an Agent admitted with a certificate from the
client CA; an enrolling host receives none but the certificate it asked for.

The offer carries **no credential and no `headers`**:
the Agent plane reads no `Authorization`, so an offered one would be a value nothing reads. A
credential key in the section — `bearer_token_file`, `username`, `password_file`, `bearer_token`,
`password` — is refused at startup, naming the key. A Client that is offered `headers` by another
Server applies the rest of the offer and reports it `FAILED`, naming the header keys.

**The offered `endpoint` is never plaintext**. It is `wss://` or `https://`. A `ws://` or
`http://` endpoint is refused at startup with a message naming `[connection_offer] endpoint`, on
`127.0.0.1` and `::1` too: on plaintext no certificate proves the Server, so whoever listens on
that port of a host would be the Server for its Client. A development setup on the loopback names
its plaintext endpoint in `supervisor.toml` instead.

The standing offer carries no `tls` and no `proxy`: there is no configuration surface for them. A
`certificate` travels in an offer only as the answer to an Agent's signing request.

## What the Server does not do

- **It does not require a password on a loopback Operator plane.** `[rest.auth]` is optional
  there, because the address is the guard; it is required the moment the plane listens anywhere
  else.
- **It does not weigh a message by its cost.** Every message and download takes one token of
  `[agent_rate_limit]`, whatever it carries. The Operator plane is not rate-limited; it is
  guarded by `[rest.auth]` and `[admission_throttle]`.
- **It does not fetch packages from anywhere.** Every artifact is uploaded to it; it makes no
  outbound request for a package and holds no credential for a source.
- **It does not refuse an invalid signature.** With `[packages] verification_key` or
  `verification_key_ml_dsa` it reports one; each Client's own check decides what is installed.
- **It does not install itself as a service.** Run it under whatever supervises services on the
  host — the Client is the end that ships its own service integration.
- **It has no user model and no multi-tenancy.** One Server manages one fleet.
