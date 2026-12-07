# fleet-transport

The connections every end shares, below any protocol. It names no product and reads no
configuration format.

Without features it holds:

- `fleet_transport::loopback` — the rule that plaintext goes to the loopback IP literals
  `127.0.0.1` and `::1` alone. `check_url` accepts `wss://` and `https://` anywhere, and `ws://`
  and `http://` only to one of those literals. A host name is never loopback, not even
  `localhost`, because a name can be made to resolve anywhere. `is_plaintext`, `host_of` and
  `is_loopback_literal` are the parts it is built from.

A build without a feature has no dependency.

The features `response`, `client`, `server` and `post-quantum` exist, none on by default, and add
nothing yet.

## Versions

The crate carries a version of its own, below 1.0, apart from the product it is built in.

## Licence

Apache-2.0.
