#!/usr/bin/env bash
# ---
# relationships:
#   validates: intent-driven-polyglot-release
# ---
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
fixture="$(mktemp -d)"
trap 'rm -rf "$fixture"' EXIT

(
  cd "$root"
  cp --parents -- .github/workflows/{ci,linux-gnu-evidence,release}.yml \
    .github/actions/build-release/action.yml Cross.toml Cargo.toml \
    scripts/release/{assert-release-workflow-baseline.sh,linux-gnu-baseline.env} "$fixture"
)

action=.github/actions/build-release/action.yml
guard="$fixture/scripts/release/assert-release-workflow-baseline.sh"
"$guard"

expect_rejection() {
  local expected="$1"
  if "$guard" >"$fixture/output" 2>&1; then
    echo "Baseline accepted a regression. Expected error $expected" >&2
    exit 1
  fi
  if ! grep -Fx "$expected" "$fixture/output"; then
    cat "$fixture/output" >&2
    exit 1
  fi
  cp "$root/$action" "$fixture/$action"
}

for target in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  sed -i "/^ *$target)/,/;;/s/cross=true/cross=false/" "$fixture/$action"
  expect_rejection "Release build must select cross=true for $target."
done

sed -i 's/^\( *\)cross build/\1cargo build/' "$fixture/$action"
expect_rejection 'Release build must invoke only cross build for x86_64-unknown-linux-gnu.'
