#!/usr/bin/env bash
# Check the inputs to world.yml against the last published map.
set -euo pipefail

# Compare Git tree entries, including file modes and archive attributes.
# Keep this list in sync with is_allowed_package_path in towns.rs.
package() {
  gh api "repos/${1#https://github.com/}/git/trees/$2" |
    jq -ce 'select(.truncated == false) | [.tree[] |
      select(.path == "manifest.json" or .path == "features.jsonl" or
             .path == "models" or .path == ".gitattributes") |
      [.path, .mode, .sha]] | sort | select(length > 0)'
}

follow() {
  local moved=false refresh_osm=false id repo branch shown now before after
  gh release download maps -p towns.json
  jq -r '.[] | select(.branch) | [.id, .repository, .branch, .commit] | @tsv' towns.json > branches
  while IFS=$'\t' read -r id repo branch shown; do
    now=$(git ls-remote --exit-code "$repo" "refs/heads/$branch" | cut -f1) || {
      echo "::warning title=$id::could not read $repo"; continue
    }
    echo "$id: $branch is at ${now:0:7}, the map shows ${shown:0:7}"
    [[ $now != "$shown" ]] || continue
    if before=$(package "$repo" "$shown") && after=$(package "$repo" "$now") && [[ $before == "$after" ]]; then
      echo "$id: package unchanged"
      continue
    fi
    moved=true
    break
  done < branches
  if [[ $CHECK_OSM == true ]]; then
    if gh release download maps -p osm.json; then
      refresh_osm=$(probe)
    else
      refresh_osm=true
    fi
  fi
  if [[ $moved == true || $refresh_osm == true ]]; then
    gh workflow run world.yml --ref main -f refresh="$refresh_osm"
  fi
}

