---
intentional: patch
intentional-docs: patch
---

Breaking, carried forward from 0.6.0, which was never published: The GitHub Action now defaults to the Intentional version recorded in its own commit. A matching `intentional` on `PATH` can satisfy the default or a version pin without a download. Set `intentional-version: latest` to keep downloading the latest GitHub Release.
