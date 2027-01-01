# hivevm-transport

The connections every end shares, below any protocol. It names no product and reads no
configuration format.

Without features it holds:

- `hivevm_transport::loopback` — the rule that plaintext goes to the loopback IP literals
  `127.0.0.1` and `::1` alone. `check_url` accepts `wss://` and `https://` anywhere, and `ws://`
  and `http://` only to one of those literals. A host name is never loopback, not even
  `localhost`, because a name can be made to resolve anywhere. `is_plaintext`, `host_of` and
  `is_loopback_literal` are the parts it is built from.
- `hivevm_transport::rate` — the token buckets a sender's messages are counted in. A `Table` holds
  a bounded number of buckets by key; a bucket holds `burst` tokens, gains `rate` of them a second
  and starts full, and a full table forgets the bucket used least recently. `peer_key` counts an
  IPv6 address by its `/64` and an IPv4-mapped one as IPv4. The caller hands in the time in
  milliseconds, so it reads no clock.

A build without a feature has no dependency. The features `response`, `client` and `server`
exist, and none is on by default.

Behind `server` it holds the listener a server serves an axum router on:

- `hivevm_transport::server::listen` — TLS 1.3 from a certificate, a key and a client-certificate
  rule (none, optional, or required against a CA), built with
  [hivevm-tls](https://crates.io/crates/hivevm-tls). A 10-second TLS handshake and a 30-second
  header read, with the timer hyper needs for it. A cap on the connections it holds and on the new
  ones it takes a second; past the rate, and past the cap where it answers, a `503` with a spread
  `Retry-After` over HTTP/1.1 alone, and past a budget of such answers a close on accept. HTTP/2
  with at most 100 streams and a ping. The verified peer certificate and the peer address in every
  request. A handle that drains every listener it serves within a time the application states, or
  spreads the closing of their WebSocket sessions over a window. Plaintext is refused on any address
  but the loopback literals.
- `hivevm_transport::server::pace` — the floor every request body, every WebSocket message and
  every write is held to: 64 KiB in every 60 seconds once one has begun, or the body is answered
  `408`, the connection ends, or the WebSocket session is closed with `1008`. A server chooses
  other floors with `Listener::with_pace`.
- `hivevm_transport::server::upgrade` — the paced WebSocket upgrade a route upgrades through.
  `Upgrade::check` checks the opening handshake as RFC 6455 asks; the route then accepts or
  refuses the connection by the request's headers and extensions; `Upgrade::accept` answers `101`,
  takes the connection over through hyper and runs the route's session with a `Socket`. The
  socket reads the frames through a reader that follows their headers, holds every data message
  to the listener's floor, and asks the session to close with `1008` below it and with `1001` when
  the listener's drain reaches it. Its writes are held to the write floor, and its `close` reads
  what the peer still sends after the close frame, for up to a second and 4 MiB. A session on a
  listener is one of its sessions, which a drain closes and a shutdown waits for.

A listener serves a second, ML-DSA identity to a peer that names its CA where the application
passes `hivevm_tls::ml_dsa::available()` and it answers yes: a build in which `hivevm-tls` has its
feature `post-quantum`. Otherwise it refuses that identity, naming the feature.

Behind `client` it holds what a client shares with every other:

- `hivevm_transport::client::Backoff` — the wait between attempts to connect: exponential from one
  second to a minute, with equal jitter, half the step plus a random share of the other half, so a
  fleet that lost its server together does not come back on the same instants. The first wait
  after a connection that stood was lost is drawn over 30 seconds, from zero. A wait a server
  names is waited, floored at the next step and capped at 300 seconds.
- `hivevm_transport::client::ws::open` — the opening of a WebSocket, with its socket type
  `Socket` and its error `Connect`. It takes the endpoint, the headers of the upgrade request,
  the TLS connector, the message limit, a bound and an optional local address. One bound holds
  the name's resolution, and one bound holds each address in turn, the TCP connection, the TLS
  handshake and the upgrade together. An address not reached gives way to the next; an address
  that answered ends the attempt with its answer. The TLS server name and the `Host` header are
  the endpoint's name. It is `open_through` without a proxy.
- `hivevm_transport::proxy::Proxy` — the one HTTP proxy a client reaches off the loopback through.
  `Proxy::parse` reads `http://<host>:<port>` and refuses any other scheme, user information, a
  path, a query, a fragment and a missing port. `Proxy::tunnels` decides, for a URL, whether a
  connection to it goes through the proxy: a host that is a loopback IP literal, in `127.0.0.0/8`
  or `::1`, never does, nor a host its no-proxy list names, and every other host does, without
  resolving a name. `Proxy::bypassing` sets that list: exact names, suffixes that start with a dot,
  IP addresses and CIDR networks, matched against the host as the URL writes it; any other form
  is refused, naming the entry. `Proxy::with_basic` makes every `CONNECT` carry
  `Proxy-Authorization: Basic`, to a proxy on a loopback IP literal alone; the value is built once,
  held in a buffer wiped on drop, and neither `Debug` nor `Display` shows it.
- `hivevm_transport::client::ws::open_through` — `open`, through a `Proxy` where the proxy's
  decision sends the endpoint through it. It resolves the proxy's name within the bound and tries
  each of its addresses in turn: the TCP connection, a `CONNECT` for the endpoint's host as
  written and its port, the proxy's answer head read within 8 KiB, the TLS handshake and the
  upgrade together within one bound, on the same TCP stream, so the socket type stays. A proxy
  that answers anything but a `200`, a head past 8 KiB or bytes past the head ends the attempt
  with `Connect::Tunnel`; a `407` says the proxy demands credentials, or refused the ones it was
  sent. A plaintext endpoint the
  proxy would carry is refused. It and `open` are the crate's one way to open a WebSocket.
- `hivevm_transport::client::https::builder` and `client` — every HTTPS client: the builder of
  [hivevm-tls](https://crates.io/crates/hivevm-tls) with a custom reqwest proxy whose function is
  `Proxy::tunnels`, so an `https://` URL it decides for goes through the proxy as a `CONNECT`
  tunnel and every other URL goes directly; no plaintext request is ever forwarded. Without a
  proxy, reqwest's proxies are off. Either way no proxy variable of the environment is read. The
  `CONNECT` falls within the client's bound on connecting. reqwest drops bytes that arrive in the
  same read as the answer head, where `open_through` refuses them.
- `hivevm_transport::client::ws::Liveness` — the watch on a silent WebSocket. It reads the socket
  within a `Silence`, the ping and end bounds, and tells the caller to ping once nothing arrived
  for the ping bound and to end the connection once nothing arrived for the end bound. A pong is a
  sign of life as much as a message. The caller pings and ends in its own way.

`client` turns on `response`, which holds what a client reads of an HTTP response with
[reqwest](https://crates.io/crates/reqwest), and adds `reqwest` alone:

- `hivevm_transport::response::read_within` — a response's body read into memory within a limit.
  A body whose `Content-Length` states more than the limit is refused before it is read; any
  other is abandoned at the first chunk past the limit. Its error, `ReadError`, says which of the
  two it was, or that the read failed, so each caller words the refusal itself.
- `hivevm_transport::response::retry_after` — the `Retry-After` of a header map in delta-seconds.
  The map is `http`'s, so the response of a refused WebSocket handshake serves as well.
- `hivevm_transport::response::retry_after_seconds` — a `Retry-After` value in delta-seconds; an
  HTTP date or anything else is `None`.

Every WebSocket either side opens takes one configuration: the message limit, the frame limit
moved with it, and a read buffer of 4 KiB.

## Versions

The crate carries the version of the application it is developed in, below 1.0.

## Licence

Apache-2.0.
