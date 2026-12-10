# Intentional

This is Intentional's product repository. It holds the design documents that span the product's components: the concept of each component, the jobs to be done, the personas and the terms the components share, with the logo and brand images. It is documentation only: it holds no code, and its one workflow checks pull requests with `task check`.

Each component's code and its own design documents are in its repository. Make component changes there:

- [wyrd-company/intentional-cli](https://github.com/wyrd-company/intentional-cli): the `intentional` CLI and its GitHub Action, with its domain model, specifications, technical designs and decisions.
- [wyrd-company/intentional-release](https://github.com/wyrd-company/intentional-release): the Intentional Release service and its release-chain templates, with its features, specifications, technical designs, assumptions, risks and the terms only it uses.
- [wyrd-company/intentional.foo](https://github.com/wyrd-company/intentional.foo): the website, which owns the user documentation.

## Glossary

- [Release](terms/release.yml): a set of release units released together, each at its own version, identified by the repository and the release's version tag.
- [Release unit](terms/release-unit.yml): one thing a repository versions and releases together, with one version, changelog and primary tag.
- [Change intent](terms/change-intent.yml): a file that maps the release units a change affects to its significance, with its changelog text.
- [Release model](terms/release-model.yml): the committed description of a repository's release units that release processes read.
- [Tag record](terms/tag-record.yml): the message of an annotated tag Intentional creates, which makes a release verifiable from Git alone.

## Orient

```tree
.
├── concepts/   # One concept for each component: intentional-cli and intentional-release
├── jobs/       # Jobs to be done; each names the concept that serves it
├── personas/   # The people the product is for, shared by both components
├── terms/      # Terms both components use; a term one component uses alone stays in its repository
├── assets/     # The logo, favicons and social images
└── scripts/    # The relationship check that task test runs
```

- A document's slug is its filename. Relationships use the kinds the [Refinery ontology](https://github.com/wyrd-company/refinery-ontology) declares where one fits: a concept `builds-on` another concept and `assumes` an assumption. Other links use `references`, as the component repositories do: a job's link to its concept, because `articulates` takes an `idea-concept` rather than a `concept`, and every link from a persona or a term, for which the ontology declares none.
- A relationship names a document here, or a component document by its slug with the document's URL as a line comment. `task test` is a local slug check: it reads only this repository, does not fetch the URLs and does not check relationship kinds against the ontology.
- Checks: `task check`.

## Thar be Dragons

- Releases up to 0.6.1 and their tags stay in this repository, so existing downloads and the npm installer keep working. Do not delete them.
