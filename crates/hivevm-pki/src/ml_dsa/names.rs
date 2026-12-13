//! The subject and the subject alternative names of an ML-DSA-65 certificate or request, as
//! `hivevm-pki`'s own types: a caller names them in every build, and only a build with
//! `post-quantum` encodes them, with `x509-cert`.

// DEV-post-quantum-in-tls-pki §4.

use std::net::IpAddr;

/// A subject: its attributes in their order, each in a relative distinguished name of its own,
/// as `rcgen` writes a classical one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subject {
    attributes: Vec<Attribute>,
}

/// One attribute of a [`Subject`]: its dotted identifier, its value, and whether the value is a
/// `PrintableString` rather than a `UTF8String`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attribute {
    pub(crate) oid: String,
    pub(crate) value: String,
    pub(crate) printable: bool,
}

impl Subject {
    /// A subject without attributes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `value` as a `UTF8String` under the attribute type `oid`, in dotted form.
    pub fn push_utf8(&mut self, oid: &str, value: &str) {
        self.attributes.push(Attribute {
            oid: oid.to_string(),
            value: value.to_string(),
            printable: false,
        });
    }

    /// Appends `value` as a `PrintableString` under the attribute type `oid`, in dotted form.
    ///
    /// # Errors
    /// Returns an error when `value` holds a character a `PrintableString` cannot: one outside
    /// the letters, the digits, the space and `'()+,-./:=?` of X.680.
    pub fn push_printable(&mut self, oid: &str, value: &str) -> Result<(), crate::Error> {
        let printable = |c: char| c.is_ascii_alphanumeric() || " '()+,-./:=?".contains(c);
        if !value.chars().all(printable) {
            return Err(crate::Error::NotPrintable(value.to_string()));
        }
        self.attributes.push(Attribute {
            oid: oid.to_string(),
            value: value.to_string(),
            printable: true,
        });
        Ok(())
    }

    /// The attributes, in their order.
    #[cfg_attr(not(feature = "post-quantum"), allow(dead_code))]
    pub(crate) fn attributes(&self) -> &[Attribute] {
        &self.attributes
    }
}

/// A subject alternative name: a DNS name, a URI or an IP address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AltName {
    /// A DNS name, an `IA5String`.
    Dns(String),
    /// A URI, an `IA5String`.
    Uri(String),
    /// An IP address, its four or sixteen octets.
    Ip(IpAddr),
}

/// What a DNS name or a URI outside the `IA5String` set is refused with, the text `x509-cert`
/// gives it.
const NOT_IA5: &str = "malformed ASN.1 DER value for IA5String";

impl AltName {
    /// Whether the name can be encoded: a DNS name and a URI hold ASCII alone, as an `IA5String`
    /// does. It needs no ML-DSA-65 and answers in every build.
    ///
    /// # Errors
    /// Returns the text `x509-cert` refuses such a string with.
    pub fn encodable(&self) -> Result<(), crate::Error> {
        match self {
            AltName::Dns(text) | AltName::Uri(text) if !text.is_ascii() => {
                Err(crate::Error::Name(NOT_IA5.to_string()))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `PrintableString` takes letters, digits, the space and `'()+,-./:=?`, and nothing else;
    /// a refused value leaves the subject as it was.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[test]
    fn a_printable_string_takes_its_set_alone() {
        let mut subject = Subject::new();
        subject
            .push_printable("2.5.4.6", "AT (x)+,-./:=?'")
            .expect("printable");
        for refused in ["Ö", "a@b", "a_b", "a*b", "tab\t"] {
            assert_eq!(
                subject
                    .push_printable("2.5.4.6", refused)
                    .map_err(|e| e.to_string()),
                Err(format!("{refused:?} is no PrintableString"))
            );
        }
        subject.push_utf8("2.5.4.3", "Oberösterreich");
        assert_eq!(subject.attributes().len(), 2);
        assert!(subject.attributes()[0].printable && !subject.attributes()[1].printable);
    }

    /// A DNS name or a URI with a character outside ASCII cannot be encoded; an IP address
    /// always can.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[test]
    fn a_dns_name_or_uri_is_ascii_alone() {
        assert_eq!(
            AltName::Uri("urn:x:ö".to_string())
                .encodable()
                .map_err(|e| e.to_string()),
            Err(NOT_IA5.to_string())
        );
        assert_eq!(
            AltName::Dns("bü.example".to_string())
                .encodable()
                .map_err(|e| e.to_string()),
            Err(NOT_IA5.to_string())
        );
        assert!(AltName::Dns("gw.example.com".to_string())
            .encodable()
            .is_ok());
        assert!(AltName::Ip(IpAddr::from([127, 0, 0, 1]))
            .encodable()
            .is_ok());
    }
}
