# A structural test is to move to hivevm-pki, and no step of the split moves it

**Kind:** gap in an ADR, for the next record that supersedes or restates it.

**Observed.** The *Enforcement* of
[DEV-client-server-own-repositories](../adr/DEV-client-server-own-repositories.md), and of the
proposed DEV-libraries-packaged-before-published that restates it, says that
`crates/fleet-protocol/tests/pkcs11_written_once.rs` "moves to `hivevm-pki`". No step of clause 17
moves it. The test reads the sources of the Server's token adapter and the operator program's, so
in `hivevm-pki` it would read files of this project, which clause 9 forbids a `hivevm-` library to
name. Step 5 or step 9 has to say where the test goes.
