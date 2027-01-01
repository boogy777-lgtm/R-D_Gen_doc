#!/usr/bin/env bash
# Publish the verified portable kit and its individual files.
set -euo pipefail
repo="$GITHUB_REPOSITORY"
run="$GITHUB_RUN_ID"
flags=()
stable=""
if [[ $GITHUB_REF == refs/tags/v* ]]; then
  tag=${GITHUB_REF#refs/tags/}
  flags+=(--verify-tag)
else
  requested=$(git log -1 --format=%B "$GITHUB_SHA" | sed -n 's/^RDGen-Run: \([0-9][0-9]*\)$/\1/p')
  stable=$(git log -1 --format=%B "$GITHUB_SHA" | sed -n 's/^RDGen-Release: \(stable\)$/\1/p')
  if [[ -n $requested ]]; then
    # An explicit release can reuse the tested PR assets only for the same tree.
    [[ $requested =~ ^[0-9]+$ ]]
    source_sha=$(git rev-parse "$GITHUB_SHA^2")
    [[ $(git rev-parse "$GITHUB_SHA^{tree}") == "$(git rev-parse "$source_sha^{tree}")" ]]
    number=$(gh api "repos/$repo/actions/runs/$requested" |
      jq -er --arg sha "$source_sha" --arg repo "$repo" '
        select(.path == ".github/workflows/rust-migration.yml" and .head_sha == $sha
               and .head_repository.full_name == $repo and .event == "pull_request"
               and .status == "completed" and .conclusion == "success") | .run_number')
    [[ $number =~ ^[0-9]+$ ]]
    run=$requested
    tag="v0.2.0.$number"
    flags+=(--latest)
  elif [[ $stable == stable ]]; then
    tag="v0.2.0.$GITHUB_RUN_NUMBER"
    flags+=(--latest)
  else
    tag="snapshot-$GITHUB_RUN_NUMBER"
    flags+=(--prerelease)
  fi
fi
out="$RUNNER_TEMP/standalone"
check="$RUNNER_TEMP/recheck"
mkdir "$out" "$check"
gh run download "$run" -R "$repo" -n rdgen-standalone-win-x64 -D "$out"
payload=(GenDoc.exe GenDoc_CLI.exe opencode.json README.md THIRD-PARTY-NOTICES.txt)
files=("${payload[@]}" GenDoc-win-x64.zip)
assets=("${files[@]}" SHA256SUMS.txt)
verify() {
  cd "$1"
  diff <(printf '%s\n' "${assets[@]}" | sort) <(find . -mindepth 1 -maxdepth 1 -type f -printf '%f\n' | sort)
  [[ $(wc -l < SHA256SUMS.txt) == ${#files[@]} ]]
  for item in "${files[@]}"; do
    [[ -s $item ]]
    sha256sum "$item" | grep -Fx -f - SHA256SUMS.txt
  done
  diff <(printf '%s\n' "${payload[@]}" | sort) <(unzip -Z1 GenDoc-win-x64.zip | sort)
  for item in "${payload[@]}"; do
    unzip -p GenDoc-win-x64.zip "$item" | cmp - "$item"
  done
}
verify "$out"
if gh release view "$tag" -R "$repo" >/dev/null 2>&1; then
  [[ $(gh api "repos/$repo/commits/$tag" --jq .sha) == "$GITHUB_SHA" ]]
else
  gh release create "$tag" "${assets[@]}" -R "$repo" --target "$GITHUB_SHA" "${flags[@]}" \
    --title "R-D Gen Doc $tag · Windows x64" --notes-file README.md
fi
gh release view "$tag" -R "$repo" --json url,tagName,isDraft,isPrerelease,assets |
  jq -e --argjson count "${#assets[@]}" 'select(.isDraft == false and (.assets | length) == $count)
    | {url,tagName,isPrerelease,files:[.assets[] | {name,size,digest}]}'
if [[ -n ${requested:-} || $stable == stable ]]; then
  # The unversioned download links in README must resolve to this release.
  gh release view -R "$repo" --json tagName,isDraft,isPrerelease |
    jq -e --arg tag "$tag" 'select(.tagName == $tag and (.isDraft or .isPrerelease | not))'
fi
gh release download "$tag" -R "$repo" -D "$check"
verify "$check"
for item in "${assets[@]}"; do cmp "$out/$item" "$check/$item"; done
echo "Verified the published Windows ZIP, both binaries, opencode.json and metadata."
