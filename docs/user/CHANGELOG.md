# Changelog

## 0.1.8

### Fixes

- Document the C compiler requirement for Cargo builds on DragonFly BSD.

## 0.1.7

### Fixes

- Breaking, carried forward from 0.6.0, which was never published: The GitHub Action now defaults to the Intentional version recorded in its own commit. A matching `intentional` on `PATH` can satisfy the default or a version pin without a download. Set `intentional-version: latest` to keep downloading the latest GitHub Release.

## 0.1.6

### Fixes

- The GitHub Action now defaults to the Intentional version recorded in its own commit. A matching `intentional` on `PATH` can satisfy the default or a version pin without a download. Set `intentional-version: latest` to keep downloading the latest GitHub Release.

## 0.1.5

### Fixes

- Fold pending intents into an applied release that waits for its tags. A channel-less `apply` there used to replace the release's changelog section with only the pending intents, which dropped the entries it had already written. It now keeps them, adds the pending ones, recomputes the bump over all of them, and deletes only the pending intent files; `plan` and `status` show the same folded release, and `tag` and `verify` recover it. A release made by Intentional 0.5.0 or earlier on top of a waiting release still verifies as it was made, and its sealed plan still tags.
  
  `tag`, with or without `--plan`, and `check` now refuse with `release-omits-intent` when an applied release waits for its tags while an intent that was pending before its release commit is still pending, as when a release branch lands on top of a change that merged after the branch was built. Run `apply` again to fold the intent in, commit, and tag that commit.
  
  Where a fold would lose an entry, `apply` now refuses instead: with `intent-id-reused` when a pending intent reuses the id of an intent the waiting release consumed, and with `release-awaits-tags` when a channel release would replace a final release that waits for its tags, or while a release is only partly tagged, such as one whose workspace or projection tag exists while its primary tag waits for the `after-publication` phase. `tag --plan` accepts only the plan of the release its commit materializes. Withdrawing a pending intent neither hides a waiting release nor adds the intent to it, even when the same commit edits a changelog section, and revising an omitted intent's file still counts as omitting it. Without `--plan`, `tag` recovers a release that Intentional 0.5.0 applied over a waiting release as that version applied it.
- Find Changesets adoption, release verification, and release automation in dedicated guides. The guides explain how to push baseline and release tags and preserve first-parent release history.

## 0.1.4

### Features

- Document the Release Model, `intentional model`, `intentional verify`, release-record policy and the release process handoff, and state that Intentional generates and runs no workflow: a release process template reads the Release Model and owns the workflow.

## 0.1.3

### Fixes

- The initialization guide states which manifests are not discovery candidates: a Cargo manifest without `[package]` and a `package.json` without a string `name`.

## 0.1.2

### Features

- The documentation describes `contract-2`: bump names as change significance, graduation to 1.0.0 with `graduate`, the `bump-translation` choice for Changesets adoption, and the `init` upgrade from `contract-1`.

## 0.1.1

### Fixes

- `check` fails when a `committed` projection holds a version other than the tag-derived current version, naming the release unit, file, pointer, found version, and expected version. When a release unit has an applied release that waits for its tag, every `committed` projection of the unit must hold that release version, including a prerelease above the last stable tag, so the commit of a full apply passes and a partly applied release fails. An existing changelog whose leading heading is not plain SemVer supplies no applied release to `check`, which compares projections with the tag-derived version. `tag` retains strict release validation. `status` reports drift on `injected` projections without failing `check`; neither command reads `none` projections.
