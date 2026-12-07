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

Behind `client` or `server`, `fleet_transport::websocket` holds the one configuration of every
WebSocket either side opens. `client` holds nothing more yet, and `response` nothing.

Some items of `server::pace`, `server::listen` and `websocket` are public only so that a
WebSocket server in another crate can read the floor and the sessions from the request it
upgrades. They are hidden from the documentation and are no stable API; a paced WebSocket upgrade
of this crate replaces them.

## Versions

The crate carries a version of its own, below 1.0, apart from the product it is built in.

## Licence

Apache-2.0.
