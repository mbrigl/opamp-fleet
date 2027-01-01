//! This project's own attribute keys: the `supervisor.*` namespace in which a Client states what
//! it carries and what it installed, and which the Server reads
//! (DEV-libraries-packaged-before-published).
//! They are no semantic convention and no key of the Baseline, so they live here, not in
//! `hivevm_opamp::attributes`.

/// The namespace that is the Supervisor's own statement — the kinds a Client carries, the version
/// of the Package a Supervisor installed — which neither a Managed Process nor an operator's
/// `[attributes]` may state (CLT-client-measures §8 and §10).
pub const SUPERVISOR_PREFIX: &str = "supervisor.";
/// The prefix of the kinds a Client's own Agent reports, one `supervisor.kind.<kind> = "true"` per
/// kind its build carries (CLT-plugins-act-through-the-core §24). Only the Client Agent reports a
/// key under it, and the Server recognises the Client Agent by it
/// (SRV-fleet-record-agents-hosts §19).
pub const SUPERVISOR_KIND_PREFIX: &str = "supervisor.kind.";
/// The version of the Package a Supervisor installed for its Managed Process — the Supervisor's
/// statement, never the process's (CLT-client-measures §8) — and what a Package is held against
/// where it is reported (SRV-deployments-and-pinned-rollouts §14 and §25).
pub const SUPERVISOR_PACKAGE_VERSION: &str = "supervisor.package.version";
/// The Agent type the Client's own Agent presents as `service.name`: the role it plays on the
/// host, the Agent that supervises the others. A constant, not the configured instance name —
/// every Client in a fleet is the same kind of thing. The Server reads it here to refuse what only
/// a Supervisor's Package may take, such as an uninstall (PKG-uninstall-explicit-until-put-back
/// §2).
pub const CLIENT_AGENT_TYPE: &str = "supervisor";

#[cfg(test)]
mod tests {
    use super::*;

    /// The pairs of a fixed example, one `key=value` per line.
    fn pairs(text: &str) -> Vec<(&str, &str)> {
        text.lines()
            .map(|line| line.split_once('=').expect("key=value"))
            .collect()
    }

    /// The fixed examples hold what a Client's own Agent and a Managed Process's Agent report under
    /// this project's keys: the Agent type, a kind the build carries and the ask for both
    /// signatures, and the version of the installed Package
    /// (DEV-libraries-packaged-before-published
    /// §16).
    /// Verifies: DEV-libraries-packaged-before-published, CLT-client-measures
    #[test]
    fn the_fixed_attributes_are_this_projects_keys() {
        let client = pairs(include_str!("../examples/client-attributes.txt"));
        assert_eq!(client[0], ("service.name", CLIENT_AGENT_TYPE));
        assert!(client[1].0.starts_with(SUPERVISOR_KIND_PREFIX));
        assert_eq!(client[1].1, "true");
        assert_eq!(
            client[2],
            (
                crate::package::SIGNATURE_ATTRIBUTE,
                crate::package::SIGNATURE_HYBRID
            )
        );
        let managed = pairs(include_str!("../examples/managed-attributes.txt"));
        assert_eq!(managed, [(SUPERVISOR_PACKAGE_VERSION, "1.2.3")]);
        assert!(SUPERVISOR_PACKAGE_VERSION.starts_with(SUPERVISOR_PREFIX));
    }

    /// The kind prefix is the wire spelling both ends share, and it sits inside the Supervisor's
    /// namespace, so refusing every `supervisor.*` key of `[attributes]` also refuses a forged kind
    /// (CLT-client-measures §10, SRV-fleet-record-agents-hosts §19).
    // Verifies: CLT-client-measures
    #[test]
    fn the_kind_prefix_lies_in_the_supervisors_namespace() {
        assert_eq!(SUPERVISOR_KIND_PREFIX, "supervisor.kind.");
        assert!(SUPERVISOR_KIND_PREFIX.starts_with(SUPERVISOR_PREFIX));
    }
}
