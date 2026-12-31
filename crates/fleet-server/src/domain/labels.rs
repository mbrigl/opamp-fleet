//! Server-set labels on an Agent, and the effective description Selectors match
//! (SRV-fleet-record-agents-hosts).
//!
//! The attribute a staged rollout wants — `rollout = "canary"` — is one an operator invents, and a
//! label lets the operator invent it on the Server. Invented in `supervisor.toml` on the machine,
//! moving a host between channels would be a file edit plus a restart *on that host*: the per-host
//! wiring PKG-signed-packages-and-delivery removes, surviving in the one place it matters most.
//!
//! A label joins the attribute set a Deployment's Selector matches against
//! (SRV-deployments-and-pinned-rollouts), which releases Configurations and packages alike. It
//! never travels to the Agent: it is an input to matching here, and the Agent experiences it only
//! as the Configurations and the packages it is offered. Labels are part of the Agent's record
//! (SRV-fleet-record-agents-hosts §21), and the labels of a Client's own Agent hold for that
//! Client's other Agents (SRV-fleet-record-agents-hosts §19).
//!
//! **A label can never restate a reported attribute.** `os.type` and `host.arch` decide which
//! artifact an Agent is offered (PKG-signed-packages-and-delivery) and `service.name` decides which
//! packages fit it at all (PKG-signed-packages-and-delivery), so a label that outranked them would
//! let a typo hand a Windows binary to a Linux host. Labels annotate; they do not correct. **And
//! nothing an Agent reports or an operator labels can speak in the Server's name**: `fleet.*` is
//! the Server's own, filled from the Host's certificate (SRV-fleet-record-agents-hosts §18
//! and §20). **Nor can a label speak in a Supervisor's**:
//! `supervisor.*` is what a Supervisor states about its Client and the Package it installed
//! (CLT-client-measures §10), and a label is refused there as in
//! `fleet.*` (SRV-fleet-record-agents-hosts §20). **Nor can a label say which package signatures
//! a Client requires**: `opamp_fleet.package.signature` is what a Client holding both keys reports
//! (SEC-post-quantum-hybrid §22 and §26), and a label that set it would have an Ed25519-only
//! Client offered a pair it cannot check. A label already stored
//! with a key in either space is ignored: it enters no effective description and nothing inherits
//! it, and the fleet row lists it as ignored.

use std::collections::{BTreeMap, BTreeSet};

use fleet_protocol::attributes::SUPERVISOR_KIND_PREFIX;
use hivevm_opamp::attributes::{HOST_ID, HOST_NAME};
use hivevm_opamp::proto::AgentDescription;

/// The key prefix only the Server fills (SRV-fleet-record-agents-hosts §20).
pub const RESERVED_PREFIX: &str = "fleet.";

/// Whether a label key is in a space no label may speak in: the Server's `fleet.` or a Supervisor's
/// `supervisor.` (SRV-fleet-record-agents-hosts §20), or the key that says which package
/// signatures a Client requires, which only the Agent reports (SEC-post-quantum-hybrid §26).
pub fn is_reserved_label(key: &str) -> bool {
    key.starts_with(RESERVED_PREFIX)
        || key.starts_with(fleet_protocol::attributes::SUPERVISOR_PREFIX)
        || key == fleet_protocol::package::SIGNATURE_ATTRIBUTE
}

