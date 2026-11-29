---
title: Initialization
order: 3
product: intentional
relationships:
  implements: intent-driven-polyglot-release
---

Initialize once to choose which artifacts Intentional manages and which Git
tags define their current versions. A repository that already released a
version uses the same discovery workflow as a new repository. Changesets
repositories also require the explicit takeover described below.

## Discover the inventory

Run from the Git repository root:

```console
intentional init
```

Discovery recursively follows Git ignore rules and hard cache exclusions.
Package-manager workspace membership informs recommendations, dependency
analysis, and Changesets parity; it never limits discovery. Version-control
metadata, Intentional state, and ecosystem caches are skipped. Ordinary names
such as `build`, `dist`, `bin`, and `vendor` are scanned unless ignored.
A manifest that describes no versioned project is not a candidate: a Cargo
manifest without `[package]`, or a `package.json` without a string `name`.

The first run writes `.intentional/init-plan.yml` when candidates need input
and exits with code `2`. This is a request for decisions, not an operational
failure. `inferred-config.release-units: {}` is expected before candidates
have been resolved. Do not fill that mapping by hand to resolve candidates.

## Resolve every candidate

Every item under `discovery-candidates` needs a `resolution.kind`. The first
plan omits `resolution`; add it inside each candidate, alongside `detector`,
`path`, `projection`, and `tag`. Use kebab-case keys.

Choose a stable release-unit id, such as `sample-application`. This is the
logical name used in configuration and later `add --release-unit` commands.
It need not match the package name or directory, and choosing it does not
rename the native package or module.

### Create a release unit

For a standalone application or library, append this mapping to its candidate:

```yaml
resolution:
  kind: independent
  release-unit: sample-application
```

The following excerpt shows the insertion point for a root Go module. Keep the
actual generated id, evidence, native identity, and suggestions; the omitted
fields here are only to keep the excerpt short:

```yaml
discovery-candidates:
  - id: candidate:0000000000000000000000000000000000000000000000000000000000000000
    detector: go-module
    path: go.mod
    # Keep the generated evidence and native-identity fields here.
    projection:
      adapter: go
      path: go.mod
      mode: none
    tag:
      id: primary
      role: primary
      template: '{id}@{version}'
    resolution:
      kind: independent
      release-unit: sample-application
```

`resolution.kind: independent` creates a release unit. `projection.mode` is a
separate field that controls version materialization; it does not resolve the
candidate. For Go it is `none`: `go.mod` has no application version field,
and Git tags supply the release version.

### Attach another manifest to that unit

Use `projection` when two manifests represent the same logical release. Both
`independent` and `projection` require `release-unit`. If the owning unit is
created by another candidate in this plan, copy that creator's actual `id`
into `target-candidate`:

```yaml
resolution:
  kind: projection
  release-unit: sample-application
  target-candidate: candidate:0000000000000000000000000000000000000000000000000000000000000000
```

If the unit already exists in `.intentional/config.yml`, omit
`target-candidate`. Do not copy the placeholder id from this example.

### Leave an artifact unmanaged

Use this complete mapping for an artifact outside the managed inventory:

```yaml
resolution:
  kind: excluded
```

This does not delete the artifact. No `release-unit` or free-text reason field
is accepted for this resolution.

