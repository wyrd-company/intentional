---
title: Release verification
order: 7
product: intentional
relationships:
  implements: intent-driven-polyglot-release
---

## Verify a release

`verify` checks one established Release from any of its annotated identity
tags. It reads Git history only, so it needs no network and no
hosting-platform credentials:

```bash
intentional verify sample-library@1.2.3
intentional verify sample-library@1.2.3 --json
```

It checks four things:

- The tag is annotated, carries a valid tag record, and is tagged by
  `Intentional <intentional@wyrd.company>` at the time of the commit it tags.
- The Release Plan recomputed at the commit the release was planned from has
  the plan digest the tag record carries.
- The release commit holds the files that applying that plan writes, and none
  of the intents it consumes.
- Every tag the plan names exists at the release commit, carries a tag record
  for the same plan digest, and has the same fixed tagger.

`verify` exits `0` when every check passes and `1` otherwise. Each failure is a
diagnostic with a stable code, such as `tag-not-annotated`,
`plan-digest-mismatch`, `materialized-tree-mismatch`, or
`identity-tag-missing`. A tag that another Intentional version produced can
recompute to a different digest under this version. That difference is the
advisory `producing-version-differs` and does not fail verification. Tags
that Intentional wrote before 0.1.6 have no tagger and fail with
`tagger-mismatch`.

### Verify a baseline

`verify` takes a baseline tag the same way:

```bash
intentional verify sample-library@1.2.3
```

For a baseline it checks four things:

- The tag is annotated, carries a valid baseline tag record, and has the fixed
  tagger.
- The baseline set recomputed at the commit the tag marks, from the
  configuration and the tags in its history, has the baseline digest the tag
  record carries. The digest is computed under the generator version the tag
  record names.
- Every tag that `tag --baseline` creates for that set exists at that commit,
  carries a baseline tag record for the same digest, and has the same fixed
  tagger.
- Each Release Unit whose primary tag the baseline created has every
  version-bearing projection at that commit at its baseline version, as
  `tag --baseline` requires.

`verify` accepts what `tag --baseline` leaves out of the set and in place:

- A stream already established by a tag record is outside the set. The tag
  record must have the fixed tagger and agree with the tag it occupies, and
  either sit on an earlier commit or be a tag of a Release that `verify`
  reconstructs at the baseline commit itself.
- A tag without a tag record, lightweight or annotated, is pre-Intentional
  history: it supplies its version and is not checked as a baseline tag.

Any other tag of a stream keeps the stream in the set, so its tags are checked
as baseline tags and fail with `identity-tag-mismatch` or
`identity-tag-missing`. A tag that only later history holds counts as missing.
A recomputed baseline digest that differs fails with
`baseline-digest-mismatch`, or is the advisory `producing-version-differs`
when the tag record names another Intentional version. A baseline whose only
source for a version is a deleted tag cannot be recomputed and fails with
`reconstruction-failed`.

`verify` reads Git history only. Commit the configuration and every
version-bearing projection before `tag --baseline`: a baseline created from
uncommitted configuration fails with `reconstruction-failed`, and one created
from an uncommitted projection version fails with
`baseline-projection-mismatch`.
