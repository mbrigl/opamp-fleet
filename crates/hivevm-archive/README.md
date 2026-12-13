# hivevm-archive

The unpackers of a program's archive, for a program that installs what someone else packed: a
`.tar.gz`, a `.7z`, encrypted with a key or not, and a `.zip`. An archive is told apart by its
leading bytes, not by its name. It names no product and reads no configuration format.

- `detect` — whether a file is a `.tar.gz`, a `.7z`, a `.zip`, or none of them and so the program
  itself.
- `extract` — the one member a name matches by its trailing path components, written to a file the
  caller opened. The archive chooses no destination, and a member it holds twice is refused.
- `extract_tree` — the whole tree under the directory the program was found in, every member's
  path checked before a byte is written. A path that climbs out, an absolute path and a link
  refuse the whole archive. A `.tar.gz` may keep the absolute links the caller names by their exact
  path and target (`tree::KeptLink`), and nothing beneath them.
- `unix_mode_attributes` — the 7-Zip convention by which a `.7z` carries a Unix mode.

What is written is bounded: 2 GiB across a tree, and 10,000 members. A `.tar.gz` is also read no
further than that bound and the records its headers need, so a decompression bomb fails rather
than fills a disk. An encrypted `.zip` member is refused: encryption is the `.7z`'s.

The feature `pack`, off by default, adds `pack::tar_gz` and `pack::seven_z`, which write one
program as an archive these unpackers open: a `.tar.gz` whose bytes depend on the program alone,
and a `.7z` that marks the program executable and is encrypted with AES-256 where a key is given.

Every failure is an `ArchiveError` or a `PackError`, which a program matches to word it its own
way. A failure of the file system or of a reader is carried as the error's `source()`, and the
message leaves it out, so a program that prints the chain of errors names it once.

## Versions

The crate carries the version of the application it is developed in, below 1.0.

## Licence

Apache-2.0.
