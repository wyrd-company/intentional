---
intentional: patch
intentional-docs: patch
---

Fold pending intents into an applied release that waits for its tags. A channel-less `apply` there used to replace the release's changelog section with only the pending intents, which dropped the entries it had already written. It now keeps them, adds the pending ones, recomputes the bump over all of them, and deletes only the pending intent files; `plan` and `status` show the same folded release, and `tag` and `verify` recover it. A release made by Intentional 0.5.0 or earlier on top of a waiting release still verifies as it was made.

`tag`, with or without `--plan`, and `check` now refuse with `release-omits-intent` when an applied release waits for its tags while an intent that was pending before its release commit is still pending, as when a release branch lands on top of a change that merged after the branch was built. Run `apply` again to fold the intent in, commit, and tag that commit.
