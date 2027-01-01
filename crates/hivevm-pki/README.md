# hivevm-pki

Keys, certificate signing requests and X.509 certificates for Rust, read with
[x509-parser](https://crates.io/crates/x509-parser) and signed with
[rcgen](https://crates.io/crates/rcgen) on [ring](https://crates.io/crates/ring). It names no
product, reads no configuration format and opens no file: the program hands it the bytes of a
key, a request or a certificate. Every failure is a `hivevm_pki::Error`, whose variants a program
may match and word its own way.

Without features it reads and verifies:

- `hivevm_pki` — what a certificate is known by: the hash of its issuer's name (`name_hash`), its
  serial without separators or leading zeros (`normalize_serial`), and RFC 5280's bound of 20
  octets on a serial; and FIPS 204's lengths of an ML-DSA-65 public key and signature
  (`ML_DSA_65_PUBLIC_KEY_LEN`, `ML_DSA_65_SIGNATURE_LEN`).
- `hivevm_pki::read` — a certificate taken only when its serial fits that bound, its issuer and
  serial, a signature verified with its key, and whether a CA issued it directly; and an Ed25519
  signature checked over a raw 32-byte public key (`ed25519_verifies`).
- `hivevm_pki::key` — a private key: read from and written to PKCS#8 PEM, its public key, its
  fingerprint, and a signature with it. Every decoded copy is wiped on drop.
- `hivevm_pki::csr` — the strict decode of a PEM request, exactly one block and nothing around it,
  and the reading of a URI it asks for.
- `hivevm_pki::ml_dsa` — whether the build carries ML-DSA-65 (`available`), and an ML-DSA-65
  public key read from its bytes or hex and the verification of a signature with it. Without
  `post-quantum` the answer is "absent", reading a key or making one from its seed fails saying
  the build carries no ML-DSA-65, and nothing verifies.

Five features add to it, and none is on by default:

- `ending` — `hivevm_pki::ending`: when a certificate counts as ending, within the days ahead the
  caller names or the last third of a shorter life, and the reading of its end: subject, serial and
  validity.
- `issue` — `hivevm_pki::issue`: a random positive serial of 16 bytes, a life that starts five
  minutes before it is signed, a leaf by its role, and the authority that signs with a CA's
  certificate and a key the program read. A program that only reads certificates leaves it off
  and links no issuing code.
- `pkcs11` — `hivevm_pki::pkcs11`: a PKCS#11 token through
  [cryptoki](https://crates.io/crates/cryptoki): the module loaded and initialised once per
  process, the slot of the one token carrying a label, the user logged in, the DER of the curve
  P-256, a key's point read wrapped or bare, and the `r || s` a token signs written as DER. Each
  failure is a `TokenError`, whose message is a line: a call of the module is named by its
  function and return value.
- `pkcs12` — `hivevm_pki::pkcs12`: a password-protected PKCS#12 file of one private key and its
  certificate, sealed with PBES2 (PBKDF2-HMAC-SHA-256, AES-256-CBC) and an HMAC-SHA-256 MAC at the
  iterations the caller names, and opened over bytes within the caller's bound; and `pem_block`,
  one PEM block written from DER in a buffer wiped on drop.
- `post-quantum` — what `hivevm_pki::ml_dsa` does: ML-DSA-65 of FIPS 204 with
  [ml-dsa](https://crates.io/crates/ml-dsa) and [x509-cert](https://crates.io/crates/x509-cert):
  the public key verifies, a key made from its 32-byte seed or read in the PKCS#8 `seed` form,
  hedged signatures, requests read and built, and with `issue` as well a CA that issues ML-DSA-65
  certificates. The subject and the
  subject alternative names (DNS names, URIs, IP addresses) are the crate's own `Subject` and
  `AltName`, and `certificate_pem` and `request_pem` give the PEM of what is built, so a caller
  names no type of `x509-cert`. ML-DSA-44 and ML-DSA-87 are refused, naming their set. A default
  build carries no ML-DSA code: each of these fails saying the build carries no ML-DSA-65.

## Versions

The crate carries the version of the application it is developed in, below 1.0.

## Licence

Apache-2.0.
