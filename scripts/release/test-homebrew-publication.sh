#!/usr/bin/env bash
# ---
# relationships:
#   validates: intent-driven-polyglot-release
# ---
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT
tap="$temporary/tap"
remote="$temporary/remote.git"
mkdir -p "$temporary/homebrew-formula" "$temporary/archives"

git init -q --bare -b main "$remote"
git init -q -b main "$tap"
git -C "$tap" -c user.name=Fixture -c user.email=fixture@example.invalid \
  commit -q --allow-empty -m 'Initialize test tap'
git -C "$tap" remote add origin "$remote"
git -C "$tap" push -q origin main

# Run the publisher's shell against the local tap and staged file. No GitHub
# credential or remote repository is used.
publish="$(yq -er '.jobs.publish.steps[] |
  select(.name == "Commit and push the staged formula") | .run' "$root/.github/workflows/publish-homebrew.yml")"
expected_path=Formula/intentional.rb
staged="$temporary/homebrew-formula/intentional.rb"
version=1.2.10
for target in linux-x86_64 linux-arm64 macos-arm64; do
  printf '%s' "$target" > "$temporary/archives/intentional-$target.tar.gz"
done
render="$(yq -er '.runs.steps[0].run' "$root/.github/actions/homebrew-formula/action.yml")"
render_formula() {
  (
    cd "$root"
    VERSION="$version" RELEASE="$1" FILES="$temporary/archives" OUTPUT="$2" \
      bash -euo pipefail -c "$render"
  )
}

for release in "$version" "intentional@$version"; do
  render_formula "$release" "$staged"
  grep -Fxq "  version \"$version\"" "$staged"
  for target in linux-x86_64 linux-arm64 macos-arm64; do
    grep -Fq "https://github.com/wyrd-company/intentional/releases/download/$release/intentional-$target.tar.gz" "$staged"
  done
done
render_formula "$version" "$staged"
render_formula "$version" "$temporary/repeated.rb"
cmp "$staged" "$temporary/repeated.rb"
echo 'PASS formula uses the release tag in all archive URLs and preserves the version'

run_publish() {
  (
    cd "$tap"
    GITHUB_REPOSITORY=wyrd-company/intentional RELEASE="$version" RUNNER_TEMP="$temporary" \
      FORMULA="$1" bash -euo pipefail -c "$publish"
  )
}

run_publish "$expected_path"
cmp "$staged" <(git --git-dir="$remote" show "main:$expected_path")
published="$(git --git-dir="$remote" rev-parse main)"
echo 'PASS staged bytes reach the tap'

run_publish "$expected_path"
test "$(git --git-dir="$remote" rev-parse main)" = "$published"
echo 'PASS identical formula leaves the tap unchanged'

ln -s "$expected_path" "$tap/intentional.rb"
if run_publish intentional.rb >"$temporary/unsafe-output" 2>&1; then
  echo 'The publisher accepted a symlink destination.' >&2
  exit 1
fi
grep -F 'must be relative and contain no symbolic links' "$temporary/unsafe-output"
test "$(git --git-dir="$remote" rev-parse main)" = "$published"
echo 'PASS symlink destination is refused without writing the tap'
