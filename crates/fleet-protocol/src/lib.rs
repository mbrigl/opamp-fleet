//! The contract of opamp-fleet beside OpAMP: what two of a Client, a Server and the operator tool
//! must read alike, and the OpAMP specification does not define. It opens no file and no
//! connection, spawns no task and reads no clock.
//!
//! - `floors` — the two paths the package floors are served on, and their bodies.
//! - `download` — the route an artifact is downloaded on, and the range a download is resumed with.
//! - `enrolment_token` — the form of an enrolment token.
//! - `host` — the URI that names a certificate's host, and the host one that names none is taken
//!   for; `host::read` reads it from a certificate.
//! - `renewal` and `bootstrap_proof` — the proofs a renewal and an enrolment request carry, and
//!   `csr`, which reads them from a request.
//! - `revocation_list` — the path and the body of the list of revoked certificates a Gateway reads.
//! - `signing_file` — the two formats of the signing file an operator signs a Package with.
//! - `package` — what a package signature and a floor signature cover, and `package::pair`, the
//!   check of a signature pair.
//! - `attributes` — this project's own attribute keys, `supervisor.*`, and the Client's Agent type.
//!
//! Each body and file comes with a fixed example under `examples/`, the bytes an end sends or
//! writes, which a program in another language can read.

// DEV-client-server-own-repositories §12: the contract, each part once; §15: a reader of a body
// no signature covers ignores a field it does not know; §16: the fixed examples.

#![forbid(unsafe_code)]

pub mod attributes;
pub mod bootstrap_proof;
pub mod csr;
pub mod download;
pub mod enrolment_token;
pub mod floors;
pub mod host;
pub mod package;
pub mod renewal;
pub mod revocation_list;
pub mod signing_file;
