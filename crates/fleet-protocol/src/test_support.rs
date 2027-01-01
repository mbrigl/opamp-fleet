//! What the tests of several modules read the fixed examples with
//! (DEV-libraries-packaged-before-published §16): a certificate's DER, and the proof a request
//! carries.

/// The DER of the one certificate in the PEM `pem`: the base64 between its armour lines, decoded
/// here, so no PEM reader but `hivevm-pki`'s reads a request in this crate.
pub(crate) fn der_of(pem: &str) -> Vec<u8> {
    use base64::Engine as _;
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(body)
        .expect("one PEM block")
}

/// The proof of the fixed request `pem`, decoded: the certificate it rests on and the
/// signature over the new key, which this checks against `statement`.
pub(crate) fn the_proof_of(
    pem: &str,
    kind: crate::csr::Proof,
    statement: fn(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    use base64::Engine as _;
    use sha2::Digest as _;
    use x509_parser::prelude::FromDer as _;
    let request = hivevm_pki::csr::der(pem.as_bytes()).expect("one request");
    let encoded = crate::csr::proof(&request, kind)
        .expect("reads")
        .expect("a proof");
    let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded)
        .expect("base64url");
    let (certificate, signature) = crate::renewal::decode(&content).expect("decodes");
    let (_, csr) = x509_parser::certification_request::X509CertificationRequest::from_der(&request)
        .expect("parses");
    let new_key = sha2::Sha256::digest(csr.certification_request_info.subject_pki.raw);
    let parsed = hivevm_pki::read::certificate(certificate).expect("a certificate");
    hivevm_pki::read::verify(parsed.public_key(), &statement(&new_key), signature)
        .expect("the proof's signature verifies");
    certificate.to_vec()
}
