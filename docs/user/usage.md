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
applied fails, as `tag` refuses it. An applied release that waits for its tag
also fails `check` with `release-omits-intent` while an intent that was pending
before its release commit is still pending, as described in
[Fold changes into a waiting release](https://wyrd.foo/docs/intentional/usage#fold-changes-into-a-waiting-release).
Drift on an `injected` projection appears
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
release commit, with the intents of any waiting release it folded; a channel
release is recovered from its retained intents.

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

For repository self-releases, follow
[Self-hosted repository releases](https://wyrd.foo/docs/intentional/release-automation#self-hosted-repository-releases).

## Fold changes into a waiting release

An applied release waits for its tag until `tag` creates it. Its intents are
consumed only then, so a later channel-less `apply` folds the pending intents
into the waiting release instead of starting a new one. The changelog section
of the waiting release keeps its entries and gains the pending ones, the bump
is recomputed over all of them from the latest tag, and only the pending
intent files are deleted. If the recomputed version is higher, its section
replaces the waiting release's section. `plan` and `status` show the folded
release. With no pending intent, `plan` and `apply` leave the waiting release
as it is.

A release commit can land on top of a change whose intent it did not consume,
for example when a release branch is rebuilt from the default branch and a
change merges before the release branch does. `tag` and `check` then refuse
with `release-omits-intent`, naming the waiting release and the intent. Run
`apply` again, commit, and tag that commit with the new plan:

```bash
intentional plan > release-plan.json
intentional apply
git add -A
git commit -m "chore: apply release"
intentional tag --plan release-plan.json
```

An intent added after the release commit does not block its tag; it waits for
the next release unless `apply` runs again first.

A fold keeps every entry, so `apply` refuses where folding would lose one:

- A pending intent that reuses the id of an intent the waiting release
  consumed, with other content, fails with `intent-id-reused`. Rename the
  pending intent file.
- A channel `plan` or `apply` while a final release waits for its tag fails
  with `release-awaits-tags`. Tag the waiting release first.
- `apply` while a release has only part of its tags, such as a workspace tag
  created before a primary tag that waits for the `after-publication` phase,
  fails with `release-awaits-tags`, naming the release commit and the missing
  tags. Check out that commit, finish its tags with `intentional tag`, and
  apply again.

Withdrawing a pending intent by deleting its file does not hide a waiting
release, and does not add the intent to it, even when the same commit edits a
changelog section. A commit that keeps the waiting version counts as a fold only
when it adds the changelog entry of an intent it deletes. A fold rewrites the
waiting release's section from its intents, so it does not keep hand edits to
that section. Revising an omitted intent's file does not make it a new intent,
so `tag` and `check` still refuse until a fold consumes it.

## Verify a release

Follow the [release verification guide](https://wyrd.foo/docs/intentional/release-verification)
to check an existing release or baseline tag.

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

See [GitHub Action](https://wyrd.foo/docs/intentional/release-automation#github-action)
for the supported commands and inputs.
