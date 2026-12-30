//! What names a build of a program: its version (`version`) and the platform it runs on
//! (`platform`). Text in, text out: the crate opens no file and reads no configuration format.

// DEV-client-server-own-repositories §2 and §4: a `hivevm-` library of its own, which names no
// other crate of the workspace (§8).

#![forbid(unsafe_code)]

pub mod platform;
pub mod version;
