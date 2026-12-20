# `supervisor audit verify` beside a running Client may report a break that is none

**Kind:** doubt.

**Observed.** The command reads the files of the Client's audit record while a Client may append to
them and drop old ones, and takes no lock across processes. A read that meets the last line half
written would report a torn line in a record that is whole. A listed file the Client drops before it
is read ends the command with "not found". `server audit-verify` had the same fault and now reads a
record that breaks once more.

**Idea.** Read the record once more where the first read breaks or misses a listed file, as
`verify_in` in `crates/fleet-server/src/stores/fs/audit.rs` does for a break.
