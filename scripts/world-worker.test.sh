#!/usr/bin/env bash
set -euo pipefail
script=$(realpath "$(dirname "$0")/world-worker.sh")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"

export FSDVIZ_MAP_CACHE="$tmp/.maps"
export GITHUB_STEP_SUMMARY="$tmp/summary"
export MAP_BUILDER="$tmp/map-builder"
export WORKER_ID="worker-01"
export FETCH_PAUSES="0"

mkdir -p "$FSDVIZ_MAP_CACHE"/{osm,terrain,imagery,survey,registers,scanned}
echo old > "$FSDVIZ_MAP_CACHE/scanned/unused.tsv"
touch -d '1 hour ago' "$FSDVIZ_MAP_CACHE/scanned/unused.tsv"
echo pbf > "$FSDVIZ_MAP_CACHE/osm/ch.osm.pbf"
echo dem > "$FSDVIZ_MAP_CACHE/terrain/tile.webp"

cat > "$MAP_BUILDER" <<'BUILDER'
#!/usr/bin/env bash
set -euo pipefail
echo "$*" >> calls
cmd=$1
shift
case "$cmd" in
  fetch)
    mkdir -p "$FSDVIZ_MAP_CACHE"/{photo,scan,regions}
    echo x > "$FSDVIZ_MAP_CACHE/photo/${1//\//-}.png"
    echo new > "$FSDVIZ_MAP_CACHE/scanned/${1//\//-}.tsv"
    [[ $1 != "bad@1/2" ]]
    ;;
  build)
    mkdir -p "$FSDVIZ_MAP_CACHE/maps/channels"
    echo "$1" > "$FSDVIZ_MAP_CACHE/maps/channels/rolling.pb"
    ;;
  validate)
    echo "ok"
    ;;
  prune)
    ;;
  compare)
    job=$1
    dir=$3
    mkdir -p "$dir"
    echo "<html>$job</html>" > "$dir/index.html"
    if [[ $job == "ch-ticino-south@1/8" ]]; then exit 2; fi
    if [[ $job == "ch-ticino-south@2/8" ]]; then exit 1; fi
    ;;
esac
BUILDER
chmod +x "$MAP_BUILDER"

# Partial failure keeps completed tars, drops failed ones, preserves shared caches,
# and clears heavy per-part caches between parts.
export JOBS='["it-roma@1/8","bad@1/2","ch-ticino-south@1/8","ch-ticino-south@2/8"]'
if bash "$script" > log; then exit 1; fi

test -s out/region-it-roma@1-of-8.tar
test ! -e out/region-bad@1-of-2.tar
test -s out/region-ch-ticino-south@1-of-8.tar
test ! -e out/region-ch-ticino-south@2-of-8.tar
test -s paint-review/region-ch-ticino-south@1-of-8/index.html
grep -Fq "Inspect paint-worker-01 (region-ch-ticino-south@1-of-8)" log
grep -Fq "Failed to build bad@1/2" log
grep -Fq "Failed to build ch-ticino-south@2/8" log

# Only parts that worked have a time, and only findings of use are passed on.
grep -Eqx '[0-9]+' out/times/region-it-roma@1-of-8
test ! -e out/times/region-bad@1-of-2
test ! -e out/times/region-ch-ticino-south@2-of-8
test -s out/scanned/it-roma@1-8.tsv
test -s out/scanned/bad@1-2.tsv
test ! -e out/scanned/unused.tsv

# Shared caches survive; heavy per-part caches are cleared.
test -f "$FSDVIZ_MAP_CACHE/osm/ch.osm.pbf"
test -f "$FSDVIZ_MAP_CACHE/terrain/tile.webp"
test ! -e "$FSDVIZ_MAP_CACHE/photo"
test ! -e "$FSDVIZ_MAP_CACHE/scan"
test ! -e "$FSDVIZ_MAP_CACHE/maps"
test ! -e "$FSDVIZ_MAP_CACHE/regions"

# Clean batch succeeds with exit 0.
rm -rf out paint-review calls log
export JOBS='["it-firenze","it-trieste"]'
bash "$script" > log
test -s out/region-it-firenze.tar
test -s out/region-it-trieste.tar
