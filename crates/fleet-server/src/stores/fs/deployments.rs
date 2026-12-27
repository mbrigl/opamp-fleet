//! Deployments on the filesystem (PKG-signed-packages-and-delivery): the default adapter behind
//! [`DeploymentBackend`](crate::domain::deployments::DeploymentBackend).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::domain::configs::validate_name;
use crate::domain::deployments::{
    check_selector, Change, Deployment, DeploymentBackend, DeploymentError, Member,
};
use crate::domain::packages::PackageId;

/// One JSON file per Deployment under `<data_dir>/deployments/`, owner-only
/// (SRV-state-stores-contract-pair).
pub struct FsDeploymentBackend {
    dir: PathBuf,
}

impl FsDeploymentBackend {
    /// Opens the store in the data directory `root`, creating `deployments/` owner-only.
    pub fn open(root: &std::path::Path) -> Result<Self, String> {
        let dir = root.join(super::DEPLOYMENTS);
        super::private_dir(&dir)?;
        Ok(FsDeploymentBackend { dir })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.json"))
    }
}

impl FsDeploymentBackend {
    /// Creates or replaces one Deployment's file whole, members and all — the write of `server
    /// migrate`, and of every change here, as this Server is the file's only writer.
    pub fn put(&self, deployment: &Deployment) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&DeploymentMeta::of(deployment))
            .expect("deployment serializes");
        // Owner-only, like the directory: a Selector says which hosts an operator considers a
        // channel, which is not another local user's business.
        super::replace_owner_only(&self.path(&deployment.name), &bytes)
    }

    /// The Deployment its file `path`, whose stem is `stem`, holds.
    fn parse(stem: &str, path: &Path) -> Result<Deployment, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let meta: DeploymentMeta = serde_json::from_str(&text)
            .map_err(|e| format!("cannot parse {}: {e}", path.display()))?;
        let deployment = meta.into_deployment(path)?;
        // The file name is derived from the name; a mismatch means a write would land
        // somewhere else, so it is refused rather than silently corrected.
        if stem != deployment.name {
            return Err(super::misnamed(path, "name"));
        }
        Ok(deployment)
    }

    /// The Deployment `name` as its file holds it; `None` when there is no file.
    fn read(&self, name: &str) -> Result<Option<Deployment>, String> {
        let path = self.path(name);
        if !path.exists() {
            return Ok(None);
        }
        Self::parse(name, &path).map(Some)
    }
}

impl DeploymentBackend for FsDeploymentBackend {
    fn load(&self) -> Result<Vec<Deployment>, String> {
        let mut deployments = Vec::new();
        for (stem, path) in super::json_files(&self.dir)? {
            deployments.push(Self::parse(&stem, &path)?);
        }
        Ok(deployments)
    }

    fn save(&self, name: &str, selector: &BTreeMap<String, String>) -> Result<Deployment, String> {
        let deployment = match self.read(name)? {
            Some(existing) => Deployment {
                selector: selector.clone(),
                ..existing
            },
            None => Deployment {
                name: name.to_string(),
                selector: selector.clone(),
                packages: BTreeMap::new(),
                configurations: BTreeSet::new(),
                removals: BTreeSet::new(),
            },
        };
        self.put(&deployment)?;
        Ok(deployment)
    }

    fn amend(&self, name: &str, change: &Change) -> Result<Deployment, DeploymentError> {
        let mut deployment = self
            .read(name)
            .map_err(DeploymentError::Storage)?
            .ok_or(DeploymentError::NotFound)?;
        change.apply(&mut deployment)?;
        self.put(&deployment).map_err(DeploymentError::Storage)?;
        Ok(deployment)
    }

    fn drop_member(&self, member: &Member) -> Result<Vec<Deployment>, String> {
        let mut changed = Vec::new();
        for mut deployment in self.load()? {
            if member.drop_from(&mut deployment) {
                self.put(&deployment)?;
                changed.push(deployment);
            }
        }
        Ok(changed)
    }

    /// The assignments are the Agent store's, which its one Server asked before it deletes.
    fn remove(&self, name: &str) -> Result<(), DeploymentError> {
        super::remove_file(&self.path(name)).map_err(DeploymentError::Storage)
    }
}

/// A Deployment as persisted: `<data_dir>/deployments/<name>.json`. Unknown fields are refused, so
/// a file an older Server wrote — with `signatures` beside its Packages — is named rather than read
/// as something it is not: `server migrate` moves it (SRV-state-stores-contract-pair).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeploymentMeta {
    name: String,
    selector: BTreeMap<String, String>,
    #[serde(default)]
    packages: Vec<PackageRefMeta>,
    /// The Configurations it holds, by name (SRV-deployments-and-pinned-rollouts). Absent in a file
    /// that holds none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    configurations: Vec<String>,
    /// The Agent types marked for removal (PKG-uninstall-explicit-until-put-back §3). Absent in a
    /// file that marks none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removals: Vec<String>,
}

