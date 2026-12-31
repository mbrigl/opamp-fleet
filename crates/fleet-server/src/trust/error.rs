//! A library's error as the Server prints it: its message, then each cause the library leaves to
//! `source()`, down to the first error that is no library's
//! (DEV-client-server-own-repositories §11).

use std::error::Error;

/// `error`'s message followed by the causes its libraries leave out of their messages.
pub fn with_causes(error: &(dyn Error + 'static)) -> String {
    fleet_core::error::with_causes(error, leaves_cause)
}

/// Whether `error` is a library's that leaves its cause to `source()`.
fn leaves_cause(error: &(dyn Error + 'static)) -> bool {
    fleet_core::error::pki_leaves_cause(error)
        || error.is::<hivevm_tls::PemError>()
        || error.is::<hivevm_transport::server::listen::ServerTlsError>()
        || error.is::<hivevm_nofollow::PrivateDirError>()
        || error
            .downcast_ref::<fleet_protocol::csr::ProofError>()
            .is_some_and(|e| match e {
                fleet_protocol::csr::ProofError::Request(pki) => {
                    fleet_core::error::pki_leaves_cause(pki)
                }
                _ => false,
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PEM that holds no key names the part and the PEM's own complaint.
    #[test]
    fn the_causes_of_the_tls_are_shown() {
        let error = hivevm_tls::private_key(b"not pem").expect_err("no key in it");
        assert_eq!(
            with_causes(&error),
            match error.source() {
                Some(cause) => format!("cannot parse a private key: {cause}"),
                None => error.to_string(),
            }
        );
    }
}
