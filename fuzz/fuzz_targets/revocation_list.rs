//! The revoked certificates a Gateway fetches from its Server (CLT-modes-and-gateway-bounds,
//! SEC-admission-bootstrap-ca-optional): a JSON body the Gateway refuses its downstream peers by.
//! Verifies: Q-2
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = fleet_agent::gateway::revocations::parse_list(data);
});
