# The PKCS#11 PIN is read as a secret but no ADR names it

**Kind:** record.

**Observed.** `crates/fleet-server/src/trust/pkcs11.rs` reads `[pkcs11] pin_file` through
`read_secret_file` into a `Zeroizing<String>`.
[SEC-client-secrets-kept-close](../adr/SEC-client-secrets-kept-close.md) lists the secrets both
ends hold and names the PostgreSQL password and the S3 key that function reads, but not the PIN.

**Idea.** The ADR names the PIN among the Server's secrets and `pkcs11.rs` in its *Applies to*.
