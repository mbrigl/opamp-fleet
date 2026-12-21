//! Deployments (PKG-signed-packages-and-delivery, SRV-deployments-and-pinned-rollouts): what reaches a channel of hosts, and the only thing rolled out.
//!
//! A Package is what an Agent type runs at a version, with each artifact's signature on its entry
//! (PKG-signed-packages-and-delivery), and a Configuration is content (SRV-deployments-and-pinned-rollouts) — neither has an aim or an act of its
//! own. A Deployment carries a **name**, a **Selector** over the channel it addresses, **one
//! Package per Agent type**, and **any number of Configurations**. The Selector matching lives
//! here, because a Deployment is the one thing a Selector aims.
//!
//! Two rules give the object its shape, and both are refusals:
//!
//! **An Agent belongs to at most one Deployment.** Where two match, that is a conflict and the
//! Agent is offered nothing new — not the most specific, not the newest, none. PKG-signed-packages-and-delivery's
//! specificity ranking is withdrawn with no successor: it decided "which artifact does this host
//! get" by a computation across every stored object, which is an answer no operator could read off
//! anything. A refusal that names both Deployments is worse for nobody and legible to everyone.
//!
//! **A Selector is never empty.** An empty one is the channel that collides with every other, and a
//! forgotten field would quietly become the base for the whole fleet — the class of accident
//! SRV-deployments-and-pinned-rollouts exists to prevent. Channels are therefore a *partition*: a Selector cannot express
//! "not", so disjoint channels come from membership, which is what SRV-fleet-record-agents-hosts's labels already are.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

use hivevm_opamp::attributes;
use hivevm_opamp::proto::AgentDescription;

use crate::domain::configs::validate_name;
use crate::domain::packages::PackageId;

/// Does this Selector match this Agent (SRV-deployments-and-pinned-rollouts §3)? Equality, AND, over every string
/// attribute of the effective description — identifying and non-identifying alike. An array-valued
/// attribute never matches, and an Agent that has not described itself yet matches only the empty
/// Selector, which no Deployment carries.
pub fn matches(
    selector: &BTreeMap<String, String>,
    description: Option<&AgentDescription>,
) -> bool {
    if selector.is_empty() {
        return true;
    }
    let Some(description) = description else {
        return false;
    };
    selector.iter().all(|(key, value)| {
        attributes::reported(description, key).is_some_and(|reported| reported == *value)
    })
}

/// A named release of Packages and Configurations, aimed at a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployment {
    /// The operator's name for this channel. The one human-chosen label in the model, which is why
    /// it keeps the CLT-installed-service-and-layout grammar a Package gave up (PKG-signed-packages-and-delivery).
    pub name: String,
    /// Equality pairs that must all match an attribute the Agent reported, labels included
    /// (SRV-deployments-and-pinned-rollouts §3). **Never empty** — see the module note.
    pub selector: BTreeMap<String, String>,
    /// At most one Package per Agent type, keyed by that type. Two of one type would collide on
    /// the wire map key *and* fit the same Agent, so the second is refused at the moment it is
    /// written rather than puzzled over at resolution.
    pub packages: BTreeMap<String, PackageId>,
    /// The Configurations it holds, by name, in any number (SRV-deployments-and-pinned-rollouts §5). A Configuration
    /// may sit in several Deployments, as a Package may; each fits the Agents of its type.
    pub configurations: BTreeSet<String>,
    /// The Agent types an operator uninstalled the Package of (PKG-uninstall-on-explicit-removal
    /// §3): the next press pins the removal into the assignment of each Agent of such a type it
    /// moves. A Package assigned to the type again takes its mark away (§7).
    pub removals: BTreeSet<String>,
}

impl Deployment {
    /// The Package this Deployment holds for an Agent of `agent_type`, if any.
    pub fn package_for(&self, agent_type: &str) -> Option<&PackageId> {
        self.packages.get(agent_type)
    }

    /// Whether it holds nothing to release — no Package and no Configuration — which a rollout
    /// act refuses (SRV-deployments-and-pinned-rollouts §9).
    pub fn holds_nothing(&self) -> bool {
        self.packages.is_empty() && self.configurations.is_empty() && self.removals.is_empty()
    }