Resolve every path, including duplicate native identities. Do not merge or
delete candidates. Initialization rejects duplicate release-unit creators,
absent targets, identity disagreement, and projection cycles. See the
[configuration reference](https://wyrd.foo/docs/intentional/config) for candidate
evidence, extraction diagnostics, and discovery receipts.

## Apply the initialization plan

Edit only candidate and diagnostic resolution fields supported by the plan
schema; retain generated evidence, fingerprints, suggestions, and state.
Rerun the same initialization command after resolving candidates:

```console
intentional init --dry-run
intentional init
```

Ordinary initialization writes `.intentional/config.yml` and
`.intentional/release-model.json`, ensures the model's LF checkout rule in root
`.gitattributes`, creates
`.intentional/intents/`, and removes `.intentional/init-plan.yml` when the
complete candidate graph validates. Review the generated configuration,
including release-unit ids and tag templates, then commit configuration,
`.intentional/release-model.json`, and `.gitattributes` through your normal
repository workflow. Init does not commit, publish, or create tags.

A later `init` scans configured repositories too. Matching receipts make it a
no-op; new candidates or changed excluded evidence require explicit input.

## Continue to a release process

A ready result ends with `next: apply a release process template`. Commit the
configuration, `.intentional/release-model.json`, and `.gitattributes` before
applying your chosen template. Initialization configures no release process and
never runs a template tool. Every Release Unit it creates uses the default
`required` release-record
policy; configuration omits `release-record` for this default.

A no-op rerun does not write an absent model. In that case the output first names
`next: intentional model`, then `next: apply a release process template`. A plan
that needs input and an invalid repository name no handoff. A dry run describes
the actions after its planned writes. A ready imported plan counts the model
and attributes writes in its planned takeover operations and names only the
template step.
Complete takeover before following that handoff.

`init --json` returns an Initialization Plan, including on ordinary success:
`state` is `ready`, `inferred-config` carries the configuration, and optional
`next-actions` carries the ordered handoff. After takeover, the existing
`post-commit-action` baseline command comes before the release process handoff.

These paths are covered by `init_handoff_ready_without_model_and_no_op_rerun`,
`init_handoff_ready_with_committed_model_names_only_template`,
`init_handoff_needs_input_and_invalid_repository_name_no_actions`,
`init_handoff_config_write_includes_model_and_feature_policy_required`, and
`init_handoff_takeover_orders_baseline_model_and_template`.

## Bootstrap an already released repository

Suppose the repository has already released `0.1.0`. Resolve its candidates and
review the generated configuration before committing it. The default primary
tag template is `{id}@{version}`. If existing releases use bare versions,
change the resulting `.intentional/config.yml` to use `{version}` instead:

```yaml
release-units:
  sample-application:
    # Keep the generated path, projections, and discovery receipts.
    tags:
      primary:
        role: primary
        template: '{version}'
```

This is a configuration excerpt, not a replacement file. Make this edit after
init writes the configuration, rather than changing generated candidate
suggestions. Commit the configuration once it matches the existing tag stream.
`{version}` matches `0.1.0`; `{id}@{version}` describes a different stream.

Ensure the release tags and their history are available in the local checkout,
then inspect:

```console
intentional status
intentional check
```

Matching pre-Intentional lightweight tags and annotated tags without
tag record fields supply current-version authority. With a matching
`0.1.0` tag, the current version is `0.1.0`: no new baseline tag or repeat release
is needed. Do not recreate or move that tag. `tag --baseline` also leaves it in
place, ignoring an explicit `--version` for that existing stream. A tag carrying
any tag record field is validated in full;
partial or corrupt tag records fail validation.

For Go this works without a manifest version. If the expected tag is present
but `status` reports a missing baseline, inspect the configured template and
available history before creating a new tag stream.

After validation succeeds, author intents for subsequent changes. Adoption
itself does not require an intent that re-releases the existing version.
Intentional does not replace the repository's build and publication workflow;
that workflow still owns publishing when release tags are pushed.

## Establish a missing baseline

Use this only when the configured tag stream has no existing matching tag.
Commit configuration first. When version-bearing projections all agree,
preview and create a baseline from them:

```console
intentional tag --baseline --dry-run
intentional tag --baseline
```

A tag-only unit, including a Go module, cannot infer a version from its
manifest. Supply the intended current version explicitly. For an already
released application whose current version is `0.1.0`:

```console
intentional tag --baseline --version sample-application=0.1.0 --dry-run
intentional tag --baseline --version sample-application=0.1.0
```

A new, unreleased repository can use an explicit `0.0.0` baseline. This records
a starting version; it does not publish a release. Named workspace tag streams
without an existing matching tag also need explicit versions, using
`--version workspace/release=0.1.0`. Repeat `--version` for multiple streams.
Do not combine `--baseline` with `--plan` or `--channel`.

Baselines create local annotated tags at the checked-out commit. Make sure
that commit contains `.intentional/config.yml` so the baseline can be verified
from Git history. Preview the targets before creating them.

The surrounding release workflow owns tag pushes. Push the exact release
refs when publishing a release. Before pushing a baseline, check the remote's
tag triggers because a baseline can match a publication trigger. Finish with
`intentional status` and `intentional check` to verify version authority.

## Adopt a Changesets repository

Follow the [Changesets adoption guide](https://wyrd.foo/docs/intentional/changesets-adoption)
to resolve the adoption plan and transfer version authority to Intentional.

## Bump translation

Changesets, and a `contract-1` configuration with
`pre-1-0-bump-mapping: component`, read a bump name as the version component
to increment. Intentional reads it as the significance of the change. At
`0.x`, the two readings release different versions, so adoption translates
pending bumps one time. The init plan records the choice in its
`bump-translation` field, and `init --bump-translation` sets it:

| Pending bump at `0.4.1` | `parity` (default) | `significance` |
| --- | --- | --- |
| `major` | `major` with `graduate`: 1.0.0 | `major`: 0.5.0 |
| `minor` | `major`: 0.5.0 | `minor`: 0.4.2 |
| `patch` | `patch`: 0.4.2 | `patch`: 0.4.2 |

- `parity` keeps the versions that the source tool would release. The parity
  comparison must be `equivalent`, including releases that dependency
  propagation causes. A rewrite cannot keep a dependency-derived version, for
  example from an internal dependency policy of `minor` at `0.x`; such a
  release blocks the plan. Choose `significance` or change the pending
  changes.
- `significance` keeps the bump names. Intentional's result must equal the
  source tool's algorithm with bump names read as significance. The parity
  comparison then shows each version that differs from the source tool with
  `expected-difference: true`, and its status is `expected-difference`. Such a
  plan can still be `ready`. Any other difference blocks the plan.

At and after 1.0.0, and for release units without a version, bumps do not
change. The version a bump applies to is the highest current version of the
release unit's fixed or linked group, else its own current version.

An intent whose bump name changes keeps its body and gets an HTML comment
that states the original bump and the version it keeps, for example:

```markdown
---
sample-library: major
---

Add a capability.

<!-- bump translation: Changesets `minor` for `sample-library` at 0.4.1 is `major` here, so that the next version stays 0.5.0. -->
```

The comment is visible in review and hidden in the rendered changelog.

A later `init` keeps the plan's `bump-translation` unless you pass the flag
again.

### Upgrade a `contract-1` configuration

`intentional init` upgrades a `contract-1` configuration to `contract-2`. It
keeps the comments in `.intentional/config.yml`. Release tags created under
`contract-1` stay valid.

```console
intentional init
```

A configuration without `pre-1-0-bump-mapping: component`, or without pending
intents whose release changes, upgrades at once, even when discovery
candidates still need resolutions. A release changes when any next version
differs, including versions from dependency propagation. A `component`
configuration with such a release writes a plan with
`source-kind: contract-1`, the default `bump-translation`, the intents it
rewrites, and a parity comparison of the `contract-1` and `contract-2`
versions. The plan is `ready` unless `parity` cannot keep a version; then it
is `needs-input` with parity status `blocked`. Nothing else changes until you
run `init` again:

```console
intentional init
# review bump-translation and converted-intents in .intentional/init-plan.yml
intentional init
```

`intentional init --bump-translation parity` or
`intentional init --bump-translation significance` upgrades in one step.
If the configuration or the pending intents change after the plan is
written, the next `init` writes a new plan for review.
