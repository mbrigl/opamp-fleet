//! The system's secure randomness and a constant-time comparison: the adapter behind
//! [`TokenSecrets`](crate::trust::enrolment_token::TokenSecrets), on `ring` and `constant_time_eq`
//! (SEC-enrolment-bootstrap-or-token §10, §12).

use crate::trust::enrolment_token::TokenSecrets;

/// The host's secure randomness, and a comparison whose time does not depend on the bytes.
pub struct SystemSecrets;

impl TokenSecrets for SystemSecrets {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), String> {
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), bytes)
            .map_err(|_| "no secure random bytes".to_string())
    }

    fn equal(&self, a: &[u8], b: &[u8]) -> bool {
        constant_time_eq::constant_time_eq(a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two fills differ, and the comparison tells equal bytes from bytes that differ, in length
    /// too.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn fills_differ_and_the_comparison_tells_equal_from_unequal() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        SystemSecrets.fill(&mut a).expect("fill");
        SystemSecrets.fill(&mut b).expect("fill");
        assert_ne!(a, b);
        assert!(SystemSecrets.equal(&a, &a));
        assert!(!SystemSecrets.equal(&a, &b));
        assert!(!SystemSecrets.equal(&a, &a[..31]));
    }
}
