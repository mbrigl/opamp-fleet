//! The stores of a Server on files, as `server` hands them to [`program`](crate::program): the
//! records, the artifacts and the audit record under `data_dir`, and no lease
//! (SRV-ha-server-own-crate §2).

use crate::domain::packages::PackageStore;
use crate::program::{AuditAdapters, Opening, Stores};
use crate::stores::fs::FsBlobStore;
use crate::{FileRecords, RecordStores};

/// The stores of one Server on files.
struct Files {
    records: FileRecords,
    elapsed: crate::clock::Elapsed,
}

/// Opens the stores under the `data_dir` the configuration names. `server` refuses a configuration
/// that names another store before it calls this (SRV-ha-server-own-crate §5).
///
/// # Errors
/// As [`FileRecords::open`].
pub fn open(opening: Opening<'_>) -> Result<Box<dyn Stores + '_>, String> {
    Ok(Box::new(Files {
        records: FileRecords::open(opening.config)?,
        elapsed: opening.elapsed,
    }))
}

impl Stores for Files {
    fn records(&self) -> &dyn RecordStores {
        &self.records
    }

    fn packages(&mut self) -> Result<PackageStore, String> {
        PackageStore::with_backend(
            self.records.packages()?,
            Box::new(FsBlobStore::open(&self.records.0)?),
            self.elapsed.clone(),
        )
    }

    fn audit(&self, signed: bool) -> Result<AuditAdapters, String> {
        crate::audit_in_files(&self.records.0, signed)
    }
}
