//! A role of PostgreSQL for a Server program a test starts, which works in its role's default
//! schema. The tests of `fleet-server` and of `fleet-server-ha` share this file, and each uses a
//! part of it.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

pub fn random_hex() -> String {
    let mut random = [0u8; 8];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random).expect("random");
    hex::encode(random)
}

/// The database the variables name, as its administrator, and a role of this test's own whose
/// default schema is the schema of its name; both are dropped with it.
pub struct Role {
    host: String,
    port: u16,
    pub dbname: String,
    user: String,
    password: String,
    pub ca_file: Option<PathBuf>,
    /// The role's name, its schema's and its password.
    pub name: String,
}

impl Role {
    pub fn named() -> Option<Self> {
        let (Some(host), Some(dbname), Some(user), Some(password_file)) = (
            variable("FLEET_TEST_POSTGRES_HOST"),
            variable("FLEET_TEST_POSTGRES_DBNAME"),
            variable("FLEET_TEST_POSTGRES_USER"),
            variable("FLEET_TEST_POSTGRES_PASSWORD_FILE"),
        ) else {
            fleet_server::test_support::skipped(
                "postgres",
                "skipped: no PostgreSQL is named — set FLEET_TEST_POSTGRES_HOST, \
                 FLEET_TEST_POSTGRES_PORT, FLEET_TEST_POSTGRES_DBNAME, FLEET_TEST_POSTGRES_USER and \
                 FLEET_TEST_POSTGRES_PASSWORD_FILE to run the test of a Server without a disk"
            );
            return None;
        };
        let role = Role {
            host,
            port: variable("FLEET_TEST_POSTGRES_PORT")
                .map_or(5432, |port| port.parse().expect("FLEET_TEST_POSTGRES_PORT")),
            dbname,
            user,
            password: std::fs::read_to_string(password_file)
                .expect("the password")
                .trim()
                .to_string(),
            ca_file: variable("FLEET_TEST_POSTGRES_CA_FILE").map(Into::into),
            name: format!("fleet_test_{}", random_hex()),
        };
        // The test makes a role of its own; a developer database whose user may not says so.
        assert_eq!(
            role.query(
                "",
                Some(
                    "SELECT count(*) FROM pg_roles WHERE rolname = current_user \
                     AND (rolsuper OR (rolcreaterole \
                     AND has_database_privilege(current_database(), 'CREATE')))"
                        .to_string()
                ),
            ),
            Some(1),
            "the FLEET_TEST_POSTGRES_USER {user} lacks CREATEROLE or CREATE on the database, which \
             this test needs to make a role and a schema of its own: ALTER ROLE {user} CREATEROLE; \
             GRANT CREATE ON DATABASE {dbname} TO {user}",
            user = role.user,
            dbname = role.dbname
        );
        // The schema is made for the role, which since PostgreSQL 16 its maker may do only as a
        // member of it: a maker without SUPERUSER holds the role with ADMIN, so grants it itself.
        role.sql(&format!(
            "CREATE ROLE {name} LOGIN PASSWORD '{name}'; \
             GRANT {name} TO CURRENT_USER; \
             CREATE SCHEMA {name} AUTHORIZATION {name};",
            name = role.name
        ));
        Some(role)
    }

    /// Runs `statements` as the administrator, in the role's schema.
    pub fn sql(&self, statements: &str) {
        self.query(statements, None);
    }

    /// How many rows `table` of the role's schema holds.
    pub fn count(&self, table: &str) -> i64 {
        self.query("", Some(format!("SELECT count(*) FROM {table}")))
            .expect("a count")
    }

