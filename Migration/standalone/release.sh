#!/usr/bin/env bash
# Publish the exact pair tested by the Rust PR. No rebuild or execution of downloaded files.
set -euo pipefail
run=$(git log -1 --format=%B "$GITHUB_SHA" | sed -n 's/^RDGen-Run: \([0-9][0-9]*\)$/\1/p')
[[ $run =~ ^[0-9]+$ ]]
source_sha=$(git rev-parse "$GITHUB_SHA^2")
[[ $(git rev-parse "$GITHUB_SHA^{tree}") == "$(git rev-parse "$source_sha^{tree}")" ]]
repo="$GITHUB_REPOSITORY"
number=$(gh api "repos/$repo/actions/runs/$run" |
  jq -er --arg sha "$source_sha" --arg repo "$repo" '
    select(.name == "Rust migration" and .head_sha == $sha and .head_repository.full_name == $repo
           and .event == "pull_request" and .status == "completed" and .conclusion == "success")
    | .run_number')
[[ $number =~ ^[0-9]+$ ]]
tag="v0.1.0.$number"
echo "Verified run $run on $source_sha. Publishing $tag at $GITHUB_SHA"
out="$RUNNER_TEMP/standalone"
check="$RUNNER_TEMP/recheck"
mkdir "$out" "$check"
gh run download "$run" -R "$repo" -n rdgen-standalone-win-x64 -D "$out"
assets=(rdgen-desktop.exe rdgen-mcp.exe README.md THIRD-PARTY-NOTICES.txt SHA256SUMS.txt)
verify() {
  cd "$1"
  diff <(printf '%s\n' "${assets[@]}" | sort) <(find . -mindepth 1 -maxdepth 1 -type f -printf '%f\n' | sort)
  [[ $(wc -l < SHA256SUMS.txt) == 4 ]]
  for item in "${assets[@]:0:4}"; do
    [[ -s $item ]]
    sha256sum "$item" | grep -Fx -f - SHA256SUMS.txt
  done
}
verify "$out"
if gh release view "$tag" -R "$repo" >/dev/null 2>&1; then
  [[ $(gh api "repos/$repo/commits/$tag" --jq .sha) == "$GITHUB_SHA" ]]
else
  gh release create "$tag" "${assets[@]}" -R "$repo" --target "$GITHUB_SHA" --latest \
    --title "R-D Gen Doc $tag · Windows x64" --notes-file README.md
fi
gh release view "$tag" -R "$repo" --json url,tagName,isDraft,isPrerelease,assets |
  jq -e 'select(.isDraft == false and .isPrerelease == false and (.assets | length) == 5)
    | {url,tagName,files:[.assets[] | {name,size,digest}]}'
gh release download "$tag" -R "$repo" -D "$check"
verify "$check"
for item in "${assets[@]}"; do cmp "$out/$item" "$check/$item"; done
echo "Verified both published binaries and all three metadata files."
