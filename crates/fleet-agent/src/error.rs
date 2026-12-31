//! A library's error as the Client prints it: its message, then each cause the library leaves to
//! `source()`, down to the first error that is no library's
//! (DEV-client-server-own-repositories §11).

use std::error::Error;

use fleet_protocol::package::pair::DecodeError;
use fleet_protocol::package::KeyError;

use hivevm_opamp_connect::client::connection::ConnectionError;
use hivevm_transport::client::ws::Connect;

/// `error`'s message followed by the causes its libraries leave out of their messages.
pub fn with_causes(error: &(dyn Error + 'static)) -> String {
    fleet_core::error::with_causes(error, leaves_cause)
}

/// Whether `error` is a library's that leaves its cause to `source()`: all but the variants that
/// are a dependency's error itself, which print it as their own.
fn leaves_cause(error: &(dyn Error + 'static)) -> bool {
    fleet_core::error::pki_leaves_cause(error)
        || error.is::<hivevm_tls::PemError>()
        || error.is::<hivevm_tls::client::ClientTlsError>()
        || error.is::<hivevm_transport::server::listen::ServerTlsError>()
        || error.is::<hivevm_transport::client::https::HttpsError>()
        || error.is::<hivevm_transport::response::ReadError>()
        || error.is::<hivevm_nofollow::PrivateDirError>()
        || error.is::<hivevm_archive::ArchiveError>()
        || error.is::<ConnectionError>()
        || error
            .downcast_ref::<KeyError>()
            .is_some_and(key_leaves_cause)
        || error
            .downcast_ref::<DecodeError>()
            .is_some_and(|e| match e {
                DecodeError::Form(key) => key_leaves_cause(key),
                DecodeError::Pki(pki) => fleet_core::error::pki_leaves_cause(pki),
            })
        || error
            .downcast_ref::<Connect>()
            .is_some_and(|e| !matches!(e, Connect::Refused(_)))
}

/// Whether a key's text leaves its cause: the hex error it is not.
fn key_leaves_cause(error: &KeyError) -> bool {
    matches!(error, KeyError::Hex(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cause two libraries deep is shown, and the dependency's error ends the line.
    #[test]
    fn the_causes_of_the_tls_are_shown() {
        let tls = hivevm_tls::client::ClientTls {
            ca_pem: Some(b"not pem".to_vec()),
            identity: None,
            exempt: false,
        };
        let error = tls.rustls_config().expect_err("no CA in it");
        let pem = error.source().expect("the PEM's error");
        assert_eq!(
            with_causes(&error),
            match pem.source() {
                Some(cause) => format!("the CA: {pem}: {cause}"),
                None => format!("the CA: {pem}"),
            }
        );
    }
}
