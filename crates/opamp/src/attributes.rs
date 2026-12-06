//! The Baseline's attribute keys, and reading a string out of a set of them (DEV-six-crates-tokio-axum-socket2).
//!
//! An `AgentDescription` carries its identity as `KeyValue` pairs, and the keys are fixed strings
//! the Baseline names. Both ends match on the same ones —
//! [CLT-agent-and-gateway-measures](../../../docs/adr/CLT-agent-and-gateway-measures.md)
//! gives `service.name` and `service.instance.name` their meaning, and
//! [PKG-signed-packages-and-delivery](../../../docs/adr/PKG-signed-packages-and-delivery.md) makes them
//! decide *which binary a host is offered*.
//!
//! Spelled as literals at each use, a typo in one of them is not a compile error: it is a Selector
//! that quietly matches nothing, or a package that reaches nobody. As constants it is a name the
//! compiler knows. That is the whole reason they live here rather than in each end.

use crate::proto::{any_value, AgentDescription, AnyValue, ArrayValue, KeyValue};

/// The Agent *type* — a Collector distribution, this Client — never an operator's name for one
/// (CLT-agent-and-gateway-measures). A package is matched against it
/// (PKG-signed-packages-and-delivery).
pub const SERVICE_NAME: &str = "service.name";
/// The namespace a Managed Process may state its own attributes in, and the only one it may
/// (CLT-agent-and-gateway-measures): every key it reports outside it is dropped.
pub const SERVICE_PREFIX: &str = "service.";
/// The Agent's identity — the Supervisor's uid, never a Managed Process's word (CLT-agent-and-gateway-measures).
pub const SERVICE_INSTANCE_ID: &str = "service.instance.id";
/// The operator's name for one Agent (CLT-agent-and-gateway-measures).
pub const SERVICE_INSTANCE_NAME: &str = "service.instance.name";
/// The namespace an Agent runs in, reported only where the environment uses one.
pub const SERVICE_NAMESPACE: &str = "service.namespace";
/// The version the Agent reports for itself.
pub const SERVICE_VERSION: &str = "service.version";
/// The namespace that is the Supervisor's own statement — the kinds a Client carries, the version
/// of the Package a Supervisor installed — which neither a Managed Process nor an operator's
/// `[attributes]` may state (CLT-agent-and-gateway-measures §8 and §10).
pub const SUPERVISOR_PREFIX: &str = "supervisor.";
/// The prefix of the kinds a Client's own Agent reports, one `supervisor.kind.<kind> = "true"` per
/// kind its build carries (CLT-plugins-act-through-the-core §24). Only the Client Agent reports a key under it, and
/// the Server recognises the Client Agent by it (SRV-fleet-record-agents-hosts §19).
pub const SUPERVISOR_KIND_PREFIX: &str = "supervisor.kind.";
/// The version of the Package a Supervisor installed for its Managed Process — the Supervisor's
/// statement, never the process's (CLT-agent-and-gateway-measures §8) — and what a Package is held against
/// where it is reported (SRV-deployments-and-pinned-rollouts §14 and §25).
pub const SUPERVISOR_PACKAGE_VERSION: &str = "supervisor.package.version";
/// The operating system in the semantic-convention spelling (`linux`, `darwin`, `windows`) — half
/// of the platform a package artifact is chosen by (PKG-signed-packages-and-delivery).
pub const OS_TYPE: &str = "os.type";
/// The human-readable operating system description, e.g. `Ubuntu 26.04 LTS`.
pub const OS_DESCRIPTION: &str = "os.description";
/// The architecture in the semantic-convention spelling (`amd64`, `arm64`) — the other half of the
/// platform (PKG-signed-packages-and-delivery).
pub const HOST_ARCH: &str = "host.arch";
/// The operating system's name, e.g. `Ubuntu`.
pub const OS_NAME: &str = "os.name";
/// The operating system's version string.
pub const OS_VERSION: &str = "os.version";
/// The operating system's build identifier.
pub const OS_BUILD_ID: &str = "os.build_id";
/// The host's name, as the host reports it.
pub const HOST_NAME: &str = "host.name";
/// The host's unique identifier, such as a machine id.
pub const HOST_ID: &str = "host.id";
/// The model name of the host's CPU.
pub const HOST_CPU_MODEL_NAME: &str = "host.cpu.model.name";
/// The host's IP addresses, a string array excluding loopback interfaces.
pub const HOST_IP: &str = "host.ip";
/// The host's MAC addresses, a string array excluding loopback interfaces.
pub const HOST_MAC: &str = "host.mac";

