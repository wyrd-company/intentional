<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/user/assets/logo-dark.svg">
    <img src="docs/user/assets/logo.svg" alt="intentional logo" width="160">
  </picture>
</p>

# Intentional

This repository holds the documents about Intentional as a product: its concept, the job it does, and who it is for.

The `intentional` CLI and its GitHub Action moved to [wyrd-company/intentional-cli](https://github.com/wyrd-company/intentional-cli). File CLI issues and pull requests there, and build from a clone of that repository.

Releases up to 0.6.1 and their tags stay here, so existing downloads and the npm installer keep working. A workflow that uses the Action from this repository keeps working when it pins a release tag, such as `wyrd-company/intentional@0.6.1`, or the major tag `wyrd-company/intentional@0`, which stays on 0.6.1. A workflow that uses `wyrd-company/intentional@main` stops working, because `main` no longer has the Action. Move to `wyrd-company/intentional-cli` for later releases.

The user documentation is at [wyrd.foo/docs/intentional](https://wyrd.foo/docs/intentional). Its source in `docs/user/` is moving to its own site and will be removed from here when it does.