/// One Package a Deployment holds. Unknown fields are refused, as they are in the file around it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageRefMeta {
    agent_type: String,
    version: String,
}

impl DeploymentMeta {
    fn of(deployment: &Deployment) -> Self {
        DeploymentMeta {
            name: deployment.name.clone(),
            selector: deployment.selector.clone(),
            packages: deployment
                .packages
                .values()
                .map(|id| PackageRefMeta {
                    agent_type: id.agent_type.clone(),
                    version: id.version.clone(),
                })
                .collect(),
            configurations: deployment.configurations.iter().cloned().collect(),
            removals: deployment.removals.iter().cloned().collect(),
        }
    }

    fn into_deployment(self, path: &std::path::Path) -> Result<Deployment, String> {
        let named = |e: String| format!("invalid deployment in {}: {e}", path.display());
        validate_name(&self.name).map_err(|e| named(format!("name {:?}: {e}", self.name)))?;
        check_selector(&self.selector).map_err(named)?;
        let mut deployment = Deployment {
            name: self.name,
            selector: self.selector,
            packages: BTreeMap::new(),
            configurations: BTreeSet::new(),
            removals: BTreeSet::new(),
        };
        for reference in self.packages {
            let id = PackageId::load(&reference.agent_type, &reference.version).map_err(named)?;
            // Each Package goes in as a write puts it, so a second of an Agent type is refused in
            // the write's words rather than loaded with the last one kept.
            Change::PutPackage { id, replace: false }
                .apply(&mut deployment)
                .map_err(|e| named(e.to_string()))?;
        }
        for configuration in self.configurations {
            validate_name(&configuration)
                .map_err(|e| named(format!("configuration {configuration:?}: {e}")))?;
            deployment.configurations.insert(configuration);
        }
        for agent_type in self.removals {
            crate::domain::packages::validate_identity_token(&agent_type, "agent type")
                .map_err(|e| named(format!("removal {agent_type:?}: {e}")))?;
            deployment.removals.insert(agent_type);
        }
        Ok(deployment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::deployments::tests::{channel, id};
    use crate::domain::deployments::DeploymentStore;

    fn open(dir: &std::path::Path) -> Result<DeploymentStore, String> {
        DeploymentStore::open(Box::new(FsDeploymentBackend::open(dir)?))
    }

    /// The whole store survives a reopen.
    /// Verifies: PKG-signed-packages-and-delivery, SRV-deployments-and-pinned-rollouts
    #[test]
    fn a_deployment_survives_a_reopen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fluent_bit = id("fluent-bit", "3.1.0");
        {
            let store = open(dir.path()).expect("open");
            channel(&store, "canary", &[("channel", "canary"), ("env", "prod")]);
            store
                .put_package("canary", &fluent_bit, false)
                .expect("package");
            store
                .put_configuration("canary", "base")
                .expect("configuration");
        }

        let reopened = open(dir.path()).expect("reopen");
        let canary = reopened.get("canary").expect("canary");
        assert_eq!(canary.selector["channel"], "canary");
        assert_eq!(canary.selector["env"], "prod");
        assert_eq!(canary.package_for("fluent-bit"), Some(&fluent_bit));
        assert_eq!(
            canary.configurations.iter().collect::<Vec<_>>(),
            ["base"],
            "the Configurations it holds survive too (SRV-deployments-and-pinned-rollouts)"
        );

        assert!(reopened.delete("canary").expect("delete"));
        assert!(!reopened
            .delete("canary")
            .expect("deleting twice is not an error"));
        assert!(open(dir.path()).expect("reopen").is_empty());
    }

    /// A file this Server did not write fails the open, naming it. A channel that silently vanished
    /// would withdraw nothing and offer nothing, and say neither.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_unreadable_file_fails_the_open_and_names_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("deployments")).expect("dir");
        std::fs::write(dir.path().join("deployments/broken.json"), "{").expect("write");
        let error = open(dir.path()).map(|_| ()).expect_err("refused");
        assert!(error.contains("broken.json"), "{error}");

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("deployments")).expect("dir");
        std::fs::write(
            dir.path().join("deployments/stable.json"),
            r#"{"name":"canary","selector":{"channel":"canary"}}"#,
        )
        .expect("write");
        let error = open(dir.path())
            .map(|_| ())
            .expect_err("a file whose name disagrees with its content is refused");
        assert!(error.contains("stable.json"), "{error}");
    }

    /// The store is owner-only, and so is every file in it: a Selector says which hosts a fleet
    /// operator considers a channel, which is not another local user's business.
    /// Verifies: PKG-signed-packages-and-delivery
    #[cfg(unix)]
    #[test]
    fn the_store_and_its_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(dir.path()).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        assert_eq!(
            std::fs::metadata(dir.path().join("deployments"))
                .expect("dir")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(dir.path().join("deployments/stable.json"))
                .expect("file")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}
