#!/usr/bin/env bash
# Run by world.yml beside the map-builder binary. Only the channel moves.
# An inventory named by the channel lets the next build retrieve both
# snapshots without also downloading abandoned uploads.
set -euo pipefail
shopt -s nullglob

head=rolling.fsdmap
inventory() {
  local sum
  sum=$(sha256sum "$1/$head")
  echo "archive-v1-${sum%% *}.sha256"
}

restore() {
  if ! gh release view maps >/dev/null 2>&1; then
    gh release create maps --prerelease --title "Map snapshots" --notes "Built by world.yml. See docs/build.md."
    return
  fi
  mkdir before
  if ! gh release download maps -p "$head" -D before; then
    # First migration only. Never roll back silently after a failed download.
    gh release view maps --json assets --jq '.assets[].name' > names
    if grep -qxF "$head" names; then exit 1; fi
    gh release download maps -p maps.tar
    tar -xf maps.tar
    rm maps.tar
    # An interrupted first migration may already have uploaded its
    # inventory. A later inventory belongs to another channel: stop.
    local first
    first=$(sha256sum maps/channels/rolling.pb)
    if grep '^archive-v1-' names | grep -vxF "archive-v1-${first%% *}.sha256"; then exit 1; fi
    return
  fi
  local list digest file
  local -a patterns=()
  list=$(inventory before)
  gh release download maps -p "$list" -D before
  while read -r digest file; do
    [[ "$digest" =~ ^[0-9a-f]{64}$ && "$file" =~ ^(snapshot-[0-9a-f]{20}\.pb|tiles-v1-[0-9a-f]{64}-[0-9]+\.zst|regions-v1-[0-9a-f]{20}-[0-9]+\.zst)$ ]]
    patterns+=(-p "$file")
  done < "before/$list"
  test "${#patterns[@]}" -gt 0
  gh release download maps "${patterns[@]}" -D before
  (cd before && sha256sum --strict --quiet -c "$list")
  ./map-builder unpack before --store maps
  rm -- before/*.pb before/*.zst
}

# Use the public URL, including the redirect the car follows. A 200, even
# from a host advertising Accept-Ranges, must fail before reading the pack.
probe() {
  local asset=$1 size start end status
  size=$(stat -c %s "$asset")
  start=$((size / 2))
  end=$((start + 63 < size ? start + 63 : size - 1))
  status=$(curl -fsSL --retry 4 --max-filesize 64 -H 'Accept-Encoding: identity' \
    --range "$start-$end" -D headers -o sample -w '%{http_code}' \
    "https://github.com/$GH_REPO/releases/download/maps/${asset##*/}")
  test "$status" = 206
  grep -Eiq "^content-range: bytes $start-$end/${size}[[:space:]]*$" headers
  cmp sample <(dd if="$asset" bs=1 skip="$start" count=$((end - start + 1)) status=none)
}

# An error deleting a retired asset can also mean GitHub lost the reply
# after deleting it. Recheck the release before retrying just that asset.
retire() {
  local endpoint=$1 name=$2 delay
  for delay in 2 8 0; do
    if gh release delete-asset maps "$name" --yes; then return 0; fi
    if gh api --paginate "$endpoint" --jq '.[].name' > remaining &&
       grep -qxF "$head" remaining && ! grep -qxF "$name" remaining; then
      return 0
    fi
    if ((delay)); then sleep "$delay"; fi
  done
  echo "::error::Published the map but could not retire $name"
  return 1
}

