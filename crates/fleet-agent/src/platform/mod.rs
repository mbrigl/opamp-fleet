//! What the Client needs of the host it runs on: the host's own description ([`host`]), the
//! locked buffer of its long-lived secrets ([`locked`]), the marks a process sets on itself at
//! its start ([`process_marks`]), what it persists across restarts ([`storage`]), and what it
//! needs of Windows itself (`win32`).

pub mod host;
pub mod locked;
pub mod process_marks;
pub mod storage;
#[cfg(any(windows, test))]
pub mod win32;
