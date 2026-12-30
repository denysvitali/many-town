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