/// The string value of `key`, or `None` when the attribute is absent, holds another type, or is
/// empty.
///
/// **An empty string is not a value.** That rule is load-bearing rather than tidy: PKG-signed-packages-and-delivery refuses
/// to offer a package to an Agent of another type, and an Agent reporting `service.name = ""` must
/// therefore match no package at all rather than match every untyped one. Stating it here is the
/// point of the module — one of the two copies this replaces enforced it and the other did not.
#[must_use]
pub fn string_value<'a>(attributes: &'a [KeyValue], key: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|kv| kv.key == key)
        .and_then(|kv| kv.value.as_ref())
        .and_then(|value| value.value.as_ref())
        .and_then(|value| match value {
            any_value::Value::StringValue(s) if !s.is_empty() => Some(s.as_str()),
            _ => None,
        })
}

/// The string value of `key` in either attribute set of `description`: the identifying set first,
/// then the non-identifying one. The Server reads a Selector's keys, an Agent's machine and the
/// values the fleet reports so (SRV-deployments-and-pinned-rollouts §3), and reads them here alone,
/// so the paths cannot drift.
#[must_use]
pub fn reported<'a>(description: &'a AgentDescription, key: &str) -> Option<&'a str> {
    string_value(&description.identifying_attributes, key)
        .or_else(|| string_value(&description.non_identifying_attributes, key))
}

/// The Agent type an Agent reports: its `service.name`, read from the identifying attributes
/// alone (CLT-agent-and-gateway-measures §1). A `service.name` among the non-identifying attributes
/// is no type: the list, the filter, the Configurations and the Packages all read this one.
#[must_use]
pub fn agent_type(description: &AgentDescription) -> Option<&str> {
    string_value(&description.identifying_attributes, SERVICE_NAME)
}

/// The version an Agent reports for itself: its `service.version`, read from the identifying
/// attributes alone, where the Agent type is (CLT-agent-and-gateway-measures §4).
#[must_use]
pub fn agent_version(description: &AgentDescription) -> Option<&str> {
    string_value(&description.identifying_attributes, SERVICE_VERSION)
}

/// One attribute as the protocol carries it: a key and a string value.
#[must_use]
pub fn string_attr(key: &str, value: &str) -> KeyValue {
    KeyValue {
        key: key.to_string(),
        value: Some(AnyValue {
            value: Some(any_value::Value::StringValue(value.to_string())),
        }),
    }
}

