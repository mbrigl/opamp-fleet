//! The server side of an Agent's OpAMP state.
//!
//! It decides what a report's `sequence_num` says, how a reported component map is taken into
//! what a server keeps of the Agent, when a reply asks for the full component map, and the shape
//! of an error reply. **Where** a server keeps an Agent's state, and what it does with it, is the
//! application's: each function takes the values it kept and the report, and the application's
//! own record stays its own.
//!
//! Some of it is the specification's, and some of it is this crate's reading where the
//! specification leaves a server to judge:
//!
//! - **The specification's.** An Agent may omit from a report what did not change since its last
//!   one. `sequence_num` grows by exactly one per report, so a server that sees any other number
//!   missed a report and may ask for the full state with `ReportFullState`. A component map may be
//!   omitted unless the server asked for it with `ReportAvailableComponents`.
//! - **This crate's heuristics.** A report without `agent_description` counts as compressed. A
//!   lower `sequence_num` than the last counts as an Agent that restarted. A hash without its map
//!   is asked for once per hash.
//!
//! It performs no I/O and needs only `hivevm-opamp` and the standard library, like
//! `client::protocol` on the other side.

// DEV-communication-libraries-count-senders.

use std::time::Duration;

use crate::proto::{
    server_error_response, AgentToServer, AvailableComponents, RetryInfo, ServerErrorResponse,
    ServerErrorResponseType, ServerToAgent,
};

/// What a report's `sequence_num` says against the last one a server holds of its Agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sequence {
    /// The report is compressed, and what the server holds cannot complete it: the Agent is
    /// unknown, or a report went missing in between (a `sequence_num` other than the last plus
    /// one). The reply sets `ReportFullState`, the specification's recovery. That a report without
    /// `agent_description` is compressed is this crate's heuristic: the specification marks no
    /// report as compressed.
    pub report_full_state: bool,
    /// The Agent counts from lower again, which this crate's heuristic takes for a restart; the
    /// specification names no restart signal. A gap alone is not a restart, since an Agent that
    /// never counts shows one on every message.
    pub restarted: bool,
}

impl Sequence {
    /// Reads `report` against `last`, the `sequence_num` of the last report the server holds of
    /// the Agent, or `None` for an Agent it does not know.
    #[must_use]
    pub fn of(last: Option<u64>, report: &AgentToServer) -> Self {
        let compressed = report.agent_description.is_none();
        match last {
            None => Sequence {
                report_full_state: compressed,
                restarted: false,
            },
            Some(last) => Sequence {
                report_full_state: compressed && report.sequence_num != last.wrapping_add(1),
                restarted: report.sequence_num < last,
            },
        }
    }
}

/// Takes a reported `AvailableComponents` into `stored`. The specification lets an Agent omit the
/// map it was not asked for, so a hash without the map does not replace a full map of the same
/// hash, the routine report after the map was fetched. Anything else replaces it: a first
/// report, a changed hash, or a map.
pub fn merge_available_components(
    stored: &mut Option<AvailableComponents>,
    incoming: AvailableComponents,
) {
    let keep_stored_map = stored.as_ref().is_some_and(|stored| {
        incoming.components.is_empty()
            && !stored.components.is_empty()
            && stored.hash == incoming.hash
    });
    if !keep_stored_map {
        *stored = Some(incoming);
    }
}

/// Whether a reply asks for the full component map with `ReportAvailableComponents`. A hash
/// without the map is an offer to fetch, which this crate asks for once per hash, a heuristic of
/// its own: `asked` is the hash last asked for, and this sets it when it asks.
pub fn ask_for_components(
    components: Option<&AvailableComponents>,
    asked: &mut Option<Vec<u8>>,
) -> bool {
    match components {
        Some(components)
            if components.components.is_empty()
                && asked.as_deref() != Some(components.hash.as_slice()) =>
        {
            *asked = Some(components.hash.clone());
            true
        }
        _ => false,
    }
}

/// The reply that tells an Agent to retry later: `Unavailable`, with `retry_info` saying when.
/// It carries the `instance_uid` of the message it answers, the field a reply is routed by. A
/// `retry_after` past `u64::MAX` nanoseconds is sent as `u64::MAX`.
#[must_use]
pub fn unavailable(
    instance_uid: &[u8],
    capabilities: u64,
    message: &str,
    retry_after: Duration,
) -> ServerToAgent {
    ServerToAgent {
        instance_uid: instance_uid.to_vec(),
        capabilities,
        error_response: Some(ServerErrorResponse {
            r#type: ServerErrorResponseType::Unavailable as i32,
            error_message: message.to_string(),
            details: Some(server_error_response::Details::RetryInfo(RetryInfo {
                retry_after_nanoseconds: u64::try_from(retry_after.as_nanos()).unwrap_or(u64::MAX),
            })),
        }),
        ..Default::default()
    }
}

