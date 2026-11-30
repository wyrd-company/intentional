---
intentional: patch
intentional-docs: patch
---

Fold pending intents into an applied release that waits for its tags. A channel-less `apply` there used to replace the release's changelog section with only the pending intents, which dropped the entries it had already written. It now keeps them, adds the pending ones, recomputes the bump over all of them, and deletes only the pending intent files; `plan` and `status` show the same folded release, and `tag` and `verify` recover it. A release made by Intentional 0.5.0 or earlier on top of a waiting release still verifies as it was made, and its sealed plan still tags.

`tag`, with or without `--plan`, and `check` now refuse with `release-omits-intent` when an applied release waits for its tags while an intent that was pending before its release commit is still pending, as when a release branch lands on top of a change that merged after the branch was built. Run `apply` again to fold the intent in, commit, and tag that commit.

Where a fold would lose an entry, `apply` now refuses instead: with `intent-id-reused` when a pending intent reuses the id of an intent the waiting release consumed, and with `release-awaits-tags` when a channel release would replace a final release that waits for its tags, or while a release is only partly tagged, such as one whose workspace or projection tag exists while its primary tag waits for the `after-publication` phase. `tag --plan` accepts only the plan of the release its commit materializes. Withdrawing a pending intent neither hides a waiting release nor adds the intent to it, even when the same commit edits a changelog section, and revising an omitted intent's file still counts as omitting it. Without `--plan`, `tag` recovers a release that Intentional 0.5.0 applied over a waiting release as that version applied it.
