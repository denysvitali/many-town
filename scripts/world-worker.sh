#!/usr/bin/env bash
# Runs one batched worker of world.yml: builds each planned region part in
# JOBS, reuses shared OSM/terrain/register caches across parts, clears heavy
# per-part caches between parts, and keeps completed tars on partial failure.
# Beside the tars it leaves the seconds each part took, for the next plan, and
# the findings of laser scans that were of use, for the next build.
set -euo pipefail

MAP_BUILDER=${MAP_BUILDER:-bin/map-builder}
CACHE=${FSDVIZ_MAP_CACHE:-$PWD/.maps}
SUMMARY=${GITHUB_STEP_SUMMARY:-/dev/null}
WORKER_ID=${WORKER_ID:-worker}
FETCH_PAUSES=${FETCH_PAUSES:-60 300 0}

mapfile -t jobs < <(jq -er '.[]' <<< "$JOBS")
if (( ! ${#jobs[@]} )); then
  echo "::error::Worker $WORKER_ID received no jobs"
  exit 1
fi

mkdir -p out/times out/scanned
touch started

fetch_one() {
  local job=$1 pause
  for pause in $FETCH_PAUSES; do
    if "$MAP_BUILDER" fetch "$job" 2>&1 | sed -u "s|^Without |::warning title=$job::&|"; then
      return 0
    fi
    if [ "$pause" -gt 0 ]; then
      sleep "$pause"
    fi
  done
  return 1
}

failed=()
for job in "${jobs[@]}"; do
  echo "::group::$job"
  begun=$SECONDS
  ok=true
  name="region-${job//\//-of-}"
  if fetch_one "$job" \
    && "$MAP_BUILDER" build "$job" \
    && "$MAP_BUILDER" validate | tee -a "$SUMMARY" \
    && "$MAP_BUILDER" prune 1 \
    && tar -C "$CACHE" -cf "out/$name.tar" maps; then
    if [[ $job == ch-ticino-south || $job == ch-ticino-south@* ]]; then
      # Cassarate, a nearby arrow, LAC, Manno and Melide. Each part
      # compares only its own sites, before the photo cache is dropped.
      status=0
      "$MAP_BUILDER" compare "$job" --to "paint-review/$name" \
        46.00594,8.96106,76 46.00584,8.96084,18 46.006195,8.961078,9 \
        46.0059234,8.961315,10 46.005955,8.96104,10 46.005888,8.960930,10 \
        46.005924,8.961202,30 46.006105,8.961145,20 \
        45.998775,8.948725,50 46.03154,8.92222,72 45.95354,8.95838,100 \
        | tee -a "$SUMMARY" || status=$?
      if [ "$status" = 2 ]; then
        echo "::warning title=Road marking differences::Inspect paint-$WORKER_ID ($name) for aerial overlays and coordinates"
      elif [ "$status" != 0 ]; then
        rm -f "out/$name.tar"
        ok=false
      fi
    fi
  else
    rm -f "out/$name.tar"
    ok=false
  fi

  if $ok; then
    echo $((SECONDS - begun)) > "out/times/$name"
  else
    echo "::error title=$job::Failed to build $job"
    failed+=("$job")
  fi

  # Free per-part caches and outputs so disk stays bounded while preserving
  # shared OSM extracts, terrain/imagery tiles, surveys and registers.
  rm -rf "$CACHE/maps" "$CACHE/built" "$CACHE/photo" "$CACHE/scan" "$CACHE/regions"
  echo "::endgroup::"
done

if [[ -d $CACHE/scanned ]]; then
  find "$CACHE/scanned" -name '*.tsv' -newer started -exec cp -t out/scanned {} +
fi

if ((${#failed[@]})); then
  echo "::error::Worker $WORKER_ID failed for: ${failed[*]}"
  exit 1
fi
