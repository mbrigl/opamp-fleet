//! The adapters of the storage ports and the audit record: the filesystem, PostgreSQL, S3, the
//! audit log, its export and its signed checkpoints (SRV-server-grouped-by-concern §1).

pub mod audit_export;
pub mod audit_log;
pub mod bridge;
pub mod checkpoint;
pub mod fs;
pub mod postgres;
pub mod s3;
pub mod sections;
