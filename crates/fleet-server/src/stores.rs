//! The adapters of the storage ports and the audit record on one Server: the filesystem, the audit
//! log, its export and its signed checkpoints (SRV-groups-ranked-stores-behind-ports §1).
//! PostgreSQL and S3 stand in `fleet-server-ha` (SRV-ha-server-own-crate §2).

pub mod audit_export;
pub mod audit_log;
pub mod checkpoint;
pub mod fs;
pub mod sections;
