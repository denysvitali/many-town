#!/usr/bin/env bash
set -euo pipefail
script=$(realpath "$(dirname "$0")/world-sources.sh")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
# Expected warnings from failure cases should not annotate CI.
exec 2> errors
trap 'sed "s|^|test output |" errors' ERR
export GITHUB_OUTPUT="$tmp/output" REFRESH=true
url=https://download.geofabrik.de/europe/switzerland-latest.osm.pbf
file=inputs/${url##*/}
export MANY=many fixture_url="$url"
many() { echo "$fixture_url"; }
export -f many
echo '{}' > previous.json
echo '{"features":[{"original":true}]}' > geofabrik.json

# Simulate a new edition appearing between checksum and download.
curl() {
  echo "${!#}" >> requests
  case "${!#}" in
    *.json) echo '{"features":[{"new":true}]}' > geofabrik.json.new ;;
    *.md5) [[ -f upstream ]] && md5sum upstream ;;
    *.pbf) cp download new.pbf ;;
    *) return 1 ;;
  esac
}
export -f curl
probe() {
  jq -n --slurpfile extracts md5.json --argjson days "$1" \
    '{refreshed: ((now | floor) - $days*86400), extracts: $extracts[0]}' > osm.json
  [[ $(bash "$script" probe) == "$2" ]]
}

echo first > upstream
cp upstream download
bash "$script" prepare
cmp upstream "$file"
cp md5.json previous.json
rm -r inputs
: > requests
REFRESH=false bash "$script" prepare
probe 6 false
[[ ! -s requests && ! -e $file ]]
probe 7 false
bash "$script" prepare
[[ ! -e $file ]]
[[ $(grep -cF "$url.md5" requests) == 2 ]]

echo second > upstream
probe 7 true
echo '{"features":[{"original":true}]}' > geofabrik.json
bash "$script" prepare
cmp previous.json md5.json
jq -e '.features[0].original' inputs/geofabrik.json >/dev/null
[[ ! -e $file ]]
grep -qx complete=false output
rm -r discarded
cp upstream download
bash "$script" prepare
cmp upstream "$file"
probe 7 false
probe 28 true

rm upstream
probe 8 false
bash "$script" prepare
cmp previous.json md5.json
echo '{}' > previous.json
if REFRESH=false bash "$script" prepare; then echo "Accepted a missing extract"; exit 1; fi

# A new branch tip alone should not start a build. Pinned towns stay pinned.
cat > towns.json <<'JSON'
[{"id":"pin","commit":"fixed"},
 {"id":"ch","repository":"https://github.com/owner/ch","branch":"main","commit":"old"}]
JSON
git() { printf 'new\trefs/heads/main\n'; }
gh() {
  case "$1" in
    release) return 0 ;;
    api)
      local commit=${2##*/} models=original
      [[ $MODELS != unavailable ]] || return 1
      if [[ $commit == new ]]; then models=$MODELS; fi
      jq -n --arg commit "$commit" --arg models "$models" \
        '{truncated:false,tree:[{path:"README",sha:$commit},{path:"models",sha:$models}]}'
      ;;
    workflow) echo "$*" >> dispatches ;;
    *) return 1 ;;
  esac
}
export -f git gh
export CHECK_OSM=false MODELS=original
bash "$script" follow
[[ ! -e dispatches ]]
export MODELS=changed
bash "$script" follow
grep -qx 'workflow run world.yml --ref main -f refresh=false' dispatches
probe 28 true
CHECK_OSM=true bash "$script" follow
[[ $(wc -l < dispatches) == 2 ]]
grep -qx 'workflow run world.yml --ref main -f refresh=true' dispatches
MODELS=original CHECK_OSM=true bash "$script" follow
[[ $(wc -l < dispatches) == 3 ]]
MODELS=unavailable bash "$script" follow
[[ $(wc -l < dispatches) == 4 ]]

# Only an exact match with a complete, still-live build can skip the matrix.
export GITHUB_STEP_SUMMARY="$tmp/summary" GITHUB_EVENT_NAME=push
mkdir -p target/release world/assets regions assets/landscape scripts .github/workflows maps
touch target/release/map-builder scripts/{world-worker.sh,maps-release.sh,osm-release.mjs} .github/workflows/world.yml
echo geometry > world/assets/model.obj
echo '{"jobs":["a"],"workers":[["a"]]}' > world/plan.json
gh() {
  [[ $* == 'release download maps -p osm.json -p rolling.fsdmap -D live' ]] || return 1
  mkdir live && cp maps/{osm.json,rolling.fsdmap} live/
}
export -f gh
check_build() {
  rm -rf live
  : > "$GITHUB_OUTPUT"
  bash "$script" fingerprint
  grep -Eq '^fingerprint=[a-f0-9]{64}$' "$GITHUB_OUTPUT"
  if grep -qx unchanged=true "$GITHUB_OUTPUT"; then
    [[ $1 == skip ]]
  else
    [[ $1 == build ]]
  fi
}
echo version1 > maps/rolling.fsdmap
echo '{}' > maps/osm.json
check_build build
key=$(cut -d= -f2 "$GITHUB_OUTPUT")
channel=$(sha256sum maps/rolling.fsdmap)
jq -n --arg fingerprint "$key" --arg channel "${channel%% *}" '{fingerprint:$fingerprint, channel:$channel}' > maps/osm.json
check_build skip
GITHUB_EVENT_NAME=workflow_dispatch check_build build
echo version2 > maps/rolling.fsdmap
check_build build
echo version1 > maps/rolling.fsdmap
echo change >> world/assets/model.obj
check_build build
echo geometry > world/assets/model.obj
check_build skip
echo '{"jobs":["a"],"workers":[[],["a"]]}' > world/plan.json
check_build skip
echo '{"jobs":["b"],"workers":[["a"]]}' > world/plan.json
check_build build
echo '{"jobs":["a"],"workers":[["a"]]}' > world/plan.json
echo change >> target/release/map-builder
check_build build
