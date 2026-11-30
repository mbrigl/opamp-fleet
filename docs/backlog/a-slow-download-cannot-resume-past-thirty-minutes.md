# A slow download cannot resume past thirty minutes

**Kind:** defect.

**Observed.** The 30-minute bound of
[PKG-signed-packages-and-delivery §47](../adr/PKG-signed-packages-and-delivery.md) runs from the
first request of a download. A resume counts against it
([PKG-download-resumes-within-its-attempt §1](../adr/PKG-download-resumes-within-its-attempt.md)).
So the time spent receiving the body counts too.

- `crates/fleet-agent/src/packages.rs` sets the deadline once per attempt, in `Waits::new`.
- `resume_wait` in the same file refuses a wait that would end past that deadline.
- The Gateway's fetch into its cache does the same, in `crates/fleet-agent/src/gateway/cache.rs`.

Say an artifact takes more than 30 minutes over a slow link, and the link breaks after that. The
first resume is then refused with "broke off for longer than this Client waits". The bytes held
are deleted, and the next attempt starts from the first byte. This defeats the download-resume
record on exactly the slow links it was written for.

The behaviour follows the letter of that clause, which counts "the requests as well as the
waits". The human chose to keep the clause on the branch `feat/client-bounds` and to follow up
later.

**Idea.** Count only the waits and the requests that ask, not the body time, against the bound.
That needs a successor of
[PKG-signed-packages-and-delivery](../adr/PKG-signed-packages-and-delivery.md) or of
[PKG-download-resumes-within-its-attempt](../adr/PKG-download-resumes-within-its-attempt.md).
A test would drive a short bound and a slow body.
