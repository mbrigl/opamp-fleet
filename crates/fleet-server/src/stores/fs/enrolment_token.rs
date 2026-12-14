//! The enrolment tokens on the filesystem (SEC-enrolment-bootstrap-or-token §13): the default
//! adapter behind [`EnrolmentTokenStore`](crate::trust::enrolment_token::EnrolmentTokenStore).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::trust::enrolment_token::{file_in, EnrolmentTokenStore, Filing, Persisted, Token};

/// `<data_dir>/enrolment-tokens.json`, owner-only, replaced in one step and synced before the act
/// that changed it is answered. It holds the hash of each secret, never a secret. The Server is
/// the file's only writer, so it reads the file once, at its first act, and answers from memory
/// after that (SRV-state-stores-contract-pair §3). One lock orders the acts: each decides on what
/// is held, writes the file, and only then holds the change.
pub struct FsEnrolmentTokenStore {
    path: PathBuf,
    held: Mutex<Option<Persisted>>,
}

impl FsEnrolmentTokenStore {
    /// The store in the data directory `root`; the file is read at the first act.
    #[must_use]
    pub fn open(root: &Path) -> Self {
        FsEnrolmentTokenStore {
            path: root.join(super::ENROLMENT_TOKENS),
            held: Mutex::new(None),
        }
    }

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

    /// Answers `read` on the tokens held, read from the file first where nothing is held yet.
    fn read<T>(&self, read: impl FnOnce(&[Token]) -> T) -> Result<T, String> {
        let mut held = self.held.lock().expect("token record lock");
        if held.is_none() {
            *held = Some(self.load()?);
        }
        Ok(read(&held.as_ref().expect("held").tokens))
    }

    /// Lets `change` decide on a copy of the tokens held, and where it says they changed, writes
    /// the copy to the file and then holds it, all under the lock: a write that fails changes
    /// nothing.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Token>) -> (T, bool)) -> Result<T, String> {
        let mut held = self.held.lock().expect("token record lock");
        if held.is_none() {
            *held = Some(self.load()?);
        }
        let mut changed = held.clone().expect("held");
        let (answer, wrote) = change(&mut changed.tokens);
        if wrote {
            self.save(&changed)?;
            *held = Some(changed);
        }
        Ok(answer)
    }
}

impl EnrolmentTokenStore for FsEnrolmentTokenStore {
    fn list(&self) -> Result<Vec<Token>, String> {
        self.read(|tokens| {
            let mut tokens = tokens.to_vec();
            tokens.sort_by(|a, b| (a.issued_ms, &a.id).cmp(&(b.issued_ms, &b.id)));
            tokens
        })
    }

    fn get(&self, id: &str) -> Result<Option<Token>, String> {
        self.read(|tokens| tokens.iter().find(|token| token.id == id).cloned())
    }

    fn insert(&self, token: &Token) -> Result<(), String> {
        self.change(|tokens| {
            tokens.retain(|kept| kept.id != token.id);
            tokens.push(token.clone());
            ((), true)
        })
    }

    fn remove(&self, id: &str) -> Result<bool, String> {
        self.change(|tokens| {
            let before = tokens.len();
            tokens.retain(|token| token.id != id);
            let removed = tokens.len() < before;
            (removed, removed)
        })
    }

    fn file(&self, id: &str, key: &str, now_ms: u64) -> Result<Filing, String> {
        self.change(|tokens| {
            let filing = file_in(tokens, id, key, now_ms);
            (filing, filing == Filing::Filed)
        })
    }

    fn unfile(&self, id: &str, key: &str) -> Result<(), String> {
        self.change(|tokens| {
            let mut changed = false;
            for token in tokens.iter_mut().filter(|token| token.id == id) {
                let before = token.filed.len();
                token.filed.retain(|filed| filed != key);
                changed |= token.filed.len() < before;
            }
            ((), changed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::bootstrap::Subject;
    use crate::trust::enrolment_token::EnrolmentTokens;
    use std::sync::Arc;

    struct Fixed;
    impl crate::domain::time::Clock for Fixed {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    /// The tokens persist in `enrolment-tokens.json`, owner-only, holding the hash of each secret
    /// and never the secret; tokens opened on it again admit the same token; a file that does not
    /// parse fails the open naming it.
    /// Verifies: SEC-enrolment-bootstrap-or-token, SRV-state-stores-contract-pair
    #[test]
    fn the_tokens_persist_in_enrolment_tokens_json_as_hashes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let open = || {
            EnrolmentTokens::open_on(
                Arc::new(Fixed),
                Arc::new(crate::trust::token_secrets::SystemSecrets),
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
            .expect("the store reads")
            .expect("admitted after a reopen");
        assert_eq!(admitted.id, issued.id);

        std::fs::write(&path, "{").expect("corrupt");
        let error = open().map(|_| ()).expect_err("refused");
        assert!(error.contains("enrolment-tokens.json"), "{error}");
    }
}
