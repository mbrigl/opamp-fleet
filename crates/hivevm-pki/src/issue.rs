//! What every certificate an issuer makes gets, whichever program signs it: a random serial, a
//! life that starts a little before it is signed, the shape of a leaf by its role, and the
//! authority that signs it with a CA's certificate and key. The program reads the key and hands
//! it over.

// DEV-libraries-packaged-before-published §5, OPS-operator-program-fleetctl §5.

use rcgen::{
    CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyUsagePurpose, SerialNumber,
    SigningKey,
};

use crate::Error;

/// How far an issued certificate's life starts before the moment it is signed, so a peer whose
/// clock runs a little behind the signer's does not hold a certificate that is not yet valid.
pub const CLOCK_SKEW: time::Duration = time::Duration::minutes(5);

/// 16 bytes from the system's secure random source, the top bit cleared so the serial is a
/// positive integer (RFC 5280 4.1.2.2).
///
/// # Errors
/// Returns an error when the system has no secure random source.
pub fn random_serial() -> Result<SerialNumber, Error> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::NoRandomForSerial)?;
    bytes[0] &= 0x7f;
    Ok(SerialNumber::from_slice(&bytes))
}

/// What a leaf certificate is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A client authenticating to a server: `clientAuth`.
    Client,
    /// A server's listener: `serverAuth`.
    Server,
}

/// Makes `params` a leaf of `role`: it sets `CA:FALSE`, `digitalSignature` alone, the extended
/// key usage of its role alone, and a random serial of its own, which it returns, whatever these
/// held before. Its names, its life and any other extension are the caller's.
///
/// # Errors
/// Returns an error when the system has no secure random source.
pub fn leaf(params: &mut CertificateParams, role: Role) -> Result<SerialNumber, Error> {
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![match role {
        Role::Client => ExtendedKeyUsagePurpose::ClientAuth,
        Role::Server => ExtendedKeyUsagePurpose::ServerAuth,
    }];
    let serial = random_serial()?;
    params.serial_number = Some(serial.clone());
    Ok(serial)
}

/// The authority that signs with `key` under the CA certificate `cert_der`: a key the program
/// read from a file and handed over as [`rcgen::KeyPair`], or one that signs elsewhere, such as
/// on a token. Whether the key belongs to the certificate is not checked here.
///
/// # Errors
/// Returns [`Error::NotACa`] when the certificate cannot serve as a CA.
pub fn authority<K: SigningKey>(cert_der: &[u8], key: K) -> Result<Issuer<'static, K>, Error> {
    Issuer::from_ca_cert_der(&cert_der.to_vec().into(), key).map_err(Error::NotACa)
}

#[cfg(test)]
mod tests {
    use rcgen::KeyPair;

    use super::*;

    /// A CA's certificate and key.
    fn ca() -> (Vec<u8>, KeyPair) {
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let cert = params.self_signed(&key).expect("self-sign");
        (cert.der().to_vec(), key)
    }

    /// The authority a CA's certificate and key make signs a leaf that verifies under that CA; a
    /// certificate that cannot serve as a CA is refused. The programs read the key file and name
    /// it when it is refused; the name stays, as OPS-operator-program-fleetctl cites it.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn an_authority_signs_what_its_certificate_verifies_and_a_key_file_is_named_when_refused() {
        use x509_parser::prelude::{FromDer as _, X509Certificate};
        let (cert_der, key) = ca();
        let issuer = authority(&cert_der, key).expect("authority");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        leaf(&mut params, Role::Client).expect("leaf");
        let signed = params
            .signed_by(&KeyPair::generate().expect("key"), &issuer)
            .expect("sign");
        let (_, ca) = X509Certificate::from_der(&cert_der).expect("ca");
        let (_, issued) = X509Certificate::from_der(signed.der()).expect("leaf");
        issued
            .verify_signature(Some(ca.public_key()))
            .expect("signed by the CA's key");

        let key = KeyPair::generate().expect("key");
        let error = authority(b"not a certificate", key).expect_err("no CA");
        assert!(matches!(error, Error::NotACa(_)), "{error}");
    }

    /// A leaf is what its role says and nothing more, whatever the parameters asked for.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_leaf_is_its_role_alone() {
        for (role, purpose) in [
            (Role::Client, ExtendedKeyUsagePurpose::ClientAuth),
            (Role::Server, ExtendedKeyUsagePurpose::ServerAuth),
        ] {
            let mut params = CertificateParams::default();
            params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::Any];
            let serial = leaf(&mut params, role).expect("leaf");
            assert!(matches!(params.is_ca, IsCa::ExplicitNoCa));
            assert_eq!(params.key_usages, [KeyUsagePurpose::DigitalSignature]);
            assert_eq!(params.extended_key_usages, [purpose]);
            assert_eq!(params.serial_number, Some(serial));
        }
    }

    /// A serial is 16 bytes, positive, and not the one before.
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_serial_is_sixteen_random_positive_bytes() {
        let first = random_serial().expect("serial").to_bytes();
        let second = random_serial().expect("serial").to_bytes();
        assert_eq!(first.len(), 16);
        assert!(first[0] < 0x80, "positive");
        assert_ne!(first, second);
    }
}
