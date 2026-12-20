//! The adapters of the storage ports and the audit record: the filesystem, S3, the audit
//! log, its export and its signed checkpoints (SRV-server-grouped-and-ranked §1). PostgreSQL stands
//! in `fleet-server-ha` (SRV-ha-server-own-crate §2).

pub mod audit_export;
pub mod audit_log;
pub mod bridge;
pub mod checkpoint;
pub mod fs;
pub mod s3;
pub mod sections;