publish() {
  ./map-builder pack --store maps --to release
  local list id file digest count old
  local -a upload=()
  list=$(inventory release)
  (cd release && sha256sum -- snapshot-*.pb *.zst > "$list")
  id=$(gh api "repos/$GH_REPO/releases/tags/maps" --jq .id)
  local endpoint="repos/$GH_REPO/releases/$id/assets?per_page=100"
  gh api --paginate "$endpoint" --jq '.[] | [.name, .digest] | @tsv' > existing
  (cd release && cat "$list" && sha256sum "$list") > wanted
  while read -r digest file; do
    if grep -qF "$file"$'\t' existing; then
      grep -qxF "$file"$'\t'"sha256:$digest" existing || { echo "Conflicting release asset $file"; exit 1; }
    else
      upload+=("release/$file")
    fi
  done < wanted
  count=$(wc -l < existing)
  grep -qF "$head"$'\t' existing || ((++count))
  ((count + ${#upload[@]} <= 1000)) || { echo "::error::Too many release assets"; exit 1; }
  if ((${#upload[@]})); then
    gh release upload maps "${upload[@]}"
    gh api --paginate "$endpoint" --jq '.[] | [.name, .digest] | @tsv' > uploaded
    while read -r digest file; do
      grep -qxF "$file"$'\t'"sha256:$digest" uploaded || { echo "Failed to verify $file"; exit 1; }
    done < wanted
  fi
  # Check the largest pack, including bytes far from its beginning.
  local packs=(release/tiles-v1-*.zst)
  if ((${#packs[@]})); then
    probe "$(du -b "${packs[@]}" | sort -nr | sed -n '1s/^[0-9]*[[:space:]]*//p')"
  fi
  if ! cmp -s "release/$head" "before/$head"; then
    if ! gh release upload maps "release/$head" --clobber; then
      if test -f "before/$head"; then gh release upload maps "before/$head" --clobber; fi
      exit 1
    fi
  fi
  du -sh release | tee -a "$GITHUB_STEP_SUMMARY"
  # Retire the former Pages download only after publishing the verified packs.
  if grep -qF site.tar$'\t' existing; then
    retire "$endpoint" site.tar
  fi
  # Same retention as prune 2. Only retire assets from our verified prior
  # inventory, never unrelated assets or anything still used by a rollback.
  if test -f "before/$head"; then
    old=$(inventory before)
    if [[ "$old" != "$list" ]]; then
      while read -r digest file; do
        if ! test -f "release/$file"; then retire "$endpoint" "$file"; fi
      done < "before/$old"
      retire "$endpoint" "$old"
    fi
  fi
}

# merge replaces a whole region on seeing its first part. Only hand it
# regions with every planned artifact, each uploaded after validation.
merge() {
  local job region file complete=true line existing
  local -a stores=() drop=() retired=()
  local -A missing=() planned=()
  jq -er '.[]' <<< "$JOBS" > jobs
  while read -r job; do
    region=${job%@*}
    planned[$region]=1
    if [[ ! -s in/region-${job//\//-of-}.tar ]]; then
      echo "::warning::Missing $job. Leaving $region unchanged."
      echo "- Missing $job. Leaving $region unchanged." >> "$GITHUB_STEP_SUMMARY"
      missing[$region]=1
      complete=false
    fi
  done < jobs
  while read -r job; do
    region=${job%@*}
    if [[ -n ${missing[$region]:-} ]]; then continue; fi
    file=in/region-${job//\//-of-}
    mkdir "$file"
    tar -C "$file" -xf "$file.tar"
    rm "$file.tar"
    stores+=("$file/maps")
  done < jobs
  if (( ! ${#stores[@]} )); then echo "::error::No complete regions"; exit 1; fi

  # On a complete world build, retire any region that is no longer planned
  # (for instance when old per-cluster regions fold into extract profiles).
  if [[ $complete == true && -f maps/channels/rolling.pb ]]; then
    while IFS= read -r line; do
      if [[ $line =~ ^([a-z0-9-]+)[[:space:]]\( ]]; then
        existing=${BASH_REMATCH[1]}
        if [[ -z ${planned[$existing]:-} ]]; then
          retired+=("$existing")
        fi
      fi
    done < <(./map-builder inspect --store maps)
    if ((${#retired[@]})); then
      echo "Retiring obsolete regions: ${retired[*]}" | tee -a "$GITHUB_STEP_SUMMARY"
      drop=(--drop "${retired[*]}")
    fi
  fi

  # Immutable objects and atomically replaced channels make hard links safe.
  if [[ -f maps/channels/rolling.pb ]]; then cp -al maps previous; fi
  ./map-builder merge "${stores[@]}" "${drop[@]}" --store maps | tee -a "$GITHUB_STEP_SUMMARY"
  if [[ -d previous ]]; then
    ./map-builder diff previous --store maps | tail -1 | tee -a "$GITHUB_STEP_SUMMARY"
    rm -r previous
  fi
  ./map-builder prune 2 --store maps
  ./map-builder validate --store maps
  echo "complete=$complete" >> "$GITHUB_OUTPUT"
}

case "${1:-}" in
  merge) merge ;;
  restore) restore ;;
  publish) publish ;;
  *) exit 2 ;;
esac
