# fleet-transport

The connections every end shares, below any protocol. It names no product and reads no
configuration format.

Without features it holds:

- `fleet_transport::loopback` — the rule that plaintext goes to the loopback IP literals
  `127.0.0.1` and `::1` alone. `check_url` accepts `wss://` and `https://` anywhere, and `ws://`
  and `http://` only to one of those literals. A host name is never loopback, not even
  `localhost`, because a name can be made to resolve anywhere. `is_plaintext`, `host_of` and
  `is_loopback_literal` are the parts it is built from.

A build without a feature has no dependency. The features `response`, `client`, `server` and
`post-quantum` exist, and none is on by default.

Behind `server` it holds the listener a server serves an axum router on:

- `fleet_transport::server::listen` — TLS 1.3 from a certificate, a key and a client-certificate
  rule (none, optional, or required against a CA), built with
  [fleet-tls](https://crates.io/crates/fleet-tls). A 10-second TLS handshake and a 30-second header
  read, with the timer hyper needs for it. A cap on the connections it holds and on the new ones
  it takes a second; past the rate, and past the cap where it answers, a `503` with a spread
  `Retry-After` over HTTP/1.1 alone, and past a budget of such answers a close on accept. HTTP/2
  with at most 100 streams and a ping. The verified peer certificate and the peer address in
  every request. A handle that drains every listener it serves within a time the application
  states, or spreads the closing of their WebSocket sessions over a window. Plaintext is refused
  on any address but the loopback literals.
- `fleet_transport::server::pace` — the floor every request body, every WebSocket message and
  every write is held to: 64 KiB in every 60 seconds once one has begun, or the body is answered
  `408`, the connection ends, or a WebSocket server closes with `1008`.

With `post-quantum`, which turns on that of `fleet-tls`, a listener serves a second, ML-DSA
identity to a peer that names its CA.

Behind `client` it holds what a client shares with every other:

- `fleet_transport::client::Backoff` — the wait between attempts to connect: exponential from one
  second to a minute, with equal jitter, half the step plus a random share of the other half, so a
  fleet that lost its server together does not come back on the same instants. The first wait
  after a connection that stood was lost is drawn over 30 seconds, from zero. A wait a server
  names is waited, floored at the next step and capped at 300 seconds.
- `fleet_transport::client::ws::open` — the opening of a WebSocket, with its socket type
  `Socket` and its error `Connect`. It takes the endpoint, the headers of the upgrade request,
  the TLS connector, the message limit, a bound and an optional local address. One bound holds
  the name's resolution, and one bound holds each address in turn, the TCP connection, the TLS
  handshake and the upgrade together. An address not reached gives way to the next; an address
  that answered ends the attempt with its answer. The TLS server name and the `Host` header are
  the endpoint's name. `connect` and `connect_from` open one WebSocket without a bound.

`client` turns on `response`, which holds what a client reads of an HTTP response:

- `fleet_transport::response::retry_after_seconds` — a `Retry-After` in delta-seconds; an HTTP
  date or anything else is `None`.

Behind `client` or `server`, `fleet_transport::websocket` holds the one configuration of every
WebSocket either side opens.

Some items of `server::pace`, `server::listen`, `websocket` and `client` are public only so that a
WebSocket server or client in another crate can read the floor and the sessions from the request
it upgrades, floor a named wait, or act on a silent WebSocket. They are hidden from the
documentation and are no stable API; a paced WebSocket upgrade and a liveness helper of this crate
replace them.

## Versions

The crate carries a version of its own, below 1.0, apart from the product it is built in.

## Licence

Apache-2.0.