/// The reply to a message the server cannot make sense of: `BadRequest`, which the Agent does not
/// retry as it is.
#[must_use]
pub fn bad_request(instance_uid: &[u8], capabilities: u64, message: &str) -> ServerToAgent {
    ServerToAgent {
        instance_uid: instance_uid.to_vec(),
        capabilities,
        error_response: Some(ServerErrorResponse {
            r#type: ServerErrorResponseType::BadRequest as i32,
            error_message: message.to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{AgentDescription, ComponentDetails};

    fn report(sequence_num: u64, described: bool) -> AgentToServer {
        AgentToServer {
            sequence_num,
            agent_description: described.then(AgentDescription::default),
            ..Default::default()
        }
    }

    fn components(hash: &[u8], map: bool) -> AvailableComponents {
        let mut components = AvailableComponents {
            hash: hash.to_vec(),
            ..Default::default()
        };
        if map {
            components
                .components
                .insert("receiver".to_string(), ComponentDetails::default());
        }
        components
    }

    /// A compressed report after a gap in `sequence_num` asks for the full state; the next number
    /// does not, and a full report never does.
    /// Verifies: DEV-communication-libraries-count-senders, SEC-tls13-transports-bounded
    #[test]
    fn a_compressed_report_after_a_gap_asks_for_the_full_state() {
        assert!(Sequence::of(Some(4), &report(6, false)).report_full_state);
        assert!(!Sequence::of(Some(4), &report(5, false)).report_full_state);
        assert!(!Sequence::of(Some(4), &report(6, true)).report_full_state);
        // Any number but the next is a gap: a lower one and the same one too.
        assert!(Sequence::of(Some(9), &report(0, false)).report_full_state);
        assert!(Sequence::of(Some(9), &report(9, false)).report_full_state);
        // The count wraps: the number after the largest is zero.
        assert!(!Sequence::of(Some(u64::MAX), &report(0, false)).report_full_state);
    }

    /// An Agent the server does not know is asked for its full state when it describes itself
    /// with nothing, whatever its number.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn an_unknown_agent_reporting_compressed_is_asked_for_the_full_state() {
        assert_eq!(
            Sequence::of(None, &report(1, false)),
            Sequence {
                report_full_state: true,
                restarted: false
            }
        );
        assert_eq!(Sequence::of(None, &report(1, true)), Sequence::default());
    }

    /// A lower number is a restart; a gap upward and the same number are not.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn a_lower_number_is_a_restart() {
        assert!(Sequence::of(Some(9), &report(0, true)).restarted);
        assert!(!Sequence::of(Some(9), &report(12, false)).restarted);
        assert!(!Sequence::of(Some(9), &report(9, false)).restarted);
        assert!(!Sequence::of(None, &report(0, false)).restarted);
    }

    /// A hash without the map keeps a stored map of the same hash; a changed hash, a map (also
    /// one of the same hash), or a first report replaces what is stored.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn a_hash_alone_does_not_replace_the_map_of_its_hash() {
        let mut stored = None;
        merge_available_components(&mut stored, components(b"a", false));
        assert_eq!(stored, Some(components(b"a", false)));

        merge_available_components(&mut stored, components(b"a", true));
        assert_eq!(stored, Some(components(b"a", true)));

        merge_available_components(&mut stored, components(b"a", false));
        assert_eq!(
            stored,
            Some(components(b"a", true)),
            "the map of its hash stays"
        );

        let mut other = components(b"a", true);
        other
            .components
            .insert("exporter".to_string(), ComponentDetails::default());
        merge_available_components(&mut stored, other.clone());
        assert_eq!(
            stored,
            Some(other),
            "a map replaces the map of the same hash"
        );

        merge_available_components(&mut stored, components(b"b", false));
        assert_eq!(
            stored,
            Some(components(b"b", false)),
            "a new hash replaces it"
        );
    }

    /// A hash without the map is asked for once per hash; a map, or no components, is not.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn a_hash_without_the_map_is_asked_for_once_per_hash() {
        let mut asked = None;
        assert!(!ask_for_components(None, &mut asked));
        assert!(!ask_for_components(
            Some(&components(b"a", true)),
            &mut asked
        ));
        assert_eq!(asked, None);

        assert!(ask_for_components(
            Some(&components(b"a", false)),
            &mut asked
        ));
        assert_eq!(asked, Some(b"a".to_vec()));
        assert!(!ask_for_components(
            Some(&components(b"a", false)),
            &mut asked
        ));

        assert!(ask_for_components(
            Some(&components(b"b", false)),
            &mut asked
        ));
        assert_eq!(asked, Some(b"b".to_vec()));
    }

    /// `Unavailable` carries the `instance_uid`, the capabilities, the message and the wait it is
    /// given, and a wait past `u64::MAX` nanoseconds saturates rather than wraps.
    /// Verifies: DEV-communication-libraries-count-senders, SEC-tls13-transports-bounded
    #[test]
    fn unavailable_carries_its_fields_and_a_saturated_wait() {
        let reply = unavailable(&[7; 16], 0x3, "busy", Duration::from_secs(30));
        assert_eq!(reply.instance_uid, vec![7; 16]);
        assert_eq!(reply.capabilities, 0x3);
        let error = reply.error_response.expect("an error response");
        assert_eq!(error.r#type, ServerErrorResponseType::Unavailable as i32);
        assert_eq!(error.error_message, "busy");
        assert_eq!(
            error.details,
            Some(server_error_response::Details::RetryInfo(RetryInfo {
                retry_after_nanoseconds: 30_000_000_000
            }))
        );

        let saturated = unavailable(&[], 0, "busy", Duration::MAX)
            .error_response
            .and_then(|error| error.details);
        assert_eq!(
            saturated,
            Some(server_error_response::Details::RetryInfo(RetryInfo {
                retry_after_nanoseconds: u64::MAX
            }))
        );
    }

    /// `BadRequest` carries the `instance_uid`, the capabilities and the message, and no
    /// `retry_info`.
    /// Verifies: DEV-communication-libraries-count-senders
    #[test]
    fn bad_request_carries_its_fields_and_no_wait() {
        let reply = bad_request(&[], 0x3, "unreadable");
        assert!(reply.instance_uid.is_empty());
        assert_eq!(reply.capabilities, 0x3);
        let error = reply.error_response.expect("an error response");
        assert_eq!(error.r#type, ServerErrorResponseType::BadRequest as i32);
        assert_eq!(error.error_message, "unreadable");
        assert_eq!(error.details, None);
    }
}
