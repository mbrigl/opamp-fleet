# `server audit-verify` beside a running Server may read half a line

**Kind:** doubt.

**Observed.** The command reads the files of `audit/` while a Server may append to them, and takes
no lock. A read that meets a line half written would report a broken chain that is whole. The design
revision of 2026-12-20 saw such reads in a separate program on the same filesystem, 31 in 714,807,
and none in 18,113 runs of the command's own code beside a writer.

**Idea.** Where the last line of the newest file is not whole, the command reads it once more before
it reports it, or the manual says to run it again.
