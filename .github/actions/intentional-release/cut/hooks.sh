#!/usr/bin/env bash
# Checks the release hooks of the commit checked out in a directory before
# version.yml tags it, as the release workflow templates design's
# hook-triggers says. Reads the plan data and the workflows at that commit
# with yq and jq.
#
# Usage: hooks.sh <directory> <direct|candidate|landed>
#
# The phase names the commit checked: direct, the version commit the cut has
# just made on the default branch route; candidate, the version commit on
# intentional-release/next, which the release pull request merges; landed, the commit
# that landed the release pull request, which the cut is about to tag.
#
# A release hook's workflow declares workflow_call with no required input,
# and starts on no tag push, no tag's creation and no GitHub Release. When a
# hook's workflow breaks that, or it, its run-<hook>.yml or the plan data
# cannot be read, hooks.sh writes an error for each problem and exits 1.
# When HOOKS_REFUSALS names a file, it also writes each problem there as a
# line of Markdown. For every other workflow that starts on a tag push, a
# tag's creation or a GitHub Release, or that cannot be read as YAML, it
# writes a warning, and adds it to the job summary when GITHUB_STEP_SUMMARY
# is set. Nothing about a workflow that is not a hook makes it exit 1.

set -euo pipefail

directory="${1:?a directory is required}"
phase="${2:?a phase is required: direct, candidate or landed}"
plan_data="$directory/.github/intentional/plan.json"
workflows="$directory/.github/workflows"

case "$phase" in
  direct | candidate | landed) ;;
  *)
    echo "Unknown phase $phase: use direct, candidate or landed." >&2
    exit 2
    ;;
esac

# What a workflow starts on, from its on: key, which names one event, a list
# of events or a map of events. A push starts on a tag push unless it filters
# branches and names no tags; GitHub applies no paths filter to a tag push.
# Fails, and prints nothing, when yq cannot read the file.
triggers() {
  local on
  on="$(yq --output-format=json '.on' "$1" 2>/dev/null)" || return 1
  jq --compact-output '
    (if type == "string" then {(.): null}
     elif type == "array" then (map({(.): null}) | add // {})
     elif type == "object" then .
     else {} end) as $on
    | ($on.push) as $push
    | {
        tag_push: (($on | has("push")) and (
          ($push | type) != "object"
          or ($push | has("tags") or has("tags-ignore"))
          or (($push | has("branches") or has("branches-ignore")) | not))),
        tag_create: ($on | has("create")),
        release: ($on | has("release")),
        call: ($on | has("workflow_call")),
        required_inputs: [
          ($on.workflow_call | if type == "object" then (.inputs // {}) else {} end)
          | to_entries[] | select(.value | type == "object" and .required == true) | .key]
      }' <<<"$on"
}

case "$phase" in
  direct) fix="Fix it on the default branch: the next cut applies the pending intents again and tags its own version commit." ;;
  candidate) fix="Fix it before you merge the release pull request: version.yml refuses to tag a landed commit whose release hook is refused." ;;
  landed) fix="The release is tagged on the commit that landed it, so land the fix with an intent for a release unit this release carries: the next run of version.yml folds it into the release, and merging the release pull request again lands the fix." ;;
esac

refused=0
refuse() {
  refused=1
  echo "::error file=$1::$2 $fix"
  if [[ -n "${HOOKS_REFUSALS:-}" ]]; then
    echo "- \`$1\`: $2" >>"$HOOKS_REFUSALS"
  fi
}

