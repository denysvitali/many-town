#!/usr/bin/env bash
# fetch-towns.sh <many-town> <out> [id]   downloads and checks every package in towns/, or one.
#
# Good packages go to <out>/<id>. What was asked for, with branches turned into the
# commit they stand at, goes to towns.json. One bad package never stops the others,
# but our own must be there: the map would be rebuilt without all that is in it.
set -euo pipefail
many=$1 out=$2 only=${3:-}
mkdir -p "$out"
$many towns . > asked.json
: > resolved.jsonl
while IFS= read -r town; do
  id=$(jq -r .id <<< "$town")
  repo=$(jq -r .repository <<< "$town")
  branch=$(jq -r '.branch // empty' <<< "$town")
  sha=$(jq -r '.commit // empty' <<< "$town")
  if [ -n "$branch" ]; then
    # Empty if it can't be read: the next look at the branches then tries again.
    sha=$(git ls-remote --exit-code "$repo" "refs/heads/$branch" | cut -f1) || sha=
  fi
  jq -c --arg sha "$sha" '.commit = $sha' <<< "$town" >> resolved.jsonl
  echo "::group::$id ($repo@${sha:0:7})"
  file=$(mktemp)
  if [ -z "$sha" ]; then
    echo "::warning title=$id::could not read the branch $branch of $repo"
  elif ! curl -fsSL --retry 4 --max-filesize 524288000 -o "$file" "${repo/github.com/codeload.github.com}/tar.gz/$sha"; then
    echo "::warning title=$id::could not download $repo at $sha"
  elif ! $many unpack "$file" "$out/$id"; then
    echo "::warning title=$id::could not unpack $repo at $sha"
    rm -rf "${out:?}/$id"
  elif ! $many check "$out/$id"; then
    echo "::warning title=$id::package failed its check and is left out"
    rm -rf "${out:?}/$id"
  fi
  rm -f "$file"
  if [ -n "$branch" ] && [ ! -d "$out/$id" ]; then echo "::error title=$id::our own package is missing"; exit 1; fi
  echo "::endgroup::"
done < <(jq -c --arg only "$only" '.[] | select($only == "" or .id == $only)' asked.json)
jq -cs . resolved.jsonl > towns.json
rm asked.json resolved.jsonl
