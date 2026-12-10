"""Check that every relationship in a design document names a document that exists.

A document's slug is its filename without `.yml`. Each slug listed under a document's `relationships` must be either the slug of a document in this repository's design-document folders, or a document in a component repository, written with that document's URL as a line comment:

    assumes:
      - cargo-package-is-reproducible  # https://github.com/wyrd-company/intentional-release/blob/main/docs/assumptions/cargo-package-is-reproducible.yml

The check reads this repository only. It does not fetch the URLs.
"""

import re
import sys
from pathlib import Path

import yaml

FOLDERS = ["concepts", "ideas", "jobs", "personas", "terms"]
COMPONENT_URL = r"https://github\.com/wyrd-company/[a-z0-9.-]+/blob/main/docs/[a-z-]+/{slug}\.yml"


def has_component_url(text: str, slug: str) -> bool:
    pattern = rf"^[ \t]*(?:-[ \t]*|[a-z-]+:[ \t]*){re.escape(slug)}[ \t]+#[ \t]*{COMPONENT_URL.format(slug=re.escape(slug))}[ \t]*$"
    return re.search(pattern, text, re.MULTILINE) is not None


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    docs = sorted(p for folder in FOLDERS for p in (root / folder).glob("*.yml"))
    slugs = {p.stem for p in docs}
    failures = []
    for path in docs:
        text = path.read_text(encoding="utf-8")
        relationships = (yaml.safe_load(text) or {}).get("relationships") or {}
        for name, targets in relationships.items():
            for target in targets if isinstance(targets, list) else [targets]:
                if target in slugs or has_component_url(text, target):
                    continue
                failures.append(f"{path.relative_to(root)}: {name} {target}: no document here has this slug, and no component URL comment names it")
    for failure in failures:
        print(failure, file=sys.stderr)
    print(f"{len(docs)} documents, {len(failures)} unresolved relationships")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
