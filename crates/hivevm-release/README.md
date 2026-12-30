# hivevm-release

What names a build of a program: its version and the platform it runs on. Text in, text out: it
reads no configuration format, and opens no file but behind its feature `build`.

- `version` — a version string taken apart into its `MAJOR.MINOR.PATCH` base, its pre-release and
  its build metadata (`parse`), held to Semantic Versioning 2.0.0 (`is_semver`), ordered by it with
  the build metadata ignored (`precedence`), and named by its identity, the base with the
  pre-release (`identity`, `same_release`). `written_as_semver` writes another project's number,
  such as `1.19` or `24.04.1`, as Semantic Versioning in its own order.
- `platform` — the spellings of an operating system and an architecture that mean one token of
  the OpenTelemetry semantic conventions' `os.type` and `host.arch` (`canonical_os`,
  `canonical_arch`), and the token itself, folded and held to a shape that can stand in a file
  name (`os_token`, `arch_token`). A token the table does not know passes unchanged.
- `build` — behind the feature `build`, what a program's build script stamps its version with
  (`stamp`): the number it is handed, a `-dev` pre-release unless HEAD carries the matching
  `version/*` tag, and the commit, read from the git repository without a `git` binary. Only a
  `[build-dependencies]` table turns it on.

A version's pre-release and build metadata are dot-separated, non-empty identifiers of
`[0-9A-Za-z-]`, so a parsed version never names a path outside the directory it is joined to.

A refused token is a `TokenError`, which a program matches to word in its own way.

## Versions

The crate carries the version of the application it is developed in, below 1.0.

## Licence

Apache-2.0.
