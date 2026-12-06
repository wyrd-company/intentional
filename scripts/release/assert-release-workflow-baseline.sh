#!/usr/bin/env bash
# ---
# relationships:
#   validates: intent-driven-polyglot-release
#   references: build-linux-gnu-release-on-pinned-cross-baseline
# ---

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
workflow="$root/.github/workflows/release.yml"
build_action="$root/.github/actions/build-release/action.yml"
evidence_workflow="$root/.github/workflows/linux-gnu-evidence.yml"
cross_toml="$root/Cross.toml"
baseline_env="$root/scripts/release/linux-gnu-baseline.env"

for file in "$workflow" "$build_action" "$evidence_workflow" "$cross_toml" "$baseline_env"; do
  if [[ ! -f "$file" ]]; then
    echo "Missing release baseline file: $file" >&2
    exit 1
  fi
done

# shellcheck disable=SC1090
source "$baseline_env"

build_step='.jobs.build.steps[] | select(.name == "Build")'
build_recipe="$(yq -er "$build_step | .uses" "$workflow")"
build_target="$(yq -er "$build_step | .with.target" "$workflow")"
if [[ "$build_recipe" != './.github/actions/build-release' || "$build_target" != '${{ matrix.name }}' ]]; then
  echo "Release workflow must pass its matrix target to the pinned GNU build recipe." >&2
  exit 1
fi

build_rust="$(yq -r '.runs.steps[] | select(.name == "Set up Rust toolchain") | .uses' "$build_action")"
rust_pin="$(yq -r '.runs.steps[] | select(.name == "Set up Rust toolchain") | .uses | line_comment' "$build_action")"
if [[ ! "$build_rust" =~ ^dtolnay/rust-toolchain@[a-f0-9]{40}$ || "$rust_pin" != "$RUST_VERSION" ]]; then
  echo "Release build must pin its Rust action to the Rust $RUST_VERSION revision." >&2
  exit 1
fi

archive_step='.runs.steps[] | select(.id == "archive")'
compile_step='.runs.steps[] | select(.name == "Build release binary")'
choose_archive="$(yq -er "$archive_step | .run" "$build_action")"
compile="$(yq -er "$compile_step | .run" "$build_action")"
if [[ "$(yq -er "$archive_step | .env.TARGET" "$build_action")" != '${{ inputs.target }}' ||
      "$(yq -er "$compile_step | .env.TARGET" "$build_action")" != '${{ inputs.target }}' ||
      "$(yq -er "$compile_step | .env.CROSS" "$build_action")" != '${{ steps.archive.outputs.cross }}' ]]; then
  echo "Release build must use the requested target and the archive step's cross output." >&2
  exit 1
fi

# Exercise the compile step with stubs that record the commands it selects.
build_stubs='
  cross() { printf "cross %s\n" "$*"; }
  cargo() { printf "cargo %s\n" "$*"; }
'

for target in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  if ! RELEASE_TARGET="$target" yq -e \
    '.jobs.build.strategy.matrix.include[].name | select(. == strenv(RELEASE_TARGET))' "$workflow" >/dev/null; then
    echo "Release workflow must include $target in its build matrix." >&2
    exit 1
  fi

  archive="$(TARGET="$target" GITHUB_OUTPUT=/dev/stdout bash -euo pipefail -c "$choose_archive")"
  if ! grep -Fxq 'cross=true' <<<"$archive"; then
    echo "Release build must select cross=true for $target." >&2
    exit 1
  fi

  commands="$(TARGET="$target" CROSS=true bash -euo pipefail -c "$build_stubs$compile")"
  if [[ "$commands" != "cross build --workspace --release --locked --target $target" ]]; then
    echo "Release build must invoke only cross build for $target." >&2
    exit 1
  fi
done

if ! grep -Fq "tool: cross@$CROSS_VERSION" "$build_action"; then
  echo "Release build must install cross $CROSS_VERSION for Linux GNU builds." >&2
  exit 1
fi

if ! grep -Fq "hashFiles('Cross.toml'" "$build_action" || \
   ! grep -Fq 'scripts/release/linux-gnu-baseline.env' "$build_action"; then
  echo "Release build cache key must include the Linux GNU baseline inputs." >&2
  exit 1
fi

for image in "$X86_64_GNU_CROSS_IMAGE" "$AARCH64_GNU_CROSS_IMAGE"; do
  if ! grep -Fq "$image" "$cross_toml"; then
    echo "Cross.toml is missing pinned image: $image" >&2
    exit 1
  fi
done

if grep -En 'ghcr\.io/cross-rs/[^:]+:(main|latest)' "$cross_toml" >/dev/null; then
  echo "Cross.toml must not reference mutable cross image tags." >&2
  exit 1
fi

for file in "$build_action" "$evidence_workflow"; do
  if grep -q 'restore-keys:' "$file"; then
    echo "Linux GNU workflow caches must not define restore-keys: $file" >&2
    exit 1
  fi
done

ci_workflow="$root/.github/workflows/ci.yml"
for file in "$evidence_workflow" "$ci_workflow"; do
  while read -r pin; do
    if [[ "$pin" != "$RUST_VERSION" ]]; then
      echo "Pinned Rust toolchain $pin in $file does not match RUST_VERSION=$RUST_VERSION." >&2
      exit 1
    fi
  done < <(grep -Eo 'dtolnay/rust-toolchain@[0-9][0-9.]*' "$file" | cut -d@ -f2)
done

if ! grep -Fxq "rust-version = \"${RUST_VERSION%.*}\"" "$root/Cargo.toml"; then
  echo "Cargo.toml rust-version must match RUST_VERSION=$RUST_VERSION." >&2
  exit 1
fi

echo "Release workflow preserves the pinned Linux GNU baseline."