level="tracked"
hooks="{}"
# The plan data is exactly one JSON object. jq reads an empty or
# whitespace-only file as no value at all, so it is read whole with --slurp.
if [[ -f "$plan_data" ]]; then
  if plan="$(jq --compact-output --slurp '
      if length == 1 and (.[0] | type) == "object"
      then .[0] | {level: (.level // "tracked"), hooks: (.hooks // {})}
      else error("not one JSON object") end' "$plan_data" 2>/dev/null)"; then
    level="$(jq --raw-output '.level' <<<"$plan")"
    hooks="$(jq --compact-output '.hooks' <<<"$plan")"
  else
    refuse ".github/intentional/plan.json" "version.yml cannot read .github/intentional/plan.json as one JSON object, so it cannot check the release hooks. Apply the release chain template again."
  fi
fi

# The workflow file of each release hook, from the hook job of its
# run-<hook>.yml at this commit.
declare -A hook_of=()
while IFS= read -r name; do
  [[ -n "$name" ]] || continue
  wrapper=".github/workflows/run-$name.yml"
  if [[ ! -f "$directory/$wrapper" ]]; then
    refuse "$wrapper" "The release hook $name has no workflow $wrapper. Apply the release chain template again."
    continue
  fi
  if ! uses="$(yq '.jobs.hook.uses // ""' "$directory/$wrapper" 2>/dev/null)"; then
    refuse "$wrapper" "version.yml cannot read $wrapper as YAML, so it cannot check the release hook $name. Apply the release chain template again."
    continue
  fi
  file="${uses#./.github/workflows/}"
  if [[ "$uses" == "$file" || -z "$file" || "$file" == */* ]]; then
    refuse "$wrapper" "The hook job of $wrapper calls $uses, which is not a workflow of this repository. Apply the release chain template again."
    continue
  fi
  if [[ ! -f "$workflows/$file" ]]; then
    refuse ".github/workflows/$file" "The release hook $name runs .github/workflows/$file, which does not exist."
    continue
  fi
  hook_of["$file"]="$name"
done < <(jq --raw-output 'keys[]' <<<"$hooks")

for hooked in "${!hook_of[@]}"; do
  name="${hook_of[$hooked]}"
  path=".github/workflows/$hooked"
  if ! on="$(triggers "$workflows/$hooked")"; then
    refuse "$path" "version.yml cannot read $path, the workflow of the release hook $name, as YAML. Fix its syntax, so run-$name.yml can call it."
    continue
  fi
  if [[ "$(jq '.call' <<<"$on")" != true ]]; then
    refuse "$path" "$path, the workflow of the release hook $name, does not declare workflow_call. Add workflow_call to its on: key, so run-$name.yml can call it."
  fi
  required="$(jq --raw-output '.required_inputs | join(", ")' <<<"$on")"
  if [[ -n "$required" ]]; then
    refuse "$path" "$path, the workflow of the release hook $name, declares required workflow_call inputs: $required. Make them optional, because run-$name.yml passes no inputs."
  fi
  if [[ "$(jq '.tag_push' <<<"$on")" == true ]]; then
    refuse "$path" "$path, the workflow of the release hook $name, starts on a tag push. Remove its push trigger, or give push a branches filter and no tags, so it runs once for each release, inside it."
  fi
  if [[ "$(jq '.tag_create' <<<"$on")" == true ]]; then
    refuse "$path" "$path, the workflow of the release hook $name, starts on create, which a tag's creation starts. Remove that trigger."
  fi
  if [[ "$(jq '.release' <<<"$on")" == true ]]; then
    refuse "$path" "$path, the workflow of the release hook $name, starts on a GitHub Release. Remove its release trigger; the hook runs in each release instead."
  fi
done

case "$level" in
  proven | gated) tag_effect="At the ${level^} level the release authority's push of a tag starts it when its filter matches the tag, outside the release and before its build." ;;
  *) tag_effect="At the ${level^} level the chain's tags start no workflow, because version.yml pushes them with its GITHUB_TOKEN." ;;
esac
release_effect="The chain's GitHub Releases start no workflow at any level, because the publish workflow publishes them with its GITHUB_TOKEN."
advice="A workflow meant to run for each release is a release hook: see Adopting the release chain template, Release hooks, in wyrd-company/intentional-release's README."

warn() {
  echo "::warning file=$1::$2"
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    echo "- \`$1\`: $2" >>"$GITHUB_STEP_SUMMARY"
  fi
}

shopt -s nullglob
for path in "$workflows"/*.yml "$workflows"/*.yaml; do
  file="${path#"$workflows"/}"
  [[ -z "${hook_of[$file]:-}" ]] || continue
  if ! on="$(triggers "$path")"; then
    warn ".github/workflows/$file" ".github/workflows/$file cannot be read as YAML, so version.yml cannot tell whether it starts on a tag or a GitHub Release, and GitHub runs it on no event until its syntax is fixed. It is not a release hook, so the cut goes on."
    continue
  fi
  if [[ "$(jq '.tag_push or .tag_create' <<<"$on")" == true ]]; then
    warn ".github/workflows/$file" ".github/workflows/$file starts on a tag push or a tag's creation and is not a release hook. $tag_effect $advice"
  fi
  if [[ "$(jq '.release' <<<"$on")" == true ]]; then
    warn ".github/workflows/$file" ".github/workflows/$file starts on a GitHub Release and is not a release hook. $release_effect $advice"
  fi
done

exit "$refused"
