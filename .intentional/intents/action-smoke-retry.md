---
intentional: patch
intentional-docs: patch
---

Intentional 0.6.0 and its docs release 0.1.6 were never published after the Action smoke test failed. This release carries forward their changes.

The GitHub Action now defaults to the Intentional version recorded in its own commit. A matching `intentional` on `PATH` can satisfy the default or a version pin without a download. Set `intentional-version: latest` to keep downloading the latest GitHub Release.

The npm installer can read a release archive and `SHA256SUMS` from the directory set in `INTENTIONAL_RELEASE_FILES`. Relative paths are resolved from the directory where the installer was invoked. It verifies and extracts the staged archive through the same path as a GitHub Release download.

The release smoke test now fetches full Git history before running the tagged GitHub Action, so `intentional check` can read the release commit's first parent.
