# The PEM block test carries the secrets marker but pins no type

**Kind:** defect.

**Observed.** `a_pem_block_frames_its_der_in_lines_of_64` in `crates/hivevm-pki/src/pkcs12.rs`
carries `Verifies: SEC-client-secrets-kept-close`. It checks the 64-column framing alone, not that
`pem_block` returns a `Zeroizing<String>`, so it decides no clause of that ADR.

**Idea.** The test binds the result to `Zeroizing<String>`, as the other tests of the ADR do, and
the ADR's Enforcement names it.
