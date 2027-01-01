//! What the Client tells about itself: its own telemetry ([`telemetry`]), its log on disk
//! ([`logging`]), its record of its security decisions ([`audit`]), and an operation's outcome on
//! the span that measures it ([`span`]).

pub mod audit;
pub mod audit_chain;
pub mod logging;
pub mod span;
pub mod telemetry;
