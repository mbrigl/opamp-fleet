# A packed 7z archive rarely fails to open in its own test

**Kind:** defect.

**Observed.** On 2026-12-05, one run of `scripts/check-all.sh` on the branch of the hybrid key
exchange failed in `package::tests::a_packed_7z_opens_with_the_archive_key_and_not_without_it`
(`crates/fleet-tools/src/package.rs`), in the test run with the `post-quantum` feature. The
artifact `pack` had just written did not open: `cannot read the archive: Other("Broken or
unsupported archive: no Header")`. 400 runs afterwards passed: 200 of the test alone, 100 of
`package::tests` with the feature and 100 without. The change on the branch does not touch
`package.rs`, `fleet_util::archive` or `sevenz-rust2`.

**Where.** `pack` with `Format::SevenZ` and an archive key, read back by `fleet_util::archive`,
both on `sevenz-rust2` 0.27 with `aes256`. The key's salt and IV are random, so one value in a few
hundred may write or read a header that does not open. That is a guess that nothing has checked.
