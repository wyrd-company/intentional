<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo.svg" alt="intentional logo" width="160">
  </picture>
</p>

# intentional

This repository is the product documents repo for Intentional, providing context for the product as a whole. Each component of intentional has its own repo:

- [intentional-cli](https://github.com/wyrd-company/intentional-cli): the `intentional` CLI and its GitHub Action.
- [intentional-release](https://github.com/wyrd-company/intentional-release): the Intentional Release service, which runs releases, and the release-chain templates repositories use to publish.
- [intentional.foo](https://github.com/wyrd-company/intentional.foo): the Intentional website.

`intentional` is an intent-driven polyglot release and versioning CLI. Pending intent files determine what changes, annotated Git tags record what was released, and manifests are format-preserving projections of that state.

The tool supports npm, Cargo, Pub, PEP 621 Python projects, MSBuild projects, Go modules, Dev Container Features and Templates, and arbitrary JSON, TOML, and YAML version fields. It writes release state in the working tree and creates annotated tags.

Intentional Release takes a version from its tag to everywhere your users get it. You adopt a chain of small release workflows from a template, and the Intentional Release service follows each release from its version tag through the workflows that build, stage, smoke test and publish it, starting each next step for you. Each repository chooses a level on an accountability ladder. The template offers the Tracked level; the Proven and Gated levels, which add your own release signer and a person approving production, are designed but not yet offered. [intentional-release](https://github.com/wyrd-company/intentional-release) says how to adopt the template.

## Product documents

- [concepts/](concepts): what the CLI and Intentional Release are and what they do.
- [jobs/](jobs): the jobs people hire Intentional to do.
- [personas/](personas): who those people are.
- [terms/](terms): the words both components use, each with one meaning.
- [assets/](assets): the logo and brand images.

## Install

With Homebrew:

```console
brew tap wyrd-company/tools
brew install intentional
```

With Cargo:

```console
cargo install intentional-cli --locked
```

With npm:

```console
npm install --global @wyrd-company/intentional
```

Or run the scoped package without a global installation:

```console
npx --yes @wyrd-company/intentional --version
```

The npm package downloads the matching binary from an immutable, attested GitHub Release and verifies its checksum before installation. It supports Linux x64 and arm64, macOS arm64, and Windows x64. GitHub Releases also publish those archives and `SHA256SUMS` for direct installation. Other platforms can build from source from [intentional-cli](https://github.com/wyrd-company/intentional-cli).

The minimum supported Rust version is 1.88. The library crate is `intentional-core`; the binary package is `intentional-cli` and installs the `intentional` executable.

## Get started

Run `intentional init` in a Git repository. Resolve the generated candidates, rerun initialization, and verify current-version authority. Then declare changes with intents, apply a release plan, commit, and tag.

- [Initialization](https://wyrd.foo/docs/intentional/initialization): candidate resolution examples, already released repositories, Go baselines, and Changesets adoption.
- [Usage](https://wyrd.foo/docs/intentional/usage): intents, graduation to 1.0.0, release plans, tags, build versions, and prerelease channels.
- [Configuration](https://wyrd.foo/docs/intentional/config): release units, projections, tag templates, version interpretation, the `contract-1` upgrade, dependency propagation, and release groups.
- [Installation](https://wyrd.foo/docs/intentional/install): platforms, binary verification, and GitHub Actions.
- [Overview](https://wyrd.foo/docs/intentional/overview): the release model and supported ecosystems.

Print the complete agent workflow guide embedded in your installed version:

```console
intentional skill
```

The output is a valid `SKILL.md` that can be installed in an agent's skill directory.

The user documentation is at [wyrd.foo/docs/intentional](https://wyrd.foo/docs/intentional).
