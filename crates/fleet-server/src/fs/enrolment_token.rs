//! The enrolment tokens on the filesystem (SEC-enrolment-by-token §7): the default adapter behind
//! [`EnrolmentTokenStore`](crate::enrolment_token::EnrolmentTokenStore).

use std::path::{Path, PathBuf};

use crate::enrolment_token::{EnrolmentTokenStore, Persisted};

/// `<data_dir>/enrolment-tokens.json`, owner-only, replaced in one step and synced before the act
/// that changed it is answered. It holds the hash of each secret, never a secret.
pub struct FsEnrolmentTokenStore {
    path: PathBuf,
}

impl FsEnrolmentTokenStore {
    /// The store in the data directory `root`.
    #[must_use]
    pub fn open(root: &Path) -> Self {
        FsEnrolmentTokenStore {
            path: root.join(super::ENROLMENT_TOKENS),
        }
    }
}

impl EnrolmentTokenStore for FsEnrolmentTokenStore {
    fn load(&self) -> Result<Persisted, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("cannot parse {}: {e}", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Persisted::default()),
            Err(e) => Err(format!("cannot read {}: {e}", self.path.display())),
        }
    }

    fn save(&self, persisted: &Persisted) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(persisted).expect("the tokens serialize");
        super::replace_owner_only(&self.path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootstrap::Subject;
    use crate::enrolment_token::EnrolmentTokens;
    use std::sync::Arc;

    struct Fixed;
    impl crate::fleet::Clock for Fixed {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    /// The tokens persist in `enrolment-tokens.json`, owner-only, holding the hash of each secret
    /// and never the secret; tokens opened on it again admit the same token; a file that does not
    /// parse fails the open naming it.
    /// Verifies: SEC-enrolment-by-token, SRV-state-stores-contract-pair
    #[test]
    fn the_tokens_persist_in_enrolment_tokens_json_as_hashes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let open = || {
            EnrolmentTokens::open_on(
                Arc::new(Fixed),
                Arc::new(crate::token_secrets::SystemSecrets),
                Box::new(FsEnrolmentTokenStore::open(dir.path())),
            )
        };
        let issued = open()
            .expect("open")
            .issue(
                &Subject {
                    organization: Some("Acme".to_string()),
                    organizational_unit: Some("Plant 7".to_string()),
                    ..Subject::default()
                },
                None,
                None,
            )
            .expect("issue");
        let path = dir.path().join("enrolment-tokens.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let stored = std::fs::read_to_string(&path).expect("read");
        let secret = issued.token.rsplit('.').next().expect("secret").to_string();
        assert!(!stored.contains(&secret), "{stored}");
        assert!(!stored.contains(issued.token.as_str()), "{stored}");
        assert!(stored.contains("secret_sha256"), "{stored}");
        let authorization = format!("Bearer {}", issued.token.as_str());
        let admitted = open()
            .expect("reopen")
            .admit(Some(authorization.as_bytes()))
            .expect("admitted after a reopen");
        assert_eq!(admitted.id, issued.id);

        std::fs::write(&path, "{").expect("corrupt");
        let error = open().map(|_| ()).expect_err("refused");
        assert!(error.contains("enrolment-tokens.json"), "{error}");
    }
}
