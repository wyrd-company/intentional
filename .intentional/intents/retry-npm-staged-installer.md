---
intentional: patch
---

Carried forward from 0.6.0, which was never published: The npm installer can read a release archive and SHA256SUMS from the directory set in `INTENTIONAL_RELEASE_FILES`. Relative paths are resolved from the directory where the installer was invoked. It verifies and extracts the staged archive through the same path as a GitHub Release download.
