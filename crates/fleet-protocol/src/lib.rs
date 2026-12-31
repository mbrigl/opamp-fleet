//! The contract of opamp-fleet beside OpAMP: what two of a Client, a Server and the operator tool
//! must read alike, and the OpAMP specification does not define. It opens no file and no
//! connection, spawns no task and reads no clock.
//!
//! - `floors` — the two paths the package floors are served on, and their bodies.
//!
//! Each body comes with a fixed example under `examples/`, the bytes an end sends, which a program
//! in another language can read.

// DEV-client-server-own-repositories §12: the contract, each part once; §15: a reader of a body
// no signature covers ignores a field it does not know; §16: the fixed examples.

#![forbid(unsafe_code)]

pub mod floors;
