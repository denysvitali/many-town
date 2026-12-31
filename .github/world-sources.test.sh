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
file=.maps/osm/${url##*/}
echo "$url" > extracts.txt

# Simulate a new edition appearing between checksum and download.
curl() {
  echo "${!#}" >> requests
  case "${!#}" in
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
cp md5.json original
: > requests
REFRESH=false bash "$script" prepare
probe 6 false
[[ ! -s requests ]]
probe 7 false
bash "$script" prepare
[[ $(cat requests) == "$url.md5"$'\n'"$url.md5" ]]

echo second > upstream
probe 7 true
bash "$script" prepare
cmp original md5.json
cmp download "$file"
grep -qx complete=false output
cp upstream download
bash "$script" prepare
cmp upstream "$file"
probe 7 false
probe 28 true

rm upstream
probe 8 false
bash "$script" prepare
cmp download "$file"
rm "$file"
if bash "$script" prepare; then echo "Accepted a missing extract"; exit 1; fi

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

# One download per extract, including a border split into jobs. A seventh
# extract shares a slot with the first, without losing either file.
mkdir world
for name in a b c d e f g; do
  echo "$name" > ".maps/osm/$name.osm.pbf"
done
jq -n '{
  extracts: (["a","b","c","d","e","f","g"] | map({url: ("https://example.org/" + . + ".osm.pbf")})),
  jobs: ["one", "border@1/2", "border@2/2"]
} | .regions = [{id: "one", osm_urls: [.extracts[3].url]},
                {id: "border", osm_urls: [.extracts[6,1,0].url]}]' > world/plan.json
bash "$script" bundle > matrix
jq -e 'map(.pattern) == ["osm-[3]", "osm-[01]", "osm-[01]"] and
       map(.region) == ["one", "border@1/2", "border@2/2"]' matrix >/dev/null
cmp osm-0/a.osm.pbf .maps/osm/a.osm.pbf
cmp osm-0/g.osm.pbf .maps/osm/g.osm.pbf
cmp osm-1/b.osm.pbf .maps/osm/b.osm.pbf

# An evicted cache and an unreachable index can coincide. Only a complete
# set from a main build can seed the cache, even after a failed plan.
mkdir recovery
cd recovery
export GITHUB_RUN_ID=12 GITHUB_REPOSITORY=test/maps
gh() {
  case "$1 $2" in
    'run list') printf '12\n11\n10\n' ;;
    'api '*) printf '13\n10\n' ;;
    'run download')
      [[ $3 == 10 ]] || return 1
      mkdir -p previous/{osm-inputs,osm-0}
      echo '{"features":[{}]}' > previous/osm-inputs/geofabrik.json
      echo sample > previous/osm-0/a.osm.pbf
      jq -n --arg md5 "$(md5sum previous/osm-0/a.osm.pbf | cut -d' ' -f1)" \
        '{"https://download.geofabrik.de/a.osm.pbf":$md5}' > previous/osm-inputs/md5.json
      if [[ ${BROKEN:-} ]]; then echo broken > previous/osm-0/a.osm.pbf; fi ;;
    *) return 1 ;;
  esac
}
curl() { return 7; }
export -f gh curl
if bash "$script" index >&2; then echo "Accepted a missing index"; exit 1; fi
BROKEN=true bash "$script" recover >&2
[[ ! -f .maps/osm/a.osm.pbf ]]
rm -r previous
bash "$script" recover
grep -qx sample .maps/osm/a.osm.pbf
: > "$GITHUB_OUTPUT"
bash "$script" index >&2
grep -qx complete=false "$GITHUB_OUTPUT"
cmp geofabrik.json .maps/osm/geofabrik.json

# A combined artifact also contains overlays, which belong to the old plan.
mkdir legacy
cd legacy
gh() {
  case "$1 $2" in
    'run list') echo 9 ;;
    'api '*name=world) echo 9 ;;
    'run download')
      [[ $3 == 9 && $5 == world ]] || return 1
      mkdir -p previous/world/osm
      echo overlay > previous/world/osm/overlay-town.osm.pbf
      echo sample > previous/world/osm/example-latest.osm.pbf
      jq -n --arg md5 "$(md5sum previous/world/osm/example-latest.osm.pbf | cut -d' ' -f1)" \
        '{extracts:[{url:"https://download.geofabrik.de/example-latest.osm.pbf",md5:$md5}]}' > previous/world/plan.json ;;
  esac
}
export -f gh
bash "$script" recover
grep -qx sample .maps/osm/example-latest.osm.pbf
[[ ! -e .maps/osm/overlay-town.osm.pbf ]]
