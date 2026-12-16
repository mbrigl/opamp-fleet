# hivevm-tls

TLS 1.3 for Rust on [rustls](https://crates.io/crates/rustls) with the
[ring](https://crates.io/crates/ring) provider, never a system library, for both ends of a
connection, and the HTTPS clients built on it. It names no product, reads no configuration format
and opens no file: the program hands it PEM bytes.

Without features it holds:

- `hivevm_tls::provider()` — the ring provider with the three TLS 1.3 suites and no other, those
  with a 256-bit key first: AES-256-GCM, ChaCha20-Poly1305, then AES-128-GCM.
  `install_ring_provider()` installs it as the process-wide provider, so a TLS stack that builds
  its own configuration cannot negotiate TLS 1.2 either.
- `server_builder()` and `client_builder()` — rustls configuration builders pinned to that
  provider and to TLS 1.3. A server offers no P-384 for the key exchange, because rustls would
  take it before X25519 since 0.23.49.
- `certificates`, `first_certificate`, `private_key` and `root_store` — the PEM readers. A file
  that holds no certificate or no key is an error, not an empty result.
- `Identity` — a certificate chain and its key as PEM. The key is wiped when the identity is
  dropped.

Two features add to it, and neither is on by default:

- `client` — `hivevm_tls::client`: `ClientTls`, which CAs a client trusts and what it presents;
  `Timeouts`; and the HTTPS clients built from them with
  [reqwest](https://crates.io/crates/reqwest): TLS 1.3 alone, no redirect followed, no proxy
  read from the environment or the platform, bounded by their timeouts. Without a CA of its own
  a client trusts the web roots of
  [webpki-roots](https://crates.io/crates/webpki-roots).
- `post-quantum` — the hybrid key exchange X25519MLKEM768, offered first in front of ring's
  X25519, P-256 and P-384, with ML-KEM-768 from
  [libcrux-ml-kem](https://crates.io/crates/libcrux-ml-kem); and ML-DSA-65 of FIPS 204 in the
  provider: a verification algorithm under `0x0905` and a key provider that loads an ML-DSA-65
  key in the PKCS#8 `seed` form with [hivevm-pki](https://crates.io/crates/hivevm-pki). A client
  whose CA file holds an ML-DSA-65 CA accepts only a chain that ends at one and is signed with
  ML-DSA-65 throughout. A default build carries no ML-DSA and no ML-KEM code.

Every build answers what it carries: `hivevm_tls::offers_x25519mlkem768()` whether the provider
offers the hybrid, and `hivevm_tls::ml_dsa::available()` whether it verifies and loads ML-DSA-65.
An application passes these answers to what differs with them, and `hivevm_tls::ml_dsa::issuer_of`
reads the issuer of a certificate in every build.

## Versions

The crate carries the version of the application it is developed in, below 1.0.

## Licence

Apache-2.0.