    /// Whether an operator uninstalled the Package of `agent_type` here, and no Package was
    /// assigned to the type since (PKG-uninstall-on-explicit-removal §3).
    pub fn removes(&self, agent_type: &str) -> bool {
        self.removals.contains(agent_type)
    }
}

/// Why a write against a Deployment was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum DeploymentError {
    /// The name, the Selector, or an identity did not pass its grammar — a `400`.
    Invalid(String),
    /// No Deployment of that name, or it holds no such Package — a `404`.
    NotFound,
    /// Something the write names does not exist, or the Deployment does not hold it — also a
    /// `404`, saying which.
    Missing(String),
    /// The Deployment already holds a Package for that Agent type — a `409`.
    TypeTaken { agent_type: String, held: PackageId },
    /// The write collides with what this channel has already released — also a `409`.
    Conflict(String),
    /// The store could not be written.
    Storage(String),
}

impl std::fmt::Display for DeploymentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeploymentError::Invalid(why)
            | DeploymentError::Missing(why)
            | DeploymentError::Conflict(why)
            | DeploymentError::Storage(why) => write!(f, "{why}"),
            DeploymentError::NotFound => write!(f, "no such deployment"),
            DeploymentError::TypeTaken { agent_type, held } => write!(
                f,
                "this deployment already holds {held} for Agent type {agent_type:?} — an Agent has \
                 one binary to replace, so remove that one first or use another deployment"
            ),
        }
    }
}

/// Whether a Selector may aim a Deployment: it must name at least one pair, and no pair may be
/// blank.
///
/// The emptiness rule is the load-bearing one. An empty Selector matches every Agent, so it would
/// collide with every other Deployment and make the one-Deployment-per-Agent rule unsatisfiable
/// the moment a second channel exists — and it is what a forgotten field looks like.
pub fn check_selector(selector: &BTreeMap<String, String>) -> Result<(), String> {
    if selector.is_empty() {
        return Err(
            "a deployment must name the channel it aims at: give its Selector at least one pair, \
             such as `channel = \"stable\"`, `region = \"eu-central\"` or `tenant = \"acme\"` \
             — the key is yours to invent, this Server prescribes none. There is no fleet-wide \
             default: two deployments matching one Agent is a conflict, and an empty Selector \
             matches everything"
                .to_string(),
        );
    }
    for (key, value) in selector {
        if key.trim().is_empty() || value.trim().is_empty() {
            return Err(format!(
                "the Selector pair {key:?} = {value:?} has an empty half — a Selector is equality \
                 over reported attributes, and neither side can be blank"
            ));
        }
    }
    Ok(())
}