    /// Runs `statements` as the administrator, in the role's schema, and then `count`, a query of
    /// one number, answering it.
    pub fn query(&self, statements: &str, count: Option<String>) -> Option<i64> {
        let statements = format!("SET search_path = {};{statements}", self.name);
        let (pg, roots) = self.connection();
        std::thread::spawn(move || {
            session(pg, roots, |client| async move {
                client.batch_execute(&statements).await.expect("sql");
                match count {
                    Some(query) => Some(
                        client
                            .query_one(query.as_str(), &[])
                            .await
                            .expect("count")
                            .get::<_, i64>(0),
                    ),
                    None => None,
                }
            })
        })
        .join()
        .expect("the statements' thread")
    }

    /// Runs `statements` as the administrator, in the role's schema, in a session held open until
    /// the answer is dropped: what they lock stays locked until then.
    pub fn hold(&self, statements: &str) -> Held {
        let statements = format!("SET search_path = {};{statements}", self.name);
        let (pg, roots) = self.connection();
        let (ran, running) = mpsc::channel();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            session(pg, roots, |client| async move {
                client.batch_execute(&statements).await.expect("sql");
                let _ = ran.send(());
                let _ = released.await;
            });
        });
        running
            .recv_timeout(Duration::from_secs(30))
            .expect("the held statements ran");
        Held {
            release: Some(release),
            thread: Some(thread),
        }
    }

    /// How to reach the database as the administrator, and the roots its certificate is checked
    /// against where it is reached over TLS.
    fn connection(&self) -> (tokio_postgres::Config, Option<rustls::RootCertStore>) {
        let mut pg = tokio_postgres::Config::new();
        pg.host(&self.host)
            .port(self.port)
            .dbname(&self.dbname)
            .user(&self.user)
            .password(&self.password);
        let roots = self.ca_file.as_ref().map(|path| {
            hivevm_tls::root_store(&std::fs::read(path).expect("FLEET_TEST_POSTGRES_CA_FILE"))
                .expect("roots")
        });
        if roots.is_some() {
            pg.ssl_mode(tokio_postgres::config::SslMode::Require);
        }
        (pg, roots)
    }

    /// `[database.postgres]` for the role, its password in a file under `dir`.
    pub fn section(&self, dir: &Path) -> String {
        let password_file = dir.join("database-password");
        std::fs::write(&password_file, &self.name).expect("password");
        std::fs::set_permissions(&password_file, std::fs::Permissions::from_mode(0o600))
            .expect("chmod");
        let tls = match &self.ca_file {
            Some(ca) => format!("ca_file = {:?}\n", ca.display().to_string()),
            None => "tls = false\n".to_string(),
        };
        format!(
            "[database.postgres]\nhost = {:?}\nport = {}\ndbname = {:?}\nuser = {:?}\n\
             password_file = {:?}\n{tls}",
            self.host,
            self.port,
            self.dbname,
            self.name,
            password_file.display().to_string(),
        )
    }
}

/// A session of [`Role::hold`], closed on drop.
pub struct Held {
    release: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Connects as `pg` says, over TLS where `roots` are given, and runs `act` on the client, on a
/// runtime of its own.
fn session<T, F, Fut>(pg: tokio_postgres::Config, roots: Option<rustls::RootCertStore>, act: F) -> T
where
    F: FnOnce(tokio_postgres::Client) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async move {
            let client = match roots {
                Some(roots) => {
                    hivevm_tls::install_ring_provider();
                    let tls = tokio_postgres_rustls::MakeRustlsConnect::new(
                        hivevm_tls::client_builder()
                            .with_root_certificates(roots)
                            .with_no_client_auth(),
                    );
                    let (client, connection) = pg.connect(tls).await.expect("db");
                    tokio::spawn(connection);
                    client
                }
                None => {
                    let (client, connection) = pg.connect(tokio_postgres::NoTls).await.expect("db");
                    tokio::spawn(connection);
                    client
                }
            };
            act(client).await
        })
}

impl Drop for Role {
    fn drop(&mut self) {
        self.sql(&format!(
            "SET search_path = public; DROP SCHEMA IF EXISTS {name} CASCADE; \
             DROP ROLE IF EXISTS {name};",
            name = self.name
        ));
    }
}
