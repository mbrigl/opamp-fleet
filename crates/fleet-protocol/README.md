# fleet-protocol

The contract of opamp-fleet beside OpAMP: what two of a Client, a Server and the operator tool must
read alike, and the OpAMP specification does not define. It opens no file and no connection, spawns
no task and reads no clock.

- `floors` — the two paths a Server and a Gateway serve the package floors on,
  `/v1/package-floors` and `/v1/package-floors/ml-dsa-65`, and their bodies: a JSON object that maps
  an Agent type to its floor, read (`read`, `read_pairs`) and written (`write`, `write_pairs`). A
  reader ignores a field it does not know, so a Client reads the floors of a later Server.
- `download` — the route a Server and a Gateway serve an artifact on,
  `/api/v1/packages/{agent_type}/{version}/file`, the path a Server offers on it (`path`,
  `is_path`), and the `Range` a resumed download asks with (`range`) and the `Content-Range` it is
  answered with (`ranged`, `content_range`, `read_content_range`).
- `enrolment_token` — the form of an enrolment token, `ofe1.<id>.<secret>`, written into a zeroized
  buffer (`write`) and split into its two parts (`parts`); what the parts must be is the Server's.
- `host` — the URI prefix that names a certificate's host, `urn:opamp-fleet:host:`, and the host
  a certificate that names none is taken for (`derived`); `host::read` reads the host a
  certificate names.
- `renewal` and `bootstrap_proof` — the proofs a renewal and an enrolment by a bootstrap
  certificate carry in a request's SAN URIs, `urn:opamp-fleet:renewal:v1:` and
  `urn:opamp-fleet:bootstrap:v1:`: what their key signs (`statement`) and their content (`encode`,
  `decode`). `csr` reads one from a request and refuses a request that carries both
  (`ProofError`).
- `revocation_list` — the path a Server serves the Gateways' list of revoked certificates on,
  `/v1/gateway/revocations`, and its body. A reader ignores a field it does not know.
- `package` — what a package signature and a floor signature cover, `opamp-fleet-package-v1` and
  `opamp-fleet-floor-v1` with the Agent type, the version and, of a package, the artifact's SHA-256
  (`statement`, `floor_statement`), the attribute an Agent asks for both signatures by
  (`SIGNATURE_ATTRIBUTE`, `SIGNATURE_HYBRID`), the sizes of a pair, and the hex form of an
  ML-DSA-65 public key (`ml_dsa_public_key`, refusing with `KeyError`); `package::pair` checks a
  pair, refusing a key with `DecodeError`.
- `attributes` — this project's own attribute keys, `supervisor.*`, and the Client's Agent type,
  `supervisor`.
- `signing_file` — the two formats of the signing file, `opamp-fleet-signing-v1` and
  `opamp-fleet-signing-v2`, and their fields (`FIELDS`, `ENTRY_FIELDS`), read refusing a field it
  does not know (`read`) and written as `opamp-fleetctl` writes them (`write`); what a file must be
  to be signed is the tool's.
- `pkcs12` — the rule a bootstrap file's password keeps, 8 to 128 characters and no control
  character (`check_password`, refusing with `PasswordError`); `pkcs12::file` seals a certificate
  and its key in a PKCS#12 file, PBES2 with AES-256 and a SHA-256 MAC (`seal`), and opens one
  within 64 KiB to the key in a buffer wiped on drop (`open`).
- `identity` — a bootstrap identity as PEM (`BootstrapIdentity`); `identity::pkcs12::open` opens a
  `bootstrap.p12` to it, telling a wrong password apart (`OpenError`).
- `naming` — what a certificate is called: the bounds of a common name, an organisation and a
  product (`check_product`, `check_organization`, refusing with `NameError`), the default product
  `OpAMP Fleet`, and the name of a leaf from its CA's, ` CA` turned into ` Certificate`
  (`leaf_common_name`).

## Fixed examples

Each item of the contract has fixed examples under `examples/`, and a test of this crate reads
each: `tests/examples.rs` fails when an item has none, when no test names one, or when a file
there belongs to no item. An end in another language tests against the same files. It reads each
body or file and expects what is listed below. It writes the same values and compares them with
the file byte for byte. For a signature, it verifies the given signature over the given statement
with the public key in the example.

`examples/` holds each body as an end sends it, byte for byte with no newline after it, and each
file as an end writes it, for a program in any language to read. The signatures of the floors and
of the signing files are bytes made for the example, of no key.

- `floors.json` — a body of `/v1/package-floors`;
- `floor-pairs.json` — a body of `/v1/package-floors/ml-dsa-65`;
- `floors-of-a-later-release.json` — a body of `/v1/package-floors` with a field this release does
  not know, which a reader ignores;
- `download-path.txt` — the path a Server offers an artifact on, which a Client resolves against
  its endpoint;
- `range.txt` — the `Range` a resumed download asks with;
- `content-range.txt` and `content-range-past-the-end.txt` — the `Content-Range` of a `206` and of
  a `416`;
- `enrolment-token.txt` — an enrolment token, made for the example and of no Server;
- `host-certificate.pem` and `host.txt` — a client certificate that names its host, and the host;
- `hostless-certificate.pem` and `derived-host.txt` — a certificate that names no host, and the
  host it is taken for, derived from its issuer and serial;
- `renewal-request.pem` — a certificate signing request with a renewal proof of
  `host-certificate.pem`;
- `ml-dsa-renewal-request.pem` — the same of an ML-DSA-65 key and an ML-DSA-65 certificate;
- `bootstrap-request.pem` — a certificate signing request with a bootstrap proof of
  `hostless-certificate.pem`;
- `revocation-list.json` — a body of `/v1/gateway/revocations` naming both certificates;
- `revocation-list-of-a-later-release.json` — the same with fields this release does not know,
  which a reader ignores;
- `signing-file-v1.json` and `signing-file-v2.json` — a signing file signed with the Ed25519 key
  alone and with both keys, as `opamp-fleetctl package sign --signing-info` writes it. A signing
  file is a file an operator keeps, so each ends with a newline;
- `package-statement.txt` and `floor-statement.txt` — what a package signature and a floor
  signature cover, of the Agent type `io.opentelemetry.collector` at `1.2.3` and the artifact whose
  SHA-256 the signing files name. Each line ends with a newline, the last one too;
- `ed25519-public-key.hex` and `ml-dsa-65-public-key.hex` — the two public keys the signatures of
  the examples are made with;
- `package-signature.hex` and `floor-signature.hex` — the Ed25519 signature over each statement;
- `package-signature-pair.hex` and `floor-signature-pair.hex` — the pair over each, the Ed25519
  signature and then the ML-DSA-65 one;
- `client-attributes.txt` and `managed-attributes.txt` — what a Client's own Agent and the Agent of
  a Managed Process report under this project's keys, one `key=value` per line: the Agent type as
  `service.name`, a kind the build carries, the ask for both signatures, and the version of the
  Package a Supervisor installed;
- `bootstrap.p12` and `bootstrap-certificate.pem` — a bootstrap file sealed under the password
  `the example's password`, and the certificate it holds beside the certificate's key;
- `bootstrap-openssl-3.p12` and `bootstrap-openssl-3-legacy.p12` — a bootstrap file OpenSSL 3
  writes by default, which opens, and one it writes with `-legacy`, which is refused, both under
  the password `fuzzing password`;
- `ca-common-name.txt` and `leaf-common-name.txt` — the common name of a CA, and the name of the
  certificates it signs.

A PEM file ends with a newline, as an end writes it. The keys of the PEM files and of the
signatures were made for the example and kept nowhere, so a request or a signature proves only what
the example shows.