/// The labels a Client Agent's group inherits (SRV-fleet-record-agents-hosts §19): its own, without
/// the ones in a reserved space, which match nothing.
pub fn inheritable(labels: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    labels
        .iter()
        .filter(|(key, _)| !is_reserved_label(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Why a label set was refused (`PUT /api/v1/agents/{uid}/labels`).
pub enum LabelError {
    /// No Agent of that identity is known. Labels are attached to something the Server has seen.
    UnknownAgent,
    /// A pair no Selector could use, or a key in the Server's reserved `fleet.` space or the
    /// Supervisor's `supervisor.` space.
    Invalid(String),
    /// A label key the Agent already reports. Refused rather than applied: a label that could
    /// override `os.type`, `host.arch`, or `service.name` would let a slip in the UI offer an
    /// Agent an artifact built for another machine (PKG-signed-packages-and-delivery).
    RestatesReported(String),
    /// The Agent's record could not be written.
    Storage(String),
}

/// Whether a label set can be applied: an empty key or value can match no Selector and is far more
/// likely a mistake than an intent, a `fleet.` key is the Server's own, and a `supervisor.` key a
/// Supervisor's (SRV-fleet-record-agents-hosts §20).
pub fn check_pairs(set: &BTreeMap<String, String>) -> Result<(), String> {
    for (key, value) in set {
        if key.contains('\0') || value.contains('\0') {
            return Err(format!(
                "label {key:?} holds a NUL character, which no Selector can be written with"
            ));
        }
        if key.trim().is_empty() {
            return Err("a label key cannot be empty".to_string());
        }
        if key.starts_with(RESERVED_PREFIX) {
            return Err(format!(
                "label {key:?} is in the Server's reserved {RESERVED_PREFIX:?} space — the Server \
                 fills those keys from the certificate of the Host an Agent arrives over; choose \
                 another key"
            ));
        }
        if key.starts_with(fleet_protocol::attributes::SUPERVISOR_PREFIX) {
            return Err(format!(
                "label {key:?} is in the Supervisor's reserved {:?} space — a Supervisor states \
                 those keys, the kinds its Client carries and the version of the Package it \
                 installed; choose another key",
                fleet_protocol::attributes::SUPERVISOR_PREFIX
            ));
        }
        if key == fleet_protocol::package::SIGNATURE_ATTRIBUTE {
            return Err(format!(
                "label {key:?} is the Client's own statement of which package signatures it \
                 requires — a Client holding both keys reports it, and a label cannot set it; \
                 set [packages] verification_key_ml_dsa on the host instead"
            ));
        }
        if value.trim().is_empty() {
            return Err(format!(
                "label {key:?} has an empty value — remove the key instead, or give it the value a \
                 Selector should match"
            ));
        }
    }
    Ok(())
}

/// The keys this Agent reports, which a label may not restate.
pub fn reported_keys(description: Option<&AgentDescription>) -> Vec<&str> {
    let Some(description) = description else {
        return Vec::new();
    };
    description
        .identifying_attributes
        .iter()
        .chain(&description.non_identifying_attributes)
        .map(|kv| kv.key.as_str())
        .collect()
}

/// What an Agent's effective description is built from (SRV-fleet-record-agents-hosts §18), in
/// order of precedence: for each key the first source that has it.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    /// The `fleet.host.*` values of the Host the Agent arrived over directly; empty behind a
    /// Gateway and without `[client_ca]`.
    pub host: &'a BTreeMap<String, String>,
    /// What the Agent reported: identifying attributes, then non-identifying ones.
    pub reported: Option<&'a AgentDescription>,
    /// The Agent's own labels.
    pub own: &'a BTreeMap<String, String>,
    /// The labels of its Client Agent (SRV-fleet-record-agents-hosts §19).
    pub inherited: &'a BTreeMap<String, String>,
}

impl Sources<'_> {
    /// Whether the effective description is exactly what the Agent reported — no Host value, no
    /// label, and no reported attribute left out. The overwhelming majority of Agents, so the
    /// fleet view borrows rather than builds for them.
    pub fn adds_nothing(&self) -> bool {
        self.host.is_empty()
            && self.own.is_empty()
            && self.inherited.is_empty()
            && !self.reported.is_some_and(|description| {
                description
                    .identifying_attributes
                    .iter()
                    .chain(&description.non_identifying_attributes)
                    .any(|kv| kv.key.starts_with(RESERVED_PREFIX))
            })
    }
}

/// The description a Selector is matched against (SRV-fleet-record-agents-hosts §18): the Host's
/// values, what the Agent reported without its `fleet.*` attributes, its own labels and then its
/// Client Agent's, none in `fleet.*` or `supervisor.*` (clause 20) — each key from the first source
/// that has it.
///
/// Reported wins over every label. The API refuses a colliding key up front, so this is the second
/// line rather than the first — but it is the one that holds when an Agent *starts* reporting a
/// key that was labelled earlier, which no up-front check can prevent. A Host value wins over
/// everything: an Agent cannot claim another Host's subject values.
pub fn effective_description(sources: &Sources<'_>) -> Option<AgentDescription> {
    if sources.adds_nothing() {
        return sources.reported.cloned();
    }
    let reported = sources.reported.cloned().unwrap_or_default();
    let ours = |key: &str| key.starts_with(RESERVED_PREFIX);
    let mut effective = AgentDescription {
        identifying_attributes: reported
            .identifying_attributes
            .into_iter()
            .filter(|kv| !ours(&kv.key))
            .collect(),
        non_identifying_attributes: sources
            .host
            .iter()
            .map(|(key, value)| hivevm_opamp::attributes::string_attr(key, value))
            .chain(
                reported
                    .non_identifying_attributes
                    .into_iter()
                    .filter(|kv| !ours(&kv.key)),
            )
            .collect(),
    };
    let mut taken: BTreeSet<String> = reported_keys(Some(&effective))
        .into_iter()
        .map(str::to_string)
        .collect();
    for (key, value) in sources.own.iter().chain(sources.inherited) {
        if is_reserved_label(key) || !taken.insert(key.clone()) {
            continue;
        }
        effective
            .non_identifying_attributes
            .push(hivevm_opamp::attributes::string_attr(key, value));
    }
    Some(effective)
}

/// The labels this Agent has that its own reports shadow — set, and matching nothing.
///
/// Surfaced on the fleet row rather than dropped in silence: doing what can be done and saying what
/// was not is what SEC-connection-settings-never-plaintext does for connection settings.
pub fn shadowed(
    description: Option<&AgentDescription>,
    labels: &BTreeMap<String, String>,
) -> Vec<String> {
    let reported = reported_keys(description);
    labels
        .keys()
        .filter(|key| reported.iter().any(|r| r == key))
        .cloned()
        .collect()
}

/// The reported attributes left out of the effective description because their key is the
/// Server's own (SRV-fleet-record-agents-hosts §20), in the order reported.
pub fn ignored(description: Option<&AgentDescription>) -> Vec<String> {
    reported_keys(description)
        .into_iter()
        .filter(|key| key.starts_with(RESERVED_PREFIX))
        .map(str::to_string)
        .collect()
}

/// The labels this Agent has in a reserved space (SRV-fleet-record-agents-hosts §20)
/// — stored, and matching nothing. Listed on the fleet row, as a shadowed label is,
/// rather than dropped in silence.
pub fn ignored_labels(labels: &BTreeMap<String, String>) -> Vec<String> {
    labels
        .keys()
        .filter(|key| is_reserved_label(key))
        .cloned()
        .collect()
}

/// Whether this is a Client's own Agent: it alone reports `supervisor.kind.*`
/// (CLT-plugins-act-through-the-core §24, SRV-fleet-record-agents-hosts §19).
pub fn is_client_agent(description: Option<&AgentDescription>) -> bool {
    description.is_some_and(|description| {
        description
            .non_identifying_attributes
            .iter()
            .any(|kv| kv.key.starts_with(SUPERVISOR_KIND_PREFIX))
    })
}

/// The machine an Agent behind a Gateway says it runs on (SRV-fleet-record-agents-hosts §19): its
/// `host.id`, or its `host.name` where it reports no `host.id`. Kept apart, so a `host.id` never
/// equals a `host.name` that happens to be spelled alike. `None` when it reports neither.
pub fn machine(description: Option<&AgentDescription>) -> Option<String> {
    let description = description?;
    let reported = |key: &str| hivevm_opamp::attributes::reported(description, key);
    reported(HOST_ID)
        .map(|id| format!("{HOST_ID}={id}"))
        .or_else(|| reported(HOST_NAME).map(|name| format!("{HOST_NAME}={name}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(pairs: &[(&str, &str)]) -> AgentDescription {
        AgentDescription {
            identifying_attributes: vec![hivevm_opamp::attributes::string_attr(
                "service.name",
                "otelcol",
            )],
            non_identifying_attributes: pairs
                .iter()
                .map(|(k, v)| hivevm_opamp::attributes::string_attr(k, v))
                .collect(),
        }
    }

    fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    static NONE: BTreeMap<String, String> = BTreeMap::new();

    /// The description of an Agent that arrived over no Host and has no Client Agent: what it
    /// reported plus its own labels.
    fn with_labels(
        description: Option<&AgentDescription>,
        own: &BTreeMap<String, String>,
    ) -> Option<AgentDescription> {
        effective_description(&Sources {
            host: &NONE,
            reported: description,
            own,
            inherited: &NONE,
        })
    }

    /// The point of the decision: a label is matchable exactly like a reported attribute, so a
    /// Selector written for `rollout = canary` finds a host an operator moved into that channel.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_label_is_matched_like_a_reported_attribute() {
        let described = described(&[("os.type", "linux")]);
        let effective =
            with_labels(Some(&described), &labels(&[("rollout", "canary")])).expect("some");
        assert!(crate::domain::deployments::matches(
            &labels(&[("rollout", "canary")]),
            Some(&effective)
        ));
        // And the reported ones still match, so a label adds reach rather than replacing it.
        assert!(crate::domain::deployments::matches(
            &labels(&[("os.type", "linux")]),
            Some(&effective)
        ));
    }

    /// Only the Agent says which package signatures its Client requires: a label with the key is
    /// refused, and one stored anyway, own or inherited, does not make the Agent require both
    /// (SEC-post-quantum-hybrid §26).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_label_cannot_make_an_agent_require_both_signatures() {
        let key = fleet_protocol::package::SIGNATURE_ATTRIBUTE;
        let hybrid = labels(&[(key, fleet_protocol::package::SIGNATURE_HYBRID)]);
        let refused = check_pairs(&hybrid).expect_err("the key is the Client's");
        assert!(refused.contains(key), "{refused}");
        assert!(inheritable(&hybrid).is_empty());

        let plain = described(&[("os.type", "linux")]);
        for (own, inherited) in [(&hybrid, &NONE), (&NONE, &hybrid)] {
            let effective = effective_description(&Sources {
                host: &NONE,
                reported: Some(&plain),
                own,
                inherited,
            });
            assert!(
                !crate::domain::packages::requires_pair(effective.as_ref()),
                "a stored label is ignored"
            );
        }
        let reported = described(&[(key, fleet_protocol::package::SIGNATURE_HYBRID)]);
        assert!(crate::domain::packages::requires_pair(
            with_labels(Some(&reported), &NONE).as_ref()
        ));
    }

    /// The crux (SRV-fleet-record-agents-hosts §20): reported wins. A label that could rewrite
    /// `os.type` would let a slip in the UI offer this Agent an artifact built for another machine.
    /// Verifies: SRV-fleet-record-agents-hosts, PKG-signed-packages-and-delivery
    #[test]
    fn a_label_never_overrides_what_the_agent_reports() {
        let described = described(&[("os.type", "linux")]);
        let effective =
            with_labels(Some(&described), &labels(&[("os.type", "windows")])).expect("some");
        assert!(
            crate::domain::deployments::matches(&labels(&[("os.type", "linux")]), Some(&effective)),
            "the reported platform is what matches"
        );
        assert!(
            !crate::domain::deployments::matches(
                &labels(&[("os.type", "windows")]),
                Some(&effective)
            ),
            "and the label does not"
        );
        assert_eq!(
            shadowed(Some(&described), &labels(&[("os.type", "windows")])),
            ["os.type"],
            "the shadowed label is surfaced, not silently dropped"
        );
    }

    /// An Agent that has described itself with nothing can still be labelled — it is the operator's
    /// annotation, not a report.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn an_agent_that_reported_nothing_can_still_be_labelled() {
        let effective = with_labels(None, &labels(&[("rollout", "canary")])).expect("some");
        assert!(crate::domain::deployments::matches(
            &labels(&[("rollout", "canary")]),
            Some(&effective)
        ));
    }

    /// An empty key or value is refused, and so is a key in the Server's `fleet.` space or the
    /// Supervisor's `supervisor.` space, each naming the key and its space.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn empty_keys_and_values_and_fleet_keys_are_refused() {
        assert!(check_pairs(&labels(&[("rollout", "canary")])).is_ok());
        assert!(check_pairs(&labels(&[("", "canary")])).is_err());
        assert!(check_pairs(&labels(&[("rollout", "  ")])).is_err());
        let refused = check_pairs(&labels(&[("fleet.x", "1")])).expect_err("reserved");
        assert!(refused.contains("\"fleet.x\""), "{refused}");
        assert!(refused.contains("the Server's reserved"), "{refused}");
        assert!(check_pairs(&labels(&[("fleetwide", "1")])).is_ok());
        for key in [
            "supervisor.kind.collector",
            "supervisor.package.version",
            "supervisor.x",
        ] {
            let refused = check_pairs(&labels(&[(key, "true")])).expect_err(key);
            assert!(refused.contains(&format!("{key:?}")), "{refused}");
            assert!(refused.contains("the Supervisor's reserved"), "{refused}");
        }
        assert!(check_pairs(&labels(&[("supervisor", "night shift")])).is_ok());
        assert!(check_pairs(&labels(&[("supervisor_team", "ops")])).is_ok());
    }

    /// A label already stored in the Supervisor's space — accepted before the refusal above — is
    /// ignored: whether the Agent's own or its Client Agent's, it never reaches the effective
    /// description, so no Selector matches it and package matching never reads it as the version a
    /// Supervisor installed; the label beside it still matches, and the fleet row lists it.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_stored_label_in_the_supervisors_space_is_ignored() {
        let described = described(&[("os.type", "linux")]);
        let stored = labels(&[
            ("supervisor.kind.x", "true"),
            ("supervisor.package.version", "9.9.9"),
            ("rollout", "canary"),
        ]);
        for (own, inherited) in [(&stored, &NONE), (&NONE, &stored)] {
            let effective = effective_description(&Sources {
                host: &NONE,
                reported: Some(&described),
                own,
                inherited,
            })
            .expect("some");
            let keys = reported_keys(Some(&effective));
            assert!(
                !keys.iter().any(|key| key.starts_with("supervisor.")),
                "{keys:?}"
            );
            assert!(!crate::domain::deployments::matches(
                &labels(&[("supervisor.kind.x", "true")]),
                Some(&effective)
            ));
            assert!(crate::domain::deployments::matches(
                &labels(&[("rollout", "canary")]),
                Some(&effective)
            ));
        }
        assert_eq!(
            ignored_labels(&stored),
            ["supervisor.kind.x", "supervisor.package.version"]
        );
        assert_eq!(inheritable(&stored), labels(&[("rollout", "canary")]));
    }

    /// The Host's values come first, a reported `fleet.*` attribute is left out and listed, the
    /// Agent's own label wins over its Client Agent's, and a reported attribute wins over both.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn the_effective_description_takes_each_key_from_the_first_source_that_has_it() {
        let reported = described(&[
            ("fleet.host.organization", "Mitbewerber AG"),
            ("os.type", "linux"),
        ]);
        let host = labels(&[("fleet.host.organization", "Kunde GmbH")]);
        let own = labels(&[("ring", "early")]);
        let inherited = labels(&[("ring", "late"), ("site", "wien"), ("os.type", "windows")]);
        let sources = Sources {
            host: &host,
            reported: Some(&reported),
            own: &own,
            inherited: &inherited,
        };
        let effective = effective_description(&sources).expect("some");
        let matches = |pairs: &[(&str, &str)]| {
            crate::domain::deployments::matches(&labels(pairs), Some(&effective))
        };
        assert!(matches(&[("fleet.host.organization", "Kunde GmbH")]));
        assert!(!matches(&[("fleet.host.organization", "Mitbewerber AG")]));
        assert!(matches(&[("ring", "early")]), "its own label wins");
        assert!(
            matches(&[("site", "wien")]),
            "the Client Agent's label holds"
        );
        assert!(matches(&[("os.type", "linux")]), "reported wins over both");
        assert_eq!(ignored(Some(&reported)), ["fleet.host.organization"]);

        // Without a Host, a reported `fleet.*` attribute is still left out.
        let alone = effective_description(&Sources {
            host: &NONE,
            ..sources
        })
        .expect("some");
        assert!(!crate::domain::deployments::matches(
            &labels(&[("fleet.host.organization", "Mitbewerber AG")]),
            Some(&alone)
        ));
    }

    /// The Client Agent is the one reporting `supervisor.kind.*`, and the machine behind a Gateway
    /// is its `host.id`, else its `host.name`.
    #[test]
    fn a_client_agent_and_its_machine_are_read_from_the_report() {
        let client = described(&[("supervisor.kind.collector", "true"), ("host.id", "m-1")]);
        let supervisor = described(&[("host.name", "edge-01")]);
        assert!(is_client_agent(Some(&client)));
        assert!(!is_client_agent(Some(&supervisor)));
        assert_eq!(machine(Some(&client)).as_deref(), Some("host.id=m-1"));
        assert_eq!(
            machine(Some(&supervisor)).as_deref(),
            Some("host.name=edge-01")
        );
        assert_eq!(machine(Some(&described(&[]))), None);
    }
}
