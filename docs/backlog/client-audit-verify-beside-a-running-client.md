# `supervisor audit verify` beside a running Client may read half a line

**Kind:** doubt.

**Observed.** The command reads the files of the Client's audit record while a Client may append to
them, and takes no lock across processes. A read that meets the last line half written would report
a torn line in a record that is whole. `server audit-verify` had the same fault and now reads such a
record once more.

**Idea.** Read the record once more where its last line is not an entry, as `verify_in` in
`crates/fleet-server/src/stores/fs/audit.rs` does.
