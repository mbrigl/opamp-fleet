# One clause says two libraries alone open a file, and its next bullets let two more do it

**Kind:** defect in an accepted ADR, for the next record that supersedes or restates it.

**Observed.**
[DEV-client-server-own-repositories §9](../adr/DEV-client-server-own-repositories.md) says that a
`hivevm-` library opens no file, and it names `hivevm-nofollow` and `hivevm-archive` as the
exceptions. Its next bullets let two more libraries open files:

- `hivevm-pki` loads the PKCS#11 module a program names, behind `pkcs11`.
- `hivevm-release` reads a git repository, behind `build`.

A reader who stops at the first bullet holds both features to be forbidden. The decision stands,
since the later bullets say what is meant. A restatement names all four in one list.
