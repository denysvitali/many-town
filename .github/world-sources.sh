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

# A refresh stages only changed files. If any source is unavailable, retry
# the whole plan with the last published index and checksums.
prepare() {
  local url cached latest
  mkdir -p inputs || return 1
  if [[ $REFRESH == true ]] || ! "$MANY" extracts pkgs geofabrik.json > extracts.txt; then
    # A newly contributed area can lie outside the published index.
    curl -fsSL --retry 3 --retry-all-errors --connect-timeout 15 --max-time 60 \
      -o geofabrik.json.new https://download.geofabrik.de/index-v1.json &&
      jq -e '.features | type == "array" and length > 0' geofabrik.json.new >/dev/null &&
      mv geofabrik.json.new geofabrik.json &&
      "$MANY" extracts pkgs geofabrik.json > extracts.txt || return 1
  fi
  while read -r url; do
    cached=$(jq -r --arg url "$url" '.[$url] // empty' previous.json) || return 1
    latest=$cached
    if [[ -z $cached || $REFRESH == true ]]; then
      latest=$(checksum "$url") || { echo "Could not check $url" >&2; return 1; }
      if [[ $latest != "$cached" ]]; then
        curl -fsSL --connect-timeout 10 --retry 4 --retry-all-errors -o new.pbf "$url" &&
          echo "$latest  new.pbf" | md5sum --check --status &&
          mv new.pbf "inputs/${url##*/}" || { echo "Could not verify $url" >&2; return 1; }
      fi
    fi
    echo "$url $latest"
  done < extracts.txt > md5.txt
  jq -Rn '[inputs | split(" ") | {(.[0]): .[1]}] | add // {}' md5.txt > md5.json
}

plan() {
  cp geofabrik.json original.json
  if ! prepare; then
    [[ $REFRESH == true ]] || return 1
    echo "::warning::Geofabrik refresh failed. Using the previous OSM generation." >&2
    echo "complete=false" >> "$GITHUB_OUTPUT"
    mv original.json geofabrik.json
    mv inputs discarded
    REFRESH=false prepare
  fi
  cp md5.json geofabrik.json inputs/
}

# A workspace lockfile change can be confined to the website. Compare the
# compiled builder and the actual plan, including overlays and model geometry,
# but not how its parts are shared out, which follows the time each took.
# Only a complete publication records a match for its exact rolling channel.
fingerprint() {
  local key channel
  key=$(
    {
      sha256sum target/release/map-builder towns.json md5.json scripts/{world-worker.sh,maps-release.sh,osm-release.mjs} .github/workflows/world.yml &&
      jq -cS 'del(.workers)' world/plan.json &&
      find world assets/landscape regions -type f ! -path world/plan.json -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum
    } | sha256sum
  )
  key=${key%% *}
  echo "fingerprint=$key" >> "$GITHUB_OUTPUT"
  # Dispatches also refresh surveys and imagery without local version stamps.
  [[ $GITHUB_EVENT_NAME == push ]] || return 0
  if gh release download maps -p osm.json -p rolling.fsdmap -D live &&
     channel=$(sha256sum live/rolling.fsdmap) &&
     jq -e --arg key "$key" --arg channel "${channel%% *}" \
       '.fingerprint == $key and .channel == $channel' live/osm.json >/dev/null; then
    echo "unchanged=true" >> "$GITHUB_OUTPUT"
    echo "The live map already matches this plan. Skipping region builds and publication." >> "$GITHUB_STEP_SUMMARY"
  fi
}

case "$1" in
  fingerprint) fingerprint ;;
  follow) follow ;;
  probe) probe ;;
  prepare) plan ;;
  *) exit 2 ;;
esac
