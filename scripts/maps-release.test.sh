#!/usr/bin/env bash
set -euo pipefail
script=$(realpath "$(dirname "$0")/maps-release.sh")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export GITHUB_OUTPUT="$tmp/output" GITHUB_STEP_SUMMARY="$tmp/summary"
mkdir -p maps/channels in
touch maps/channels/rolling.pb
cat > map-builder <<'BUILDER'
#!/usr/bin/env bash
echo "$*" >> calls
BUILDER
chmod +x map-builder

# A failed final part must also exclude the first part, even if downloaded first.
export JOBS='["a@1/2","a@2/2","b@1/2","b@2/2","c"]'
for job in a@1-of-2 b@1-of-2 b@2-of-2 c unrelated; do
  tar -cf "in/region-$job.tar" maps
done
bash "$script" merge > log
grep -Fxq 'merge in/region-b@1-of-2/maps in/region-b@2-of-2/maps in/region-c/maps --store maps' calls
grep -Fxq 'validate --store maps' calls
grep -Fxq 'complete=false' output
grep -Fq "Missing a@2/2. Leaving a unchanged." summary

rm calls output
export JOBS='["a@1/2","a@2/2"]'
if bash "$script" merge > failure; then exit 1; fi
grep -q "No complete regions" failure
[[ ! -e calls && ! -e output ]]

tar -cf in/region-a@2-of-2.tar maps
bash "$script" merge > log
grep -Fxq 'merge in/region-a@1-of-2/maps in/region-a@2-of-2/maps --store maps' calls
grep -Fxq 'complete=true' output

# Complete builds retire regions no longer in JOBS; partial builds keep them.
cat > map-builder <<'BUILDER'
#!/usr/bin/env bash
echo "$*" >> calls
if [[ $1 == inspect ]]; then
  cat <<'EOF'
rolling → 0123456789abcdef0123
a (Alpha) at 47.0000, 8.0000
it-motorways-1 (Motorways) at 45.0000, 9.0000
it-motorways-2 (Motorways) at 44.0000, 10.0000
  osm-it 1 · OSM · ODbL
z14: 10 tiles, 1.00 MB
EOF
fi
BUILDER
chmod +x map-builder
rm -rf in/* calls output
export JOBS='["a","b"]'
tar -cf in/region-a.tar maps
bash "$script" merge > log
grep -Fxq 'merge in/region-a/maps --store maps' calls
grep -Fxq 'complete=false' output

rm -rf in/* calls output
tar -cf in/region-a.tar maps
tar -cf in/region-b.tar maps
bash "$script" merge > log
grep -Fxq 'merge in/region-a/maps in/region-b/maps --drop it-motorways-1 it-motorways-2 --store maps' calls
grep -Fxq 'complete=true' output

# The channel is live by the time we retire old packs. GitHub can return
# an error either before or after it has actually deleted an asset.
export PATH="$tmp:$PATH" GH_REPO=owner/repo
mkdir release before
echo old >before/rolling.fsdmap
echo new >release/rolling.fsdmap
touch release/snapshot-00000000000000000000.pb release/regions-v1-00000000000000000000-0.zst
old=$(sha256sum before/rolling.fsdmap)
export OLD="archive-v1-${old%% *}.sha256"
export PACK=regions-v1-11111111111111111111-0.zst
(cd release && sha256sum regions-*.zst) >"before/$OLD"
printf '%064d  %s\n' 0 "$PACK" >>"before/$OLD"
cat > gh <<'GITHUB'
#!/usr/bin/env bash
set -eu
case "$*" in
  "api repos/owner/repo/releases/tags/maps --jq .id") echo 1 ;;
  "api --paginate repos/owner/repo/releases/1/assets?per_page=100 --jq .[].name")
    echo rolling.fsdmap
    if [[ $MODE != gone ]]; then echo "$PACK"; fi ;;
  "api --paginate "*)
    while read -r hash file; do printf '%s\tsha256:%s\n' "$file" "$hash"; done < <(cd release && sha256sum snapshot-*.pb *.zst *.sha256) ;;
  "release upload maps release/rolling.fsdmap --clobber") echo publish >> actions ;;
  "release delete-asset maps $PACK --yes")
    echo delete >> actions
    [[ $MODE == retry && $(grep -c delete actions) -gt 1 ]] ;;
  "release delete-asset maps $OLD --yes") echo inventory >> actions ;;
  *) echo "Unexpected gh command: $*" >&2; exit 1 ;;
esac
GITHUB
printf '#!/usr/bin/env bash\nexit 0\n' > sleep
chmod +x gh sleep
for mode in retry gone; do
  : > actions
  MODE=$mode bash "$script" publish
  expected=(publish delete)
  if [[ $mode == retry ]]; then expected+=(delete); fi
  diff -u <(printf '%s\n' "${expected[@]}" inventory) actions
done
: > actions
if MODE=broken bash "$script" publish >failure; then exit 1; fi
grep -Fq "could not retire $PACK" failure
diff -u <(printf '%s\n' publish delete delete delete) actions
