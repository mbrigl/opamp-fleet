//! How a plane is served: the listeners' TLS, their sockets, and the answers both planes share
//! (SRV-groups-ranked-stores-behind-ports §1).

pub mod answers;
pub mod listen;
pub mod sections;
pub mod tls;
