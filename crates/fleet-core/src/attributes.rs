//! This project's own attribute keys: the `supervisor.*` namespace in which a Client states what
//! it carries and what it installed, and which the Server reads (DEV-ten-crates-drivers-apart).
//! They are no semantic convention and no key of the Baseline, so they live here, not in
//! `hivevm_opamp::attributes`.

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

#[cfg(test)]
mod tests {
    use super::*;

    /// The kind prefix is the wire spelling both ends share, and it sits inside the Supervisor's
    /// namespace, so refusing every `supervisor.*` key of `[attributes]` also refuses a forged kind
    /// (CLT-agent-and-gateway-measures §10, SRV-fleet-record-agents-hosts §19).
    // Verifies: CLT-agent-and-gateway-measures
    #[test]
    fn the_kind_prefix_lies_in_the_supervisors_namespace() {
        assert_eq!(SUPERVISOR_KIND_PREFIX, "supervisor.kind.");
        assert!(SUPERVISOR_KIND_PREFIX.starts_with(SUPERVISOR_PREFIX));
    }
}
