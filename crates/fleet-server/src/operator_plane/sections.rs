//! The section of the Server's configuration that `operator_plane` reads
//! (SRV-configuration-toml-and-environment, SRV-groups-ranked-stores-behind-ports §1): the Operator
//! plane's credential. [`crate::config`] composes it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

/// The `[rest.auth]` section (SEC-admission-bootstrap-ca-optional): who may reach the Operator
/// plane. Basic only — the audience is a browser and `curl`, and Basic is the one scheme both speak
/// without a login page.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestAuthConfig {
    /// Accepted Basic credentials, `user = "<Argon2id hash>"`
    /// (SEC-admission-bootstrap-ca-optional §21). Several allow a rotation, or an individual
    /// operator's credential to be withdrawn on its own.
    #[serde(default)]
    pub basic_users: BTreeMap<String, String>,
    /// A TOML file holding the `basic_users` table, readable by the Server's account alone; never
    /// beside it, and the one way the environment names credentials
    /// (SRV-configuration-toml-and-environment §5).
    pub basic_users_file: Option<PathBuf>,
}

impl std::fmt::Debug for RestAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestAuthConfig")
            .field("basic_users", &self.basic_users.keys().collect::<Vec<_>>())
            .field("basic_users_file", &self.basic_users_file)
            .finish()
    }
}

impl RestAuthConfig {
    /// The check the Operator plane runs on every request (SEC-admission-bootstrap-ca-optional §2).
    ///
    /// # Errors
    /// Returns an error naming an entry that is not a hash this Server keeps.
    pub fn credentials(&self) -> Result<crate::operator_plane::credentials::Credentials, String> {
        crate::operator_plane::credentials::Credentials::new(&self.basic_users, self.challenge())
            .map_err(|e| format!("[rest.auth.basic_users] {e}"))
    }

    /// The `WWW-Authenticate` challenge — what makes a browser ask for the password rather than
    /// show the operator a bare `401` (RFC 7617).
    pub fn challenge(&self) -> String {
        r#"Basic realm="opamp""#.to_string()
    }

    /// A section that authenticates nobody would lock the operator out of their own Server, and an
    /// empty user or password is a half-written credential rather than an intent
    /// (DEV-programs-run-on-tokio-axum).
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.basic_users.is_empty() {
            return Err(
                "a [rest.auth] section needs at least one entry in [rest.auth.basic_users] or \
                 in its basic_users_file"
                    .to_string(),
            );
        }
        for (user, password) in &self.basic_users {
            if user.is_empty() || password.is_empty() {
                return Err(format!(
                    "the [rest.auth.basic_users] entry {user:?} needs a name and a password"
                ));
            }
        }
        self.credentials().map(|_| ())
    }
}
