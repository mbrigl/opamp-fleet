//! What names a build of a program: its version (`version`) and the platform it runs on
//! (`platform`). Text in, text out: the crate reads no configuration format, and opens no file
//! but behind its feature `build`.
//!
//! Behind its feature `build`, the module `build` is what a program's build script stamps its
//! version with, read from the git repository the program is built in. A crate turns `build` on
//! only under `[build-dependencies]`, so the repository's reader reaches no program.

// DEV-libraries-packaged-before-published §2 and §4: a `hivevm-` library of its own, which names no
// other crate of the workspace (§8).

#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "build")]
#[cfg_attr(docsrs, doc(cfg(feature = "build")))]
pub mod build;
pub mod platform;
pub mod version;