/// The Deployment one Agent belongs to.
///
/// `Ok(None)` — no channel claims it; it waits, which after a fresh enrolment is the ordinary state.
/// `Err` — **two or more** claim it. That is the conflict, and the message names them all, because
/// a rollout that silently never starts is worse than one that explains itself.
pub fn deployment_for<'a>(
    deployments: &'a BTreeMap<String, Deployment>,
    description: Option<&AgentDescription>,
) -> Result<Option<&'a Deployment>, String> {
    let claiming: Vec<&Deployment> = deployments
        .values()
        .filter(|deployment| matches(&deployment.selector, description))
        .collect();
    match claiming.as_slice() {
        [] => Ok(None),
        [only] => Ok(Some(*only)),
        all => Err(format!(
            "deployments {} all match this Agent — an Agent belongs to at most one, so narrow \
             their Selectors until exactly one claims it",
            all.iter()
                .map(|d| format!("{:?}", d.name))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// One change to the members of one Deployment (SRV-state-stores-contract-pair §2): it names the member it adds
/// or removes, and no other member is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Adds a Package, or replaces the one held for its Agent type when `replace` is set; without
    /// it a type already held by another Package is refused (PKG-signed-packages-and-delivery §25).
    PutPackage { id: PackageId, replace: bool },
    /// Removes a Package the Deployment holds; one it does not hold is `NotFound`.
    RemovePackage(PackageId),
    /// Uninstalls the Package held for an Agent type (PKG-uninstall-on-explicit-removal §3): the
    /// Deployment names none for the type any more, and marks it for removal. A type it holds no
    /// Package for is `Missing`, unless it is marked already: the request arriving twice.
    UninstallPackage(String),
    /// Puts a Configuration in; holding it already is the request arriving twice.
    PutConfiguration(String),
    /// Takes a Configuration out; one it does not hold is `Missing`.
    RemoveConfiguration(String),
}

impl Change {
    /// The change made to `deployment` as it is stored, or the refusal it meets there — the
    /// decision every adapter that holds a whole Deployment makes, from what it read.
    ///
    /// # Errors
    /// `TypeTaken`, `NotFound` or `Missing`, as each variant says.
    pub fn apply(&self, deployment: &mut Deployment) -> Result<(), DeploymentError> {
        match self {
            Change::PutPackage { id, replace } => {
                if !replace {
                    if let Some(held) = deployment.packages.get(&id.agent_type) {
                        if held != id {
                            return Err(DeploymentError::TypeTaken {
                                agent_type: id.agent_type.clone(),
                                held: held.clone(),
                            });
                        }
                    }
                }
                deployment
                    .packages
                    .insert(id.agent_type.clone(), id.clone());
                // A Package for the type again ends its removal
                // (PKG-uninstall-on-explicit-removal §7).
                deployment.removals.remove(&id.agent_type);
            }
            Change::RemovePackage(id) => {
                if deployment.packages.get(&id.agent_type) != Some(id) {
                    return Err(DeploymentError::NotFound);
                }
                deployment.packages.remove(&id.agent_type);
            }
            Change::UninstallPackage(agent_type) => {
                if deployment.packages.remove(agent_type).is_none()
                    && !deployment.removals.contains(agent_type)
                {
                    return Err(DeploymentError::Missing(format!(
                        "deployment {:?} holds no package for agent type {agent_type:?}",
                        deployment.name
                    )));
                }
                deployment.removals.insert(agent_type.clone());
            }
            Change::PutConfiguration(configuration) => {
                deployment.configurations.insert(configuration.clone());
            }
            Change::RemoveConfiguration(configuration) => {
                if !deployment.configurations.remove(configuration) {
                    return Err(not_held(&deployment.name, configuration));
                }
            }
        }
        Ok(())
    }
}

/// The refusal to put in a Configuration that is not stored.
pub fn no_configuration(configuration: &str) -> DeploymentError {
    DeploymentError::Missing(format!(
        "no configuration {configuration:?} — save it before a deployment can hold it"
    ))
}

/// The refusal to put in a Package that is not stored.
pub fn no_package(id: &PackageId) -> DeploymentError {
    DeploymentError::Missing(format!(
        "no package {id} — upload it before a deployment can offer it"
    ))
}

/// The refusal to take out a Configuration the Deployment `name` does not hold.
pub fn not_held(name: &str, configuration: &str) -> DeploymentError {
    DeploymentError::Missing(format!(
        "deployment {name:?} does not hold configuration {configuration:?}"
    ))
}

/// A member that every Deployment holding it gives up, because it was deleted (SRV-deployments-and-pinned-rollouts §12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Member {
    Configuration(String),
    Package(PackageId),
}

impl Member {
    /// Takes this member out of `deployment`; answers whether it held it.
    pub fn drop_from(&self, deployment: &mut Deployment) -> bool {
        match self {
            Member::Configuration(configuration) => deployment.configurations.remove(configuration),
            Member::Package(id) => {
                if deployment.packages.get(&id.agent_type) == Some(id) {
                    deployment.packages.remove(&id.agent_type);
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// The Deployment store's port (DEV-ports-and-adapters, SRV-state-stores-contract-pair §2): where
/// Deployments persist. It speaks in parts: the Selector is written on its own, and a member is
/// added or removed by its name — a Package by its Agent type, a Configuration by its name — with
/// no other member written. Each call answers the Deployment as the store holds it afterwards. The
/// filesystem adapter ([`FsDeploymentBackend`](crate::stores::fs::FsDeploymentBackend)) is what the
/// composition root wires.
pub trait DeploymentBackend: Send + Sync {
    /// Every persisted Deployment, once, when the store opens. One that cannot be read fails the
    /// open and names where it is: a channel that silently vanished would withdraw nothing and
    /// offer nothing, and say neither (DEV-programs-on-tokio-and-axum's principle).
    fn load(&self) -> Result<Vec<Deployment>, String>;

    /// Creates a Deployment without members, or replaces the Selector of the one stored, in one
    /// step; its members stay as they are.
    fn save(&self, name: &str, selector: &BTreeMap<String, String>) -> Result<Deployment, String>;

    /// Makes one change to the members of the Deployment `name`, decided from what is stored: a
    /// database adapter reads it in the change's own transaction, holding the Deployment's row.
    ///
    /// # Errors
    /// `NotFound` when no Deployment of that name is stored, the refusal [`Change::apply`] names,
    /// or `Storage`.
    fn amend(&self, name: &str, change: &Change) -> Result<Deployment, DeploymentError>;

    /// Takes `member` out of every Deployment that holds it, and answers those Deployments as they
    /// are stored afterwards.
    fn drop_member(&self, member: &Member) -> Result<Vec<Deployment>, String>;

    /// Deletes one Deployment, its members with it, unless a stored assignment names it (SRV-deployments-and-pinned-rollouts §12);
    /// removing what is already absent is not an error. A database adapter counts the
    /// assignments in the transaction that deletes, holding the Deployment's row against every
    /// rollout through it, and refuses with a `Conflict` naming [`pinned`]; the filesystem
    /// adapter, whose one Server asked its Agent store first, deletes.
    ///
    /// # Errors
    /// `Conflict` when a stored assignment names it, or `Storage`.
    fn remove(&self, name: &str) -> Result<(), DeploymentError>;
}

/// The refusal of the deletion of a Deployment the assignments of `pinning` Agents name (SRV-deployments-and-pinned-rollouts §12).
#[must_use]
pub fn pinned(name: &str, pinning: usize) -> String {
    format!(
        "deployment {name:?} is pinned by the assignment of {pinning} Agent(s) — roll them out \
         through another deployment, or forget them, before deleting it"
    )
}

/// The Deployments (PKG-signed-packages-and-delivery), held in memory and persisted through a [`DeploymentBackend`].
pub struct DeploymentStore {
    backend: Box<dyn DeploymentBackend>,
    deployments: RwLock<BTreeMap<String, Deployment>>,
}

impl DeploymentStore {
    /// Opens the store on `backend`, loading every persisted Deployment.
    pub fn open(backend: Box<dyn DeploymentBackend>) -> Result<Self, String> {
        let deployments = backend
            .load()?
            .into_iter()
            .map(|deployment| (deployment.name.clone(), deployment))
            .collect();
        Ok(DeploymentStore {
            backend,
            deployments: RwLock::new(deployments),
        })
    }

    /// Every Deployment, in name order.
    pub fn list(&self) -> Vec<Deployment> {
        self.deployments
            .read()
            .expect("deployments lock")
            .values()
            .cloned()
            .collect()
    }

    /// One Deployment by name.
    pub fn get(&self, name: &str) -> Option<Deployment> {
        self.deployments
            .read()
            .expect("deployments lock")
            .get(name)
            .cloned()
    }

    /// Reads every Deployment again from the backend, as another instance wrote one or changed its
    /// members
    /// (SRV-peer-is-host-or-certificate §12):
    /// what is held is dropped and what is stored taken in its place. It reads under
    /// the lock, so no write of this instance's own lands between the read and the swap.
    ///
    /// # Errors
    /// Returns an error when the backend cannot be read; what is held is then kept.
    pub fn reload(&self) -> Result<(), String> {
        let mut deployments = self.deployments.write().expect("deployments lock");
        *deployments = self
            .backend
            .load()?
            .into_iter()
            .map(|deployment| (deployment.name.clone(), deployment))
            .collect();
        Ok(())
    }

    /// A snapshot of the whole store, for one resolution pass.
    pub fn snapshot(&self) -> BTreeMap<String, Deployment> {
        self.deployments.read().expect("deployments lock").clone()
    }

    pub fn is_empty(&self) -> bool {
        self.deployments
            .read()
            .expect("deployments lock")
            .is_empty()
    }

    /// Creates a Deployment or replaces its Selector. Distributes nothing: a Deployment reaches an
    /// Agent only through a rollout act (SRV-deployments-and-pinned-rollouts), and this is the save. Its members are the
    /// store's, as it holds them.
    pub fn put(
        &self,
        name: &str,
        selector: BTreeMap<String, String>,
    ) -> Result<Deployment, DeploymentError> {
        validate_name(name)
            .map_err(|e| DeploymentError::Invalid(format!("invalid name {name:?}: {e}")))?;
        check_selector(&selector).map_err(DeploymentError::Invalid)?;
        let mut deployments = self.deployments.write().expect("deployments lock");
        let deployment = self
            .backend
            .save(name, &selector)
            .map_err(DeploymentError::Storage)?;
        deployments.insert(name.to_string(), deployment.clone());
        Ok(deployment)
    }

    /// Adds a Package to a Deployment, or replaces the one held for its Agent type when `replace`
    /// is set. Without `replace`, a type already held is refused by name (PKG-signed-packages-and-delivery §25),
    /// decided from what the store holds.
    pub fn put_package(
        &self,
        name: &str,
        id: &PackageId,
        replace: bool,
    ) -> Result<Deployment, DeploymentError> {
        self.amend(
            name,
            &Change::PutPackage {
                id: id.clone(),
                replace,
            },
        )
    }

    /// Uninstalls the Package a Deployment holds for `agent_type`
    /// (PKG-uninstall-on-explicit-removal §1 to §3): the Deployment names none for the type, and
    /// marks it for removal. Refused for the Client's own type (§2), whose program the Client never
    /// takes out.
    ///
    /// # Errors
    /// `Invalid` for the Client's own type, `NotFound` or `Missing` as [`Change::apply`] says.
    pub fn uninstall_package(
        &self,
        name: &str,
        agent_type: &str,
    ) -> Result<Deployment, DeploymentError> {
        crate::domain::packages::validate_identity_token(agent_type, "agent type")
            .map_err(DeploymentError::Invalid)?;
        if agent_type == fleet_core::attributes::CLIENT_AGENT_TYPE {
            return Err(DeploymentError::Invalid(format!(
                "the Client's own agent type {agent_type:?} is never uninstalled"
            )));
        }
        self.amend(name, &Change::UninstallPackage(agent_type.to_string()))
    }

    /// Removes a Package from a Deployment.
    pub fn remove_package(
        &self,
        name: &str,
        id: &PackageId,
    ) -> Result<Deployment, DeploymentError> {
        self.amend(name, &Change::RemovePackage(id.clone()))
    }

    /// Puts a Configuration into a Deployment; holding it already is the request arriving twice.
    /// Whether the Configuration exists is the caller's question — the fleet asks it — and a
    /// database adapter asks it again of what is stored.
    pub fn put_configuration(
        &self,
        name: &str,
        configuration: &str,
    ) -> Result<Deployment, DeploymentError> {
        self.amend(name, &Change::PutConfiguration(configuration.to_string()))
    }

    /// Takes a Configuration out of a Deployment; one it does not hold is `Missing`.
    pub fn remove_configuration(
        &self,
        name: &str,
        configuration: &str,
    ) -> Result<Deployment, DeploymentError> {
        self.amend(
            name,
            &Change::RemoveConfiguration(configuration.to_string()),
        )
    }

    /// Takes a deleted Configuration out of every Deployment that held it (SRV-deployments-and-pinned-rollouts §12),
    /// and answers which those were.
    pub fn drop_configuration(&self, configuration: &str) -> Result<Vec<String>, DeploymentError> {
        self.drop_everywhere(&Member::Configuration(configuration.to_string()))
    }

    /// Takes a deleted Package out of every Deployment that held it (SRV-deployments-and-pinned-rollouts §12), and
    /// answers which those were.
    pub fn drop_package(&self, id: &PackageId) -> Result<Vec<String>, DeploymentError> {
        self.drop_everywhere(&Member::Package(id.clone()))
    }

    /// Takes `member` out of every Deployment the store holds it in, and holds what the store
    /// answers. A database adapter took it out of the stored ones already, in the transaction
    /// that deleted it, so it is taken out of every one held here too.
    fn drop_everywhere(&self, member: &Member) -> Result<Vec<String>, DeploymentError> {
        let mut deployments = self.deployments.write().expect("deployments lock");
        let changed = self
            .backend
            .drop_member(member)
            .map_err(DeploymentError::Storage)?;
        let mut left: BTreeSet<String> = deployments
            .values_mut()
            .filter_map(|deployment| {
                member
                    .drop_from(deployment)
                    .then(|| deployment.name.clone())
            })
            .collect();
        for deployment in changed {
            left.insert(deployment.name.clone());
            deployments.insert(deployment.name.clone(), deployment);
        }
        Ok(left.into_iter().collect())
    }

    /// Deletes a Deployment, refused while an assignment names it: the fleet refuses from what it
    /// holds where it is the store's one writer, and a store other Servers write too counts the
    /// stored assignments in the transaction that deletes, and refuses `Conflict`.
    pub fn delete(&self, name: &str) -> Result<bool, DeploymentError> {
        let mut deployments = self.deployments.write().expect("deployments lock");
        if !deployments.contains_key(name) {
            return Ok(false);
        }
        self.backend.remove(name)?;
        deployments.remove(name);
        Ok(true)
    }

    /// Makes one change through the store and holds the Deployment it answers — the single path
    /// every amendment goes through, so a refused change reaches neither the store nor the map.
    fn amend(&self, name: &str, change: &Change) -> Result<Deployment, DeploymentError> {
        let mut deployments = self.deployments.write().expect("deployments lock");
        let deployment = self.backend.amend(name, change)?;
        deployments.insert(name.to_string(), deployment.clone());
        Ok(deployment)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// The backend as memory: what a second store opened on a clone of it reads is what the
    /// first one wrote.
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<BTreeMap<String, Deployment>>>);

    impl DeploymentBackend for Memory {
        fn load(&self) -> Result<Vec<Deployment>, String> {
            Ok(self.0.lock().expect("memory").values().cloned().collect())
        }

        fn save(
            &self,
            name: &str,
            selector: &BTreeMap<String, String>,
        ) -> Result<Deployment, String> {
            Ok(self
                .0
                .lock()
                .expect("memory")
                .entry(name.to_string())
                .and_modify(|deployment| deployment.selector = selector.clone())
                .or_insert_with(|| Deployment {
                    name: name.to_string(),
                    selector: selector.clone(),
                    packages: BTreeMap::new(),
                    configurations: BTreeSet::new(),
                    removals: BTreeSet::new(),
                })
                .clone())
        }

        fn amend(&self, name: &str, change: &Change) -> Result<Deployment, DeploymentError> {
            let mut memory = self.0.lock().expect("memory");
            let stored = memory.get_mut(name).ok_or(DeploymentError::NotFound)?;
            let mut deployment = stored.clone();
            change.apply(&mut deployment)?;
            *stored = deployment.clone();
            Ok(deployment)
        }

        fn drop_member(&self, member: &Member) -> Result<Vec<Deployment>, String> {
            Ok(self
                .0
                .lock()
                .expect("memory")
                .values_mut()
                .filter_map(|deployment| member.drop_from(deployment).then(|| deployment.clone()))
                .collect())
        }

        fn remove(&self, name: &str) -> Result<(), DeploymentError> {
            self.0.lock().expect("memory").remove(name);
            Ok(())
        }
    }

    fn agent(pairs: &[(&str, &str)]) -> AgentDescription {
        AgentDescription {
            identifying_attributes: Vec::new(),
            non_identifying_attributes: pairs
                .iter()
                .map(|(key, value)| hivevm_opamp::attributes::string_attr(key, value))
                .collect(),
        }
    }

    pub(crate) fn channel(
        store: &DeploymentStore,
        name: &str,
        pairs: &[(&str, &str)],
    ) -> Deployment {
        let selector = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        store.put(name, selector).expect("put")
    }

    pub(crate) fn id(agent_type: &str, version: &str) -> PackageId {
        PackageId::new(agent_type, version).expect("package id")
    }

    /// An Agent belongs to at most one Deployment. Two claiming it is the conflict, and the
    /// message names **both** — a rollout that silently never starts is worse than one that says
    /// why (PKG-signed-packages-and-delivery §28).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn two_deployments_matching_one_agent_are_a_conflict_that_names_them() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        channel(&store, "linux-hosts", &[("os.type", "linux")]);
        let all = store.snapshot();

        let both = agent(&[("channel", "stable"), ("os.type", "linux")]);
        let error = deployment_for(&all, Some(&both)).expect_err("two claim it");
        assert!(
            error.contains("stable") && error.contains("linux-hosts"),
            "the reason names every deployment in the way: {error}"
        );

        let one = agent(&[("channel", "stable"), ("os.type", "windows")]);
        assert_eq!(
            deployment_for(&all, Some(&one))
                .expect("exactly one claims it")
                .map(|d| d.name.as_str()),
            Some("stable")
        );
    }

    /// Specificity does not break the tie, and that is the decision — not an oversight: neither
    /// Selector wins by being narrower (PKG-signed-packages-and-delivery §28).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_narrower_selector_does_not_win_over_a_wider_one() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        channel(
            &store,
            "canary",
            &[("channel", "stable"), ("host.name", "edge-01")],
        );

        deployment_for(
            &store.snapshot(),
            Some(&agent(&[("channel", "stable"), ("host.name", "edge-01")])),
        )
        .expect_err("the narrower one does not win — both match, so neither is chosen");
    }

    /// An Agent no channel claims waits, and that is not an error: after a fresh enrolment it is the
    /// ordinary state (PKG-signed-packages-and-delivery §27).
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn an_agent_no_ring_claims_is_not_a_conflict() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        assert_eq!(
            deployment_for(&store.snapshot(), Some(&agent(&[("os.type", "linux")])))
                .expect("no claim is not a conflict"),
            None
        );
        assert_eq!(
            deployment_for(&store.snapshot(), None).expect("nor is reporting nothing"),
            None
        );
    }

    /// An empty Selector is refused, and the message says what to write instead. It is the channel
    /// that collides with every other, and it is what a forgotten field looks like.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_deployment_must_name_the_ring_it_aims_at() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        let refused = store
            .put("everyone", BTreeMap::new())
            .expect_err("an empty Selector is refused");
        assert!(
            matches!(&refused, DeploymentError::Invalid(why)
                if why.contains("channel") && why.contains("prescribes none")),
            "the refusal tells the operator what to write: {refused}"
        );
        assert!(store.is_empty(), "and nothing was stored");

        assert!(matches!(
            store.put(
                "blank",
                BTreeMap::from([("channel".to_string(), "  ".to_string())])
            ),
            Err(DeploymentError::Invalid(_))
        ));
    }

    /// One Package per Agent type, refused at the write rather than puzzled over at resolution —
    /// and the refusal names what is already held.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_deployment_holds_one_package_per_agent_type() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        store
            .put_package("stable", &id("fluent-bit", "3.1.0"), false)
            .expect("the first of its type");
        store
            .put_package("stable", &id("supervisor", "0.4.5"), false)
            .expect("another type is another package");

        let refused = store
            .put_package("stable", &id("fluent-bit", "3.2.0"), false)
            .expect_err("a second fluent-bit is refused");
        assert!(
            matches!(&refused, DeploymentError::TypeTaken { held, .. } if held.version == "3.1.0"),
            "the refusal names what is in the way: {refused}"
        );

        // Writing the same one again is not a collision — it is the request arriving twice.
        store
            .put_package("stable", &id("fluent-bit", "3.1.0"), false)
            .expect("idempotent");
        // And replacing is what the operator asks for explicitly.
        let replaced = store
            .put_package("stable", &id("fluent-bit", "3.2.0"), true)
            .expect("replace");
        assert_eq!(
            replaced.package_for("fluent-bit"),
            Some(&id("fluent-bit", "3.2.0"))
        );
    }

    /// Removing a Package takes it out of the channel, and only that: the Deployment holds no
    /// signature of its own to leave behind (PKG-signed-packages-and-delivery). A Package it does not hold is `NotFound`.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn removing_a_package_takes_it_out_of_the_channel() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        let fluent_bit = id("fluent-bit", "3.1.0");
        assert_eq!(
            store.remove_package("stable", &fluent_bit),
            Err(DeploymentError::NotFound),
            "a package this channel does not hold"
        );
        store
            .put_package("stable", &fluent_bit, false)
            .expect("package");
        let stripped = store
            .remove_package("stable", &fluent_bit)
            .expect("remove the package");
        assert!(stripped.packages.is_empty());
    }

    /// Editing the Selector is not editing the bytes: a Deployment's aim stays writable, and
    /// changing it keeps everything the channel holds.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn the_selector_stays_editable_and_keeps_what_the_ring_holds() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        let fluent_bit = id("fluent-bit", "3.1.0");
        channel(&store, "canary", &[("channel", "canary")]);
        store
            .put_package("canary", &fluent_bit, false)
            .expect("package");

        let widened = channel(&store, "canary", &[("channel", "stable")]);
        assert_eq!(widened.selector["channel"], "stable");
        assert_eq!(widened.package_for("fluent-bit"), Some(&fluent_bit));
    }

    fn described(pairs: &[(&str, &str)]) -> AgentDescription {
        AgentDescription {
            identifying_attributes: pairs
                .iter()
                .map(|(k, v)| attributes::string_attr(k, v))
                .collect(),
            non_identifying_attributes: vec![],
        }
    }

    fn selector(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn an_empty_selector_matches_everything_even_an_undescribed_agent() {
        assert!(matches(&BTreeMap::new(), None));
        assert!(matches(&BTreeMap::new(), Some(&described(&[]))));
    }

    /// SRV-deployments-and-pinned-rollouts §3: equality, AND, over the effective description.
    /// Verifies: SRV-deployments-and-pinned-rollouts
    #[test]
    fn every_selector_pair_must_equal_a_reported_attribute() {
        let desc = described(&[("service.name", "otelcol"), ("os.type", "linux")]);
        let one = selector(&[("os.type", "linux")]);
        let both = selector(&[("os.type", "linux"), ("service.name", "otelcol")]);
        let wrong = selector(&[("os.type", "windows")]);
        let extra = selector(&[("os.type", "linux"), ("env", "prod")]);
        assert!(matches(&one, Some(&desc)));
        assert!(matches(&both, Some(&desc)));
        assert!(!matches(&wrong, Some(&desc)));
        assert!(
            !matches(&extra, Some(&desc)),
            "an unreported key never matches"
        );
        assert!(
            !matches(&one, None),
            "no description matches only the empty Selector"
        );
    }

    /// Verifies: SRV-deployments-and-pinned-rollouts
    #[test]
    fn non_identifying_attributes_match_too() {
        let desc = AgentDescription {
            identifying_attributes: vec![],
            non_identifying_attributes: described(&[("env", "prod")]).identifying_attributes,
        };
        assert!(matches(&selector(&[("env", "prod")]), Some(&desc)));
    }

    /// A Deployment holds Configurations by name beside its Packages, in any number, and one
    /// Configuration may sit in several Deployments (SRV-deployments-and-pinned-rollouts §5). Taking out one it does not
    /// hold says so; a deleted Configuration or Package leaves every Deployment that held it
    /// (SRV-deployments-and-pinned-rollouts §12).
    /// Verifies: SRV-deployments-and-pinned-rollouts
    #[test]
    fn a_deployment_holds_configurations_beside_its_packages() {
        let memory = Memory::default();
        let store = DeploymentStore::open(Box::new(memory.clone())).expect("open");
        channel(&store, "stable", &[("channel", "stable")]);
        channel(&store, "canary", &[("channel", "canary")]);
        let fluent_bit = id("fluent-bit", "3.1.0");
        store
            .put_package("stable", &fluent_bit, false)
            .expect("package");
        assert!(!store.get("stable").expect("stable").holds_nothing());
        assert!(store.get("canary").expect("canary").holds_nothing());

        for name in ["stable", "canary"] {
            store.put_configuration(name, "base").expect("hold base");
        }
        store
            .put_configuration("stable", "base")
            .expect("holding it twice is the request arriving twice");
        store.put_configuration("stable", "extra").expect("extra");
        assert_eq!(
            store
                .get("stable")
                .expect("stable")
                .configurations
                .into_iter()
                .collect::<Vec<_>>(),
            ["base", "extra"]
        );
        assert!(matches!(
            store.put_configuration("missing", "base"),
            Err(DeploymentError::NotFound)
        ));
        assert!(matches!(
            store.remove_configuration("canary", "extra"),
            Err(DeploymentError::Missing(why)) if why.contains("extra")
        ));

        assert_eq!(
            store.drop_configuration("base").expect("drop"),
            ["canary", "stable"],
            "a deleted Configuration leaves every Deployment that held it"
        );
        assert_eq!(store.drop_package(&fluent_bit).expect("drop"), ["stable"]);
        let stable = store.get("stable").expect("stable");
        assert!(stable.packages.is_empty());
        assert_eq!(
            stable.configurations.into_iter().collect::<Vec<_>>(),
            ["extra"]
        );
        let reopened = DeploymentStore::open(Box::new(memory)).expect("reopen");
        assert!(reopened.get("canary").expect("canary").holds_nothing());
    }
}
