# hivevm-nofollow

File operations that never follow a link at the names they touch, for a privileged program that
writes into directories another account can write. A plain `fs::write` there follows a symbolic
link, a junction or a Windows symbolic link that account put at the name, and the privileged write
lands wherever the link points. It names no product and reads no configuration format.

- `HeldDir` — a directory opened without following a link at its own name and held while it is
  used. A file in it is read, written, renamed and removed by its name. A file is written whole to
  a new temporary name and renamed over the name, so a link at the name is replaced, never
  followed.
- `read` and `read_opened` — a regular file read within a bound the caller names, into a buffer
  sized before it reads and wiped when it is dropped.
- `read_privileged` — a file at a path a privileged step did not choose itself, resolved one
  component at a time against the directories the other account owns.
- `create_private_dir` — a directory and its missing parents, each created so that only its owner
  may enter, and an existing one narrowed only where the caller asks (`Existing`).
- `password` — the password a password file holds: its first line without its line ending or a
  leading UTF-8 byte order mark, read within 4 KiB through the reader the caller hands in, into a
  buffer wiped when it is dropped. A file it cannot take is a `PasswordError`, naming the option
  that named the file.
- `at` — on Unix, the `*at` system calls (`openat`, `mkdirat`, `renameat`, `unlinkat`, `fstatat`)
  wrapped once, for a caller that walks by directory handle itself.

On Unix every name is opened relative to a held descriptor with `O_NOFOLLOW`. On Windows a
directory is opened as what it is, a reparse point is refused, and the handle is held without
`FILE_SHARE_DELETE`, so the directory cannot be renamed or replaced while it is held.

## Versions

The crate carries the version of the application it is developed in, below 1.0.

## Licence

Apache-2.0.
