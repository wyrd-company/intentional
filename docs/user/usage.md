---
title: Usage
order: 4
product: intentional
relationships:
  implements: intent-driven-polyglot-release
---

A release has three Intentional-owned moves: declare change intent, project the
accepted plan into the working tree, and create annotated tag records. The
surrounding harness owns review, commits, pushes, publication, and forge
operations.

Every command accepts `-C` / `--directory` to point at a workspace other than
the current directory, and every mutating command accepts `--dry-run` to print
its operations without touching the filesystem or Git.

## Load the agent workflow

`skill` prints the complete agent-facing workflow guide embedded in the
installed Intentional version:

```bash
intentional skill
```

The output is a valid `SKILL.md` and can be installed directly into an agent's
skill directory. Keeping the guide in the binary makes its command and safety
guidance travel with the CLI version it describes.

## Initialize before declaring changes

For a repository without `.intentional/config.yml`, follow the
[initialization guide](https://wyrd.foo/docs/intentional/initialization). It covers
candidate resolutions, already released repositories, Go modules, baseline
versions, and Changesets adoption. Once configuration and version authority are
established, use the release workflow below.

## Write the Release Model

Release process templates read `.intentional/release-model.json` for the workspace
inventory, projections, native identities, discovery sources, tag templates,
dependencies, release groups, and release-record policy:

```bash
intentional model
intentional model --dry-run
intentional model --stdout
intentional model --json
```

Commit the generated file and root `.gitattributes` with the source changes.
Both `model` and initialization ensure `.intentional/release-model.json text eol=lf`
so that Git checks out canonical LF bytes even with `core.autocrlf=true`.
They append or amend only the model rule and preserve unrelated bytes.
The command reports `written` when either file needs a change, or `unchanged`
when both are current; an unchanged model is left untouched even when its
attribute needs repair. `--dry-run` reports the operation without writing either
file. `--stdout` prints only the canonical JSON document and
leaves the tree unchanged. `--json` reports `operation`, `path`, and `dry_run` as
JSON and cannot be combined with `--stdout`. Invalid configuration or an unreadable
projection exits with code `1` and leaves the existing model untouched.

The model contains no versions, pending intents, Git remote, branch, clock,
publication settings, or process settings. It has its own schema identity,
`https://intentional.foo/schemas/release-model/1`. Initialization writes it in the
same operation set whenever it writes configuration. Intentional never runs the
release process template tool.

## Declare an intent

`add` records the intended bump for one or more release units. Repeat
`--release-unit id:major|minor|patch` and provide changelog prose:

```bash
intentional add \
  --release-unit sample-library:minor \
  --release-unit sample-application:patch \
  --message "Add a user-visible capability."
```

Run with no flags to be prompted for the release unit, bump, and message instead.
Either way, `add` writes a memorable-slug Markdown file under
`.intentional/intents/`, for example:

```markdown
---
sample-library: minor
sample-application: patch
---

Add a user-visible capability.
```

A bump name states the significance of the change. Before 1.0.0, `major`
gives `0.(x+1).0`, and `minor` and `patch` give `0.x.(y+1)`; see
[Version interpretation](https://wyrd.foo/docs/intentional/config#version-interpretation-and-release-groups).

## Graduate to 1.0.0

No bump moves a `0.x` release unit to 1.0.0 by itself. To release 1.0.0, add
an intent that graduates the release unit. `--graduate` requires a `major`
bump for the same release unit:

```bash
intentional add \
  --release-unit sample-library:major \
  --graduate sample-library \
  --message "Declare the stable public interface."
```

The intent uses the long form for the graduating release unit:

```markdown
---
sample-library:
  bump: major
  graduate: true
---

Declare the stable public interface.
```

The next version of the release unit is exactly 1.0.0. Other pending intents
for the release unit go into the same release. `status` shows
`0.4.1 -> 1.0.0 (major, graduates to 1.0.0)`, the plan marks the release unit
with `"graduates": true`, and the changelog section starts with
"Graduates from `0.x` to `1.0.0`."

- `check` fails when a graduating release unit is already at 1.0.0 or later.
- In a fixed group, one graduating member graduates every member. In a linked
  group, it graduates the members that release.
- With `--channel`, a graduating release is a prerelease of 1.0.0, for example
  `1.0.0-rc.1`. The intent stays pending until the final release.
- Workspace tags are separate version lines. A graduation counts as a `major`
  bump for them.

## Inspect pending state

```bash
intentional status
intentional check
```

`status` lists pending intents, tag-derived current versions, projected next
versions, suspended release blockers, manifest drift, tag-record issues, and
missing baselines. A drift row names the projection file by its path from the
repository root. The current version comes from tags on the first-parent
history. When integrating work with a release branch that has advanced, start
the merge from that branch so its head is the first parent. Confirm that
`status` shows the expected latest release before planning.

`check` validates configuration, intents, tag records, baselines, committed
projection versions, and deterministic planning for continuous integration.
Drift on a `committed` projection fails `check`: each finding names the
release unit, the projection file and pointer, the version found, and the
expected version. The expected version is the tag-derived current version.
When the leading changelog version of the release unit is above the tag, the
release unit has an applied release that waits for its tag, and the expected
version is that release version for every `committed` projection of the unit.
This includes a prerelease version above the last stable tag, such as the
version written by `apply --channel beta`, even after the beta tag is created.
An existing changelog whose leading heading is not a plain SemVer version,
such as `## [Unreleased]`, supplies no applied release; `check` compares the
projections with the tag-derived version. `tag` keeps its strict validation
of applied releases.
So the commit of a full apply passes, and a release that was only partly
applied fails, as `tag` refuses it. Drift on an `injected` projection appears
only in `status`. Neither command reads a `none` projection, so neither
reports its drift. A `committed` or `injected` projection file that does not
exist fails both `status` and `check`.

When `.intentional/release-model.json` exists, `check` compares its bytes with
an in-memory model built from the working-tree inputs. A difference, invalid
JSON, or another schema reports the error `release-model-stale`; run
`intentional model` to repair it. An absent model produces no diagnostic.
`status` reports the same condition without repairing the file. Use
`intentional status --json` for structured output; `release_model_stale` is a
boolean. A dirty working tree does not itself make a model stale.

Tags created before Intentional carry no tag record. Both lightweight tags and
annotated tags without any tag record field are tolerated as
pre-Intentional history: they supply the current version and raise no issue.
`tag --baseline` leaves such a tag in place instead of retagging it. An
annotated tag that carries any tag record field is validated in full, so a
partial or corrupt tag record fails closed.

## Preview the plan

`plan` writes canonical, digest-bound release-plan JSON to standard output
without changing anything. It includes changed release units, contributing
intents, release notes, expected tags, required phases, and tag order:

```bash
intentional plan > release-plan.json
```

The sealed payload contains the Release Plan schema identity (`$schema`), the
interpretation contract, generator identity, the source commit and tree the
plan was computed from (`source`), old and new versions, contributing intent
ids, rendered release notes, release-unit and workspace tags, phase
declarations, `tag_after` prerequisites, and tag order. It contains no
publication graph. Preserve the exact output;
do not hand-edit or reformat the sealed plan.

## Project the versions

`apply` writes release versions into committed projections, rewrites internal
dependency ranges, updates each release unit's changelog, and consumes the
included intents. A file that several release units project is written once,
with the field of each released unit. It edits only the working tree:

```bash
intentional apply
```

The surrounding harness owns the commit:

```bash
git add -A
git commit -m "chore: apply release"
```

## Tag the release

After the harness commits the applied state, `tag` creates the annotated
primary, projection, and workspace records selected by the plan. Pass the saved
plan to verify its digest and expected target state:

```bash
intentional tag --plan release-plan.json
```

Without `--plan`, a final release is recovered from the intents deleted by the
release commit; a channel release is recovered from its retained intents.

If a tag requires an executor phase, declare it explicitly:

```bash
intentional tag --plan release-plan.json --phase before-publication
```

The phase declaration does not assert or verify publication. External
continuous delivery owns publication sequencing and registry evidence.
Intentional verifies `tag-after` prerequisites before creating a dependent
tag. An exact existing selected record satisfies the operation, so repeating
the same dry run or tag command verifies completed records and creates only
missing records. Any conflicting target, version, contract, plan digest,
baseline, or prerequisite fails closed. Intentional never creates the
surrounding commit or pushes tags.

For repository self-releases, verify tag acceptance with the materialized
workspace binary (`task self-release:verify`) and create annotated tags only
through the guarded operator path (`CREATE_ACK=create-annotated-tag task
self-release:tag`). Do not use an older installed Intentional for tag creation
after apply.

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

## Stamp build versions

For `injected` projections, `stamp` writes the computed version without touching
changelogs or intents. Add `--prerelease` to compose the next version with the
first-parent commit height since the latest matching tag (for example
`1.3.0-alpha.5`):

```bash
intentional stamp
intentional stamp --prerelease alpha
```

## Channel releases

`plan`, `apply`, and `tag` accept `--channel` to cut a prerelease line whose
state is derived from existing tags:

```bash
intentional plan --channel beta > release-plan.json
intentional apply --channel beta
git add -A
git commit -m "chore: apply beta release"
intentional tag --channel beta --plan release-plan.json
```

The first release is `X.Y.Z-beta.1`; later iterations advance from existing
tag records. A channel `apply` retains intents; a later channel-less `apply`
consolidates the prerelease changelog sections into the final release.

## Self-hosted repository releases

When the sealed plan was generated by the immediately preceding published
Intentional but tagging requires the newly materialized workspace binary (for
example deterministic tagger headers introduced in the release being applied),
never call the installed older binary for tag creation.

Verification stays dry-run safe by default:

```console
SEALED_PLAN=/path/to/release-plan.json task self-release:verify
```

Real annotated tag creation uses the same build, version-agreement, and sealed-plan
checks, but runs the materialized `target/release/intentional` without
`--dry-run` only through the guarded operator path:

```console
SEALED_PLAN=/path/to/release-plan.json \
CREATE_ACK=create-annotated-tag \
task self-release:tag
```

`CREATE_ACK` must be exactly `create-annotated-tag`. CI and routine checks use
only `self-release:verify` and `scripts/release/test-self-hosted-tag.sh`; they
never invoke the create path.

## Dry runs

Every mutating command supports `--dry-run` and prints the same operation set as
the real invocation:

```console
intentional model --dry-run
intentional init --dry-run
intentional init --take-over --dry-run
intentional add --release-unit library:patch --message "Correct a defect." --dry-run
intentional add --release-unit library:major --graduate library --dry-run \
  --message "Declare the stable interface."
intentional apply --dry-run
intentional stamp --prerelease alpha --dry-run
intentional tag --dry-run
intentional tag --baseline --dry-run
```

## GitHub Action

The plumbing action downloads a released Linux binary and runs one command.
Pin it to a plain SemVer tag. The action exposes canonical `plan` JSON and a
changed-release-unit boolean. It accepts `status`, `plan`, `stamp`, `apply`, and
`tag`; `channel` applies to release commands, `prerelease` applies to `stamp`,
`phase` applies to `tag` and passes `--phase`, and `dry-run` applies to
mutating commands.