checksum() {
  local line
  [[ $1 =~ ^https://download\.geofabrik\.de/[a-zA-Z0-9_./-]+\.osm\.pbf$ ]] || return 1
  line=$(curl -fsSL --connect-timeout 10 --max-time 30 --retry 2 "$1.md5") || return 1
  [[ $line =~ ^([0-9a-f]{32})[[:space:]] ]] || return 1
  echo "${BASH_REMATCH[1]}"
}

# The clock advances only on a successful refresh, never on a town-only build.
probe() {
  local age refreshed url shown latest
  refreshed=$(jq -er '.refreshed | numbers' osm.json)
  age=$(( $(date +%s)/86400 - refreshed/86400 ))
  # Periodically revisit the index, surveys and imagery without sidecars.
  if (( age >= 28 )); then echo true; return; fi
  if (( age >= 7 )); then
    while read -r url shown; do
      if ! latest=$(checksum "$url"); then
        echo "::warning::Could not check $url" >&2
      elif [[ $shown != "$latest" ]]; then
        echo "$url changed since publication" >&2
        echo true
        return
      fi
    done < <(jq -r '.extracts | to_entries[] | "\(.key) \(.value)"' osm.json)
  fi
  echo false
}

valid_index() {
  jq -e '.features | type == "array" and length > 0' "$1" >/dev/null
}

# Restore only from this workflow on main, never a pull request. A failed
# region or publish job doesn't invalidate the plan's checked inputs.
recover() {
  local run
  # A failed plan may be newer than the last usable set.
  run=$(gh run list --workflow world.yml --branch main --limit 20 \
    --json databaseId,event --jq '.[] | select(.event == "push" or .event == "workflow_dispatch") | .databaseId' |
    grep -vxF "$GITHUB_RUN_ID" > candidates &&
    gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=osm-inputs" \
      --jq '.artifacts[] | select(.expired == false) | .workflow_run.id' |
    grep -xFf candidates | sed -n '1p') || run=
  if [[ -z $run ]]; then
    # Before the split, world held all checked extracts alongside the plan.
    run=$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=world" \
      --jq '.artifacts[] | select(.expired == false) | .workflow_run.id' |
      grep -xFf candidates | sed -n '1p') || run=
    if [[ -n $run ]] && gh run download "$run" -n world -D previous/world &&
      mkdir previous/{osm-0,osm-inputs} &&
      jq -e '.extracts | map({key:.url, value:.md5}) | from_entries' previous/world/plan.json > previous/osm-inputs/md5.json &&
      cp "$(dirname "$0")/geofabrik-fallback.json" previous/osm-inputs/geofabrik.json &&
      mv previous/world/osm/*-latest.osm.pbf previous/osm-0/; then
      echo "Restoring extracts from the combined world artifact of $run"
    else
      echo "::warning::No previous world inputs available. Fetching from Geofabrik."
      return
    fi
  elif ! gh run download "$run" -p 'osm-*' -D previous; then
    echo "::warning::No previous OSM bundles available. Fetching from Geofabrik."
    return
  fi
  if ! (
    cd previous &&
    valid_index osm-inputs/geofabrik.json &&
    jq -er 'to_entries[] | if (.value | test("^[a-f0-9]{32}$")) then . else error("bad digest") end |
      .value + "  " + (.key | split("/") | last)' osm-inputs/md5.json > sums &&
    mkdir checked &&
    mv osm-[0-5]/*.osm.pbf checked/ &&
    cd checked &&
    [[ $(wc -l < ../sums) == $(find . -type f | wc -l) ]] &&
    md5sum --check --strict ../sums &&
    mv ../osm-inputs/geofabrik.json .
  ); then
    echo "::warning::Incomplete OSM bundles from $run. Fetching from Geofabrik."
    return
  fi
  mkdir -p .maps/osm
  mv previous/checked/* .maps/osm/
}

index() {
  local cached=.maps/osm/geofabrik.json
  mkdir -p .maps/osm
  if curl -fsSL --retry 7 --retry-all-errors --connect-timeout 15 --max-time 60 \
      -o geofabrik.json.new https://download.geofabrik.de/index-v1.json && valid_index geofabrik.json.new; then
    mv geofabrik.json.new "$cached"
  elif [[ -s $cached ]] && valid_index "$cached"; then
    echo "::warning::Could not download Geofabrik index; using cached copy"
    echo "complete=false" >> "$GITHUB_OUTPUT"
  else
    echo "::error::Could not download Geofabrik index and no valid cached copy exists"
    exit 1
  fi
  cp "$cached" geofabrik.json
}

prepare() {
  local url file cached latest
  mkdir -p .maps/osm
  while read -r url; do
    file=".maps/osm/${url##*/}"
    cached=
    if [[ -f $file ]]; then cached=$(md5sum < "$file" | cut -d' ' -f1); fi
    if [[ -z $cached || $REFRESH == true ]]; then
      latest=$(checksum "$url") || latest=
      if [[ -z $latest || $latest != "$cached" ]]; then
        if [[ -n $latest ]] &&
          curl -fsSL --connect-timeout 10 --retry 4 --retry-all-errors -o new.pbf "$url" &&
          echo "$latest  new.pbf" | md5sum --check --status; then
          mv new.pbf "$file"
          cached=$latest
        else
          echo "::warning::Could not refresh $url" >&2
          [[ -n $cached ]] || return 1
          echo "complete=false" >> "$GITHUB_OUTPUT"
        fi
      fi
    fi
    echo "$url $cached"
  done < extracts.txt > md5.txt
  jq -Rn '[inputs | split(" ") | {(.[0]): .[1]}] | add // {}' md5.txt > md5.json
}

# Upload each checked file once. Six artifact slots cover today's six
# extracts. Additional ones share slots, without a limit on border regions.
bundle() {
  local slot url
  jq -er '.extracts | to_entries[] | [(.key % 6), .value.url] | @tsv' world/plan.json > slots
  while read -r slot url; do
    mkdir -p "osm-$slot"
    ln ".maps/osm/${url##*/}" "osm-$slot/"
  done < slots
  jq -ce '
    (.extracts | to_entries | map({key: .value.url, value: (.key % 6)}) | from_entries) as $slots |
    (.regions | map({key: .id, value: (.osm_urls | map(. as $url | $slots[$url] // error($url)) | unique | join(""))}) | from_entries) as $regions |
    [.jobs[] | {region: ., pattern: ("osm-[" + ($regions[split("@")[0]] // error(.)) + "]")}]
  ' world/plan.json
}

case "$1" in
  recover) recover ;;
  index) index ;;
  bundle) bundle ;;
  follow) follow ;;
  probe) probe ;;
  prepare) prepare ;;
  *) exit 2 ;;
esac
