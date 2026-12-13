//! The ML-DSA-65 set of `opamp-fleetctl pki` (SEC-agent-plane-ml-dsa-chains §4, §16 to §18): the
//! ML-DSA server CA, the ML-DSA client CA and the ML-DSA server certificate, built with
//! `hivevm_pki::ml_dsa` on its subject and name types and written as its PEM, in the shapes the
//! classical ones have (OPS-operator-program-fleetctl §9, §10, §13 and §18). The module stands in
//! every build; in a build without ML-DSA-65, `hivevm-pki` makes no key, and `run` refuses every
//! ML-DSA option before it reaches here (DEV-post-quantum-in-tls-pki §4, §5).

use std::path::Path;
use std::time::SystemTime;

use fleet_core::naming;
use hivevm_pki::issue::{Role, CLOCK_SKEW};
use hivevm_pki::key::Key;
use hivevm_pki::ml_dsa::{certificate_pem, AltName, Authority, Leaf, MlDsaKey, Subject};
use rcgen::SanType;
use time::OffsetDateTime;
use zeroize::Zeroizing;

use super::{life, Made, Organization};

/// An ML-DSA CA ready to sign: what signs, when it ends, and what its subject names.
pub(super) struct MlDsaAuthority {
    authority: Authority,
    pub(super) end: OffsetDateTime,
    pub(super) common_name: String,
    organization: Organization,
}

/// A self-signed ML-DSA-65 CA named O, OU and CN (OPS-operator-program-fleetctl §9 and §18):
/// its certificate and key as PEM, the key wiped on drop, and the authority that signs with it.
pub(super) fn authority(
    common_name: &str,
    organization: &Organization,
    days: u32,
) -> Result<(String, Zeroizing<String>, MlDsaAuthority), String> {
    let key = MlDsaKey::generate().map_err(|e| crate::error::with_causes(&e))?;
    let key_pem = key
        .to_pkcs8_pem()
        .map_err(|e| crate::error::with_causes(&e))?;
    let (_, not_after, _) = life(days, None)?;
    let authority = Authority::self_signed(
        key,
        &name(organization, common_name),
        SystemTime::from(not_after),
    )
    .map_err(|e| {
        format!(
            "cannot make the {common_name}: {}",
            crate::error::with_causes(&e)
        )
    })?;
    let cert_pem =
        certificate_pem(authority.certificate()).map_err(|e| crate::error::with_causes(&e))?;
    // The end as the certificate carries it, to the second.
    let end =
        fleet_core::ending::read::Ending::read(Path::new(common_name), authority.certificate())?
            .not_after;
    Ok((
        cert_pem,
        key_pem,
        MlDsaAuthority {
            authority,
            end,
            common_name: common_name.to_string(),
            organization: organization.clone(),
        },
    ))
}

/// Loads `<stem>.pem`, its first certificate, and `<stem>-key.pem`, an ML-DSA-65 key, from `dir`
/// as an authority.
pub(super) fn load_authority(dir: &Path, stem: &str) -> Result<MlDsaAuthority, String> {
    let cert_file = dir.join(format!("{stem}.pem"));
    let key_file = dir.join(format!("{stem}-key.pem"));
    let cert_pem = std::fs::read(&cert_file)
        .map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let der = hivevm_tls::first_certificate(&cert_pem)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("cannot read {}: {e}", cert_file.display()))?;
    let key_pem = Zeroizing::new(
        std::fs::read_to_string(&key_file)
            .map_err(|e| format!("cannot read {}: {e}", key_file.display()))?,
    );
    let key = match Key::from_pem(&key_pem)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("{}: {e}", key_file.display()))?
    {
        Key::MlDsa65(key) => key,
        Key::Classical(_) => {
            return Err(format!("{} holds no ML-DSA-65 key", key_file.display()));
        }
    };
    let authority = Authority::new(der.as_ref(), key)
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("{} and {}: {e}", cert_file.display(), key_file.display()))?;
    let end = fleet_core::ending::read::Ending::read(&cert_file, der.as_ref())?.not_after;
    let (common_name, organization) = super::subject_of(&cert_file, der.as_ref())?;
    Ok(MlDsaAuthority {
        authority,
        end,
        common_name,
        organization,
    })
}

/// An ML-DSA-65 server certificate of `ca` (OPS-operator-program-fleetctl §10, §13; SEC-agent-plane-ml-dsa-chains
/// §17): every name and both loopback addresses in its SAN, its role in its subject, the CA's O
/// and OU unless `organization` replaces either, and a life that never reaches past the CA's end.
pub(super) fn server_certificate(
    ca: &MlDsaAuthority,
    names: &[SanType],
    organization: &Organization,
    days: u32,
) -> Result<Made, String> {
    let key = MlDsaKey::generate().map_err(|e| crate::error::with_causes(&e))?;
    let (_, not_after, cut) = life(days, Some(ca.end))?;
    let names = super::with_loopback(names)
        .iter()
        .map(general_name)
        .collect::<Result<Vec<_>, _>>()?;
    let der = ca
        .authority
        .issue(Leaf {
            role: Role::Server,
            subject: name(
                &organization.or(&ca.organization),
                &naming::leaf_common_name(&ca.common_name),
            ),
            names,
            key: key.spki().map_err(|e| crate::error::with_causes(&e))?,
            skew: std::time::Duration::from_secs(CLOCK_SKEW.whole_seconds().unsigned_abs()),
            not_after: SystemTime::from(not_after),
        })
        .map_err(|e| crate::error::with_causes(&e))
        .map_err(|e| format!("cannot sign with the {}: {e}", ca.common_name))?;
    let serial = fleet_core::ending::read::Ending::read(Path::new(&ca.common_name), &der)?.serial;
    Ok(Made {
        cert_pem: certificate_pem(&der).map_err(|e| crate::error::with_causes(&e))?,
        key_pem: key
            .to_pkcs8_pem()
            .map_err(|e| crate::error::with_causes(&e))?,
        serial,
        cut,
    })
}

/// A subject alternative name as `hivevm-pki` takes it.
fn general_name(san: &SanType) -> Result<AltName, String> {
    match san {
        SanType::DnsName(dns) => {
            let name = AltName::Dns(dns.as_str().to_string());
            name.encodable().map_err(|e| {
                format!(
                    "--name {:?}: {}",
                    dns.as_str(),
                    crate::error::with_causes(&e)
                )
            })?;
            Ok(name)
        }
        SanType::IpAddress(ip) => Ok(AltName::Ip(*ip)),
        other => Err(format!("no server certificate names {other:?}")),
    }
}

/// A subject of O, OU and CN in that order, as `UTF8String`s (OPS-operator-program-fleetctl §18).
fn name(organization: &Organization, common_name: &str) -> Subject {
    let mut subject = Subject::new();
    for (oid, value) in [
        ("2.5.4.10", organization.organization.as_deref()),
        ("2.5.4.11", organization.organizational_unit.as_deref()),
        ("2.5.4.3", Some(common_name)),
    ] {
        if let Some(value) = value {
            subject.push_utf8(oid, value);
        }
    }
    subject
}
