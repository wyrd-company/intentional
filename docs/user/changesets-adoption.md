---
title: Changesets adoption
order: 6
product: intentional
relationships:
  implements: intent-driven-polyglot-release
---

## Adopt a Changesets repository

When `.changeset/config.json` exists, ordinary `intentional init` preserves
Changesets authority and writes `.intentional/init-plan.yml`. The plan contains
source fingerprints, inferred configuration, stable diagnostics, exact source
evidence, finite choices, recommendations, editable `resolution` fields,
planned operations, pending-intent conversions, and a parity comparison for
each release unit.

```console
intentional init
# edit only the plan's resolution fields and make the reported repository edits
intentional init
intentional init --take-over --dry-run
intentional init --take-over
```

Initialization exits with:

- `0` for a complete ordinary initialization, a ready adoption or upgrade
  plan, or a completed takeover.
- `2` when the plan needs resolutions or verified repository edits.
- `1` for invalid input or operational failure.

`intentional init --json` emits the same plan as stable structured JSON.
Reruns preserve resolutions while their evidence remains valid, report stale
resolutions, and verify repository-integration edits from actual file state.
Initialization never proposes a root projection file, and a rerun keeps the
root projections that the configuration already has.

When an npm manifest is explicitly projected onto a non-npm release unit,
initialization may present a `retain` or `remove` integration choice. A
best-effort removal recommendation uses only manifest structure, workspace and
dependency graphs, exact source-tool identity references, and repository use.
The diagnostic separates supporting evidence from contradictory evidence and
states its uncertainty. Descriptions, comments, prose, semantic keywords,
private status, minimal shape, path proximity, and matching versions never
establish removability by themselves. The selected resolution is authoritative;
takeover deletes the manifest only after an explicit `remove` resolution and a
fresh check that no non-source-tool repository references remain.

Changesets `ignore` entries become explicit `suspended`, `excluded`, or
`managed` choices. `suspended` preserves release-unit identity while blocking any
release that requires it, so it is the default recommendation unless repository
evidence supports another disposition.

Pending Changesets Markdown bodies are kept, and their package bumps are
translated by the plan's `bump-translation` field. See
[Bump translation](https://wyrd.foo/docs/intentional/initialization#bump-translation).
Fixed and linked groups, npm dependency ranges and peer edges, internal
dependency policy, and the translated pending bumps participate in the parity
comparison. Private-package version and tag settings are recorded explicitly
because Intentional separates version management from publication privacy and
annotates every managed release. Unsupported or repository-specific behavior
remains an explicit diagnostic.
Repository release metadata and release scripts are retained as external
evidence; Intentional does not interpret their private schemas or infer package,
tag, publication, or ordering semantics from them. Cross-projection identity is
provided only through explicit discovery-candidate resolutions.
When a Changesets `ignore` entry names a native package that a candidate
resolution projects onto another managed release unit, source parity is
undefined at the package boundary. The target remains in both inventories and
takeover stays blocked until the ignore entry is removed or the candidate
resolution is revised.
Changesets' range-conditional peer-dependent option is one such explicit
contract choice because Intentional applies configured `depends-on` edges
uniformly; any pending-release difference remains a parity blocker.
Internal `devDependencies` participate in the Changesets source computation but
are not authored as durable Intentional `depends-on` edges; adopting that
contract is also explicit, and current divergence remains blocking.

`--take-over` is the only authority handoff. It refuses unresolved, stale, or
blocked plans, then performs a rollback-capable transaction that writes
canonical Intentional configuration and Release Model, ensures the model's LF
rule in `.gitattributes`, moves pending intents, removes recognized
`.changeset/` state, applies explicitly authorized proxy-manifest removals, and
consumes the one transient initialization plan.
References in workflows, package scripts and dependencies, lockfiles, release
scripts, and tests are reported with exact locations; Intentional verifies the
edits but does not rewrite those files.

After committing the takeover changes, inspect version authority and establish
any missing baselines. See
[Establish a missing baseline](https://wyrd.foo/docs/intentional/initialization#establish-a-missing-baseline)
for which refs to push and what to check before pushing a baseline tag.

```console
intentional status
intentional tag --baseline --dry-run
intentional tag --baseline
intentional check
```

Baseline inference succeeds only when every version-bearing projection of a
release unit agrees. Tag-only release units and new workspace tag streams require
explicit versions:

```console
intentional tag --baseline \
  --version library=1.2.3 \
  --version workspace/release=1.2.3
```

`status` and `check` report the missing-baseline diagnostic and command until
the configured primary baselines exist.
