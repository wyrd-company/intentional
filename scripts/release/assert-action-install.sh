#!/usr/bin/env bash
# ---
# relationships:
#   validates: intent-driven-polyglot-release
# ---

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
action="$root/action.yml"
temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT

fail() {
  echo "action install check failed: $*" >&2
  exit 1
}

case "$(uname -m)" in
  x86_64) asset=intentional-linux-x86_64.tar.gz ;;
  aarch64|arm64) asset=intentional-linux-arm64.tar.gz ;;
  *) fail "unsupported test architecture" ;;
esac

default="$(yq '.inputs.intentional-version.default' "$action")"
mapping="$(yq '.runs.steps[] | select(.id == "install") | .env.REQUESTED_VERSION' "$action")"
[[ "$mapping" == "\${{ inputs.intentional-version }}" ]] ||
  fail "install step must receive the intentional-version input"
yq '.runs.steps[] | select(.id == "install") | .run' "$action" >"$temporary/install.sh"
version="$(python3 -c 'import sys, tomllib; print(tomllib.load(sys.stdin.buffer)["workspace"]["package"]["version"])' <"$root/Cargo.toml")"
releases=https://github.com/wyrd-company/intentional/releases

mkdir -p "$temporary/bin" "$temporary/workspace" "$temporary/${asset%.tar.gz}"
printf '[workspace.package]\nversion = "0.0.0"\n' >"$temporary/workspace/Cargo.toml"
printf '#!/usr/bin/env bash\necho "downloaded fixture"\n' >"$temporary/${asset%.tar.gz}/intentional"
tar -czf "$temporary/$asset" -C "$temporary" "${asset%.tar.gz}/intentional"
(cd "$temporary" && sha256sum "$asset" >SHA256SUMS)

# Limit PATH to the install step's tools, a fake curl and an optional binary.
for tool in bash uname awk mktemp rm sha256sum cut mkdir tar gzip mv chmod cp; do
  ln -s "$(command -v "$tool")" "$temporary/bin/$tool"
done
cat >"$temporary/bin/curl" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
destination="${@: -2:1}"
url="${@: -1}"
printf '%s\n' "$url" >>"$DOWNLOAD_LOG"
case "$url" in
  "$RELEASE_BASE/SHA256SUMS"|"$RELEASE_BASE/$ASSET")
    cp "$FIXTURE_DIR/${url##*/}" "$destination"
    ;;
  *) echo "Unexpected download: $url" >&2; exit 1 ;;
esac
EOF
cat >"$temporary/intentional-stub" <<'EOF'
#!/usr/bin/env bash
[[ "$*" == "--version" ]] || exit 1
printf '%s\n' "$*" >"$VERSION_LOG"
if [[ "$STUB_VERSION_BEHAVIOR" != silent ]]; then
  printf 'intentional %s\n' "$STUB_VERSION"
fi
[[ "$STUB_VERSION_BEHAVIOR" != fail ]]
EOF
chmod +x "$temporary/bin/curl" "$temporary/intentional-stub"

run_install() {
  local requested="$1" installed="$2" release_base="$3"
  : >"$temporary/download.log"
  : >"$temporary/version.log"
  : >"$temporary/github-path"
  rm -rf "$temporary/runner"
  mkdir "$temporary/runner"
  rm -f "$temporary/bin/intentional"
  if [[ -n "$installed" ]]; then
    ln -s "$temporary/intentional-stub" "$temporary/bin/intentional"
  fi
  (
    cd "$temporary/workspace"
    env -i PATH="$temporary/bin" REQUESTED_VERSION="$requested" \
      GITHUB_ACTION_PATH="${4:-$root}" GITHUB_PATH="$temporary/github-path" \
      TMPDIR="$temporary" RUNNER_TEMP="$temporary/runner" \
      RELEASE_BASE="$release_base" ASSET="$asset" FIXTURE_DIR="$temporary" \
      DOWNLOAD_LOG="$temporary/download.log" VERSION_LOG="$temporary/version.log" \
      STUB_VERSION="$installed" STUB_VERSION_BEHAVIOR="${STUB_VERSION_BEHAVIOR:-normal}" \
      bash "$temporary/install.sh"
  )
}

assert_reuse() {
  local output
  output="$(run_install "$1" "$2" "" "${3:-$root}")" || fail "matching version exited unsuccessfully"
  [[ "$output" == "Using intentional $2 from PATH." && -s "$temporary/version.log" ]] ||
    fail "install step did not report using intentional $2 from PATH"
  [[ ! -s "$temporary/download.log" && ! -s "$temporary/github-path" ]] ||
    fail "matching version downloaded a new binary"
}

assert_download() {
  local output install_dir expected_downloads
  output="$(run_install "$1" "$2" "$3" "${5:-$root}")" || fail "$4 did not install the fixture"
  [[ "$output" == "Downloading intentional "* ]] || fail "$4 did not log the download"
  expected_downloads="$(printf '%s\n' "$3/SHA256SUMS" "$3/$asset")"
  [[ "$(cat "$temporary/download.log")" == "$expected_downloads" ]] ||
    fail "$4 requested unexpected download URLs"
  install_dir="$(cat "$temporary/github-path")"
  [[ "$install_dir" == "$temporary/runner/intentional/bin" ]] ||
    fail "$4 did not add the installation to PATH"
  [[ "$("$install_dir/intentional")" == "downloaded fixture" ]] ||
    fail "$4 did not install the release binary"
}

assert_reuse "$default" "$version"
assert_download "$default" "0.0.0" "$releases/download/$version" "different installed version"
assert_download "$default" "${version}0" "$releases/download/$version" "longer installed version"
assert_download "$default" "" "$releases/download/$version" "missing binary"
STUB_VERSION_BEHAVIOR=fail assert_download "$default" "$version" "$releases/download/$version" "failed version probe"
[[ -s "$temporary/version.log" ]] || fail "the failing version probe was not run"
STUB_VERSION_BEHAVIOR=silent assert_download "$default" "$version" "$releases/download/$version" "silent version probe"
[[ -s "$temporary/version.log" ]] || fail "the silent version probe was not run"

# Explicit inputs still work without reading an Action manifest.
assert_reuse "1.2.3" "1.2.3" "$temporary"
assert_download "1.2.3" "$version" "$releases/download/1.2.3" "pinned version" "$temporary"
assert_download "latest" "$version" "$releases/latest/download" "latest" "$temporary"
[[ ! -s "$temporary/version.log" ]] || fail "latest queried the installed version"

mkdir "$temporary/prerelease action"
printf '[package]\nversion = "9.8.7"\n[workspace.package]\nversion = "1.2.3-beta.1"\n' >"$temporary/prerelease action/Cargo.toml"
assert_reuse "$default" "1.2.3-beta.1" "$temporary/prerelease action"

printf '\ncorrupt\n' >>"$temporary/$asset"
if output="$(run_install "$default" "" "$releases/download/$version" 2>&1)"; then
  fail "corrupt download was accepted"
fi
[[ "$output" == *"Checksum verification failed for $asset."* && ! -s "$temporary/github-path" ]] ||
  fail "corrupt download did not fail at checksum verification"

echo "GitHub Action install paths and checksum verification passed offline."
