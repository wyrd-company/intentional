---
relationships:
  references:
    - semantic-versioning
    - pol-backward-compatibility
    - std-backward-compatibility
---

# Contributing to Intentional

Start with an issue or discussion for changes that alter Intentional's public
release model. Keep implementation, schemas, examples, and user documentation
in agreement. Run `task check` before requesting review.

Every adopter-visible change needs a Change Intent under
`.intentional/intents/`. Its bump states the highest Semantic Versioning
(SemVer) impact across the complete change, not only the code file being edited.

## Code review

Reviewers use `docs/technical-designs/semantic-versioning.yml` to evaluate the
command-line interface, GitHub Action inputs and outputs, published crate
application programming interface (API), configuration, Change Intent format,
the Release Model, durable records, and verification behavior.

Classify required or incompatible config changes as major. Classify an optional
capability as minor only when existing users must select it and omission
preserves their behavior. Classify a correction within the existing contract as
patch. Correct an understated Change Intent before acceptance.

Backward compatibility is a separate acceptance gate. Review against
`docs/policies/backward-compatibility.yml` and
`docs/standards/backward-compatibility.yml`. A SemVer major identifies impact;
it does not permit breaking Intentional's permanent compatibility promises.

## Releasing Intentional

Intentional uses the [Tracked release chain][release-chain]. A successful CI run on the default branch lets [the version workflow](.github/workflows/version.yml) apply pending Change Intents, update the workspace lockfile, and push the version commit and its annotated tags. Follow the Intentional Release check on the tagged commit to see which steps are running or waiting.

The chain builds the native archives once and stages them with the crates, npm tarball, and Homebrew formula. It smoke tests the staged files before publishing. The npm smoke tests set `INTENTIONAL_RELEASE_FILES` so the packed launcher installs from the staged archives. An ordinary npm install downloads the matching version from GitHub Releases. The Action smoke test uses the staged binary on `PATH`, and the chain updates the floating Action tag for stable CLI releases.

The CLI release and docs-only release can each call [the docs publisher](.github/workflows/publish-docs.yml) at their own unit tag. The CLI release also [verifies the published GitHub Release attestations](.github/workflows/verify-release-assets.yml). If a step fails, use **Retry** on the release check. Use **Abandon** if the release should stop. You can still dispatch the docs workflow by hand for an existing tag or commit.

The [release chain plan](.github/intentional/plan.json) and the generated workflows come from the answers in `.toha.json`. To change them, update or re-answer the [Toha template][release-chain] and commit the rendered files.

[release-chain]: https://github.com/wyrd-company/intentional-release#adopting-the-release-chain-template

## Public types in `intentional-core`

Close each new public struct or enum with `#[non_exhaustive]`, so that an added
member is a minor change. A test enforces this and holds the list of types that
are open on purpose; see `crates/core/tests/closed_public_types/README.md`.

## Published schemas

The Release Workspace, Release Plan, Tag Record, and Release Model schemas in
`docs/specifications/` are part of the binary: `crates/core/build.rs` embeds
them, and the links in `crates/core/schemas/` carry the same bytes into the
packaged crate. Editing a schema changes what Intentional accepts and writes, so
it follows the published schema stability rule in
`docs/technical-designs/semantic-versioning.yml`.
