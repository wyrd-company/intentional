# Contributing to Intentional

This repository holds Intentional's product documents. A change to the CLI or to Intentional Release, or to a document only one of them uses, belongs in [intentional-cli](https://github.com/wyrd-company/intentional-cli) or [intentional-release](https://github.com/wyrd-company/intentional-release).

## Reporting an issue

Use [GitHub Issues](https://github.com/wyrd-company/intentional/issues) to propose a change to a concept, job, persona or term. Say which document it concerns and what it gets wrong or leaves out.

## Setting up

Install [Task](https://taskfile.dev/installation/) 3.55.0 and [uv](https://docs.astral.sh/uv/getting-started/installation/). Task uses uv to run the pinned Markdown and YAML tools, rumdl and ryl, and Python with PyYAML for the relationship check. There is nothing else to install.

## Making a change

Create a branch from `main` and use [Conventional Commits](https://www.conventionalcommits.org/). Write each paragraph, list item and YAML string on one line. In the pull request, describe the change, link the issue it serves and say where each moved or changed definition came from.

## Checking a change

Run `task check` before pushing. Pull request CI runs the same task.

| Command | Result |
| --- | --- |
| `task lint` | Checks the Markdown with rumdl and the YAML with ryl, including their formatting. |
| `task format` | Rewrites the Markdown and YAML to the repository's formatting. |
| `task test` | Checks that every relationship names a document in this repository, or a component document by its URL in a line comment. It reads only this repository and does not fetch the URLs. |
