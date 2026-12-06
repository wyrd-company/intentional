---
intentional: patch
---

The release smoke test now fetches full Git history before running the tagged GitHub Action, so `intentional check` can read the release commit's first parent.
