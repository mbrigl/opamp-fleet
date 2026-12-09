# The OpAMP core apart from its drivers, in two steps

**Kind:** idea.

**Observed.** On 2026-12-09 the human asked for the OpAMP protocol, and the transport with its
TLS and certificates, to stand each on its own, with a layer of their own that joins them. The
aim is order in the project's own house. Whether anyone outside will use the crates cannot be
told today.

Half of that cut exists already. `opamp` without a feature is the wire layer of
[DEV-nine-crates-transport-apart §1](../adr/DEV-nine-crates-transport-apart.md): `proto`,
`frame`, `endpoint`, `uid`, `attributes` and `BASELINE`, on `prost`, `uuid` and `flate2` alone.
Its coupling to the transport sits only in the features `client` and `server`
([DEV-nine-crates-transport-apart §3](../adr/DEV-nine-crates-transport-apart.md)), and
[DEV-nine-crates-transport-apart §26](../adr/DEV-nine-crates-transport-apart.md) lets `opamp`
name `fleet-tls` and `fleet-transport`. A feature keeps the direction by convention: with the
feature on, nothing stops a `use fleet_transport` in the wrong module. The two state machines are
nearly free of input and output already:

- `opamp::client::protocol` names `tracing`, and its tests name `fleet_transport`'s `Backoff`;
- `opamp::server::protocol` names only `opamp` and the standard library.

Both sit behind the features all the same.

**The direction the human agreed with.**

1. **Step 1, the protocol logic into the core.** `client::protocol` and `server::protocol` move
   out of the features into the featureless core. Their tests then run without a network. No
   crate is added. The project may stop after this step.
2. **Step 2, the drivers into a crate of their own.** `client::ws`, `client::http`,
   `client::connection` and `server` move into a new crate, working name `opamp-connect`, which
   depends on `opamp` and on `fleet-transport`. `opamp` loses its features `client` and `server`
   and every dependency they bring. The crate boundary then keeps the direction, and the compiler
   decides it.
3. **The core takes the time as an argument.** It reads no clock and sets no timer. Timers,
   sleeps and the reconnect stay in `opamp-connect`. A core that knows no time at all and only
   names its next deadline was weighed; it would rebuild the heartbeat and the reconnect for
   little further gain.
4. **The backoff stays in `fleet-transport`.** It is not the connection's alone:
   - `fleet-server` takes it for S3 (`s3.rs`) and in `fleet.rs` and `fleet/held.rs`;
   - `fleet-agent` takes it for packages (`packages.rs`) and in `supervisor/process.rs`.

   In the OpAMP layer, the Server's S3 code would depend on OpAMP.

**Left out on purpose.**

- **A generic driver layer over traits** (a `Transport`, a `Clock`), for a stack of another's
  choosing such as hyper or actix. It pays ahead for users nobody can name. Step 2's boundary is
  where such traits would go later.
- **Neutral names** for `fleet-transport` and `fleet-tls`. They cost work only while nothing is
  published, and wait until an outside user is in sight.

**Where.**

- `crates/opamp/src/client/` and `crates/opamp/src/server.rs`, `crates/opamp/Cargo.toml`, and
  the imports of `fleet-agent`, `fleet-server` and the interop tests;
- an ADR that supersedes
  [DEV-nine-crates-transport-apart](../adr/DEV-nine-crates-transport-apart.md), at least its
  clauses 1, 3, 7, 8, 11 and 26, and its tests of the dependency direction;
- the published API of `opamp` breaks at step 2, a minor version up from 0.20.

**Not verified.**

- How much of `client::ws` and `client::http` is protocol logic that belongs in the core rather
  than in the driver.
- Whether `server` holds axum so closely that only a "message in, answer out" function of the
  core can stay outside `opamp-connect`.
- Whether the name `opamp-connect` is free on crates.io.