/// One attribute carrying a string array — the shape the conventions give `host.ip` and
/// `host.mac`. The wire keeps the typed original; a viewer decides how to render it.
#[must_use]
pub fn string_array_attr(key: &str, values: &[String]) -> KeyValue {
    KeyValue {
        key: key.to_string(),
        value: Some(AnyValue {
            value: Some(any_value::Value::ArrayValue(ArrayValue {
                values: values
                    .iter()
                    .map(|value| AnyValue {
                        value: Some(any_value::Value::StringValue(value.clone())),
                    })
                    .collect(),
            })),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs() -> Vec<KeyValue> {
        vec![
            string_attr(SERVICE_NAME, "otelcol-contrib"),
            string_attr(SERVICE_INSTANCE_NAME, "edge-01"),
            string_attr(SERVICE_VERSION, ""),
            KeyValue {
                key: "port".to_string(),
                value: Some(AnyValue {
                    value: Some(any_value::Value::IntValue(4320)),
                }),
            },
            KeyValue {
                key: "no.value".to_string(),
                value: None,
            },
        ]
    }

    #[test]
    fn a_string_array_attribute_carries_each_value_typed() {
        let attr = string_array_attr("host.ip", &["10.0.0.7".into(), "192.168.1.140".into()]);
        assert_eq!(attr.key, "host.ip");
        let Some(any_value::Value::ArrayValue(list)) =
            attr.value.as_ref().and_then(|v| v.value.as_ref())
        else {
            panic!("expected an array value");
        };
        let values: Vec<_> = list
            .values
            .iter()
            .filter_map(|v| match v.value.as_ref() {
                Some(any_value::Value::StringValue(s)) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(values, ["10.0.0.7", "192.168.1.140"]);
    }

    #[test]
    fn reads_the_string_an_agent_reported() {
        let attrs = attrs();
        assert_eq!(string_value(&attrs, SERVICE_NAME), Some("otelcol-contrib"));
        assert_eq!(string_value(&attrs, SERVICE_INSTANCE_NAME), Some("edge-01"));
    }

    /// The rule PKG-signed-packages-and-delivery leans on: an Agent that reports its type as an empty string reports no
    /// type, so it matches no package rather than every untyped one.
    /// Verifies: DEV-six-crates-tokio-axum-socket2
    #[test]
    fn an_empty_string_is_not_a_value() {
        assert_eq!(string_value(&attrs(), SERVICE_VERSION), None);
    }

    #[test]
    fn what_is_absent_or_not_a_string_reads_as_nothing() {
        let attrs = attrs();
        assert_eq!(string_value(&attrs, "port"), None, "an int is not a string");
        assert_eq!(string_value(&attrs, "no.value"), None);
        assert_eq!(string_value(&attrs, HOST_ARCH), None, "never reported");
        assert_eq!(string_value(&[], SERVICE_NAME), None);
    }

    /// The first match wins rather than the last, so a duplicate key cannot change an Agent's
    /// identity by being appended to its description.
    #[test]
    fn the_first_of_a_duplicated_key_wins() {
        let attrs = vec![
            string_attr(SERVICE_NAME, "first"),
            string_attr(SERVICE_NAME, "second"),
        ];
        assert_eq!(string_value(&attrs, SERVICE_NAME), Some("first"));
    }

    #[test]
    fn round_trips_through_the_pair_the_protocol_carries() {
        let kv = string_attr(OS_TYPE, "linux");
        assert_eq!(kv.key, OS_TYPE);
        assert_eq!(
            string_value(std::slice::from_ref(&kv), OS_TYPE),
            Some("linux")
        );
    }

    /// The kind prefix is the wire spelling both ends share, and it sits inside the Supervisor's
    /// namespace, so refusing every `supervisor.*` key of `[attributes]` also refuses a forged kind
    /// (CLT-agent-and-gateway-measures §10, SRV-fleet-record-agents-hosts §19).
    // Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn the_kind_prefix_lies_in_the_supervisors_namespace() {
        assert_eq!(SUPERVISOR_KIND_PREFIX, "supervisor.kind.");
        assert!(SUPERVISOR_KIND_PREFIX.starts_with(SUPERVISOR_PREFIX));
    }

    fn described(identifying: Vec<KeyValue>, non_identifying: Vec<KeyValue>) -> AgentDescription {
        AgentDescription {
            identifying_attributes: identifying,
            non_identifying_attributes: non_identifying,
        }
    }

    #[test]
    fn a_reported_key_is_read_from_the_identifying_set_first() {
        let both = described(
            vec![string_attr("channel", "stable")],
            vec![string_attr("channel", "beta"), string_attr("site", "fra")],
        );
        assert_eq!(reported(&both, "channel"), Some("stable"));
        assert_eq!(reported(&both, "site"), Some("fra"));
        assert_eq!(reported(&both, "absent"), None);
        let empty_first = described(
            vec![string_attr("channel", "")],
            vec![string_attr("channel", "beta")],
        );
        assert_eq!(reported(&empty_first, "channel"), Some("beta"));
    }

    #[test]
    fn the_agent_type_and_version_are_read_from_the_identifying_set_alone() {
        let identifying = described(
            vec![
                string_attr(SERVICE_NAME, "otelcol"),
                string_attr(SERVICE_VERSION, "0.1.0"),
            ],
            vec![],
        );
        assert_eq!(agent_type(&identifying), Some("otelcol"));
        assert_eq!(agent_version(&identifying), Some("0.1.0"));
        let elsewhere = described(
            vec![],
            vec![
                string_attr(SERVICE_NAME, "otelcol"),
                string_attr(SERVICE_VERSION, "0.1.0"),
            ],
        );
        assert_eq!(agent_type(&elsewhere), None);
        assert_eq!(agent_version(&elsewhere), None);
        let twice = described(
            vec![
                string_attr(SERVICE_NAME, "first"),
                string_attr(SERVICE_NAME, "second"),
            ],
            vec![],
        );
        assert_eq!(agent_type(&twice), Some("first"));
    }
}
