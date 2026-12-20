//! The Operator plane: the REST API and the bundled UI, the plane's credential check, and its use
//! cases, [`operator_cases::OperatorCases`] (SRV-groups-ranked-stores-behind-ports §1 and §4).

pub mod api;
pub mod credentials;
pub mod operator_cases;
pub mod sections;
