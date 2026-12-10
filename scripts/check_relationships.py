"""Check that every relationship in a design document names a document in this repository.

A document's slug is its filename without `.yml`. Every slug listed under a document's
`relationships` must be the slug of a document in one of the design-document folders.
"""

import json
import subprocess
import sys
from pathlib import Path

FOLDERS = ["concepts", "ideas", "jobs", "personas", "terms"]


def load(path: Path) -> dict:
    out = subprocess.run(["yq", "-o=json", ".", str(path)], check=True, capture_output=True, text=True).stdout
    return json.loads(out) or {}


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    docs = sorted(p for folder in FOLDERS for p in (root / folder).glob("*.yml"))
    slugs = {p.stem: p for p in docs}
    failures = []
    for path in docs:
        relationships = load(path).get("relationships") or {}
        for name, targets in relationships.items():
            for target in targets if isinstance(targets, list) else [targets]:
                if target not in slugs:
                    failures.append(f"{path.relative_to(root)}: {name} {target}: no document has this slug")
    for failure in failures:
        print(failure, file=sys.stderr)
    print(f"{len(docs)} documents, {len(failures)} unresolved relationships")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
