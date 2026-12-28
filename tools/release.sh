#!/bin/bash
# Publish the version in VERSION if it is new: run by build.yml after the tests,
# with the built files under out/. Says what it did, or why there was nothing to do.
set -euo pipefail
version=$(tr -d ' \r\n' < VERSION)
tag=v$version
if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  echo "::error::VERSION must be X.Y.Z or X.Y.Z-label, not '$version'"; exit 1
fi
if [ "$GITHUB_REF_TYPE" = tag ] && [ "$GITHUB_REF_NAME" != "$tag" ]; then
  echo "::error::the tag is $GITHUB_REF_NAME, but VERSION says $version"; exit 1
fi
app=$(find out -name q2-ipg-emu.zip); demo=$(find out -name Demo.ipg)
unzip -l "$app" | grep '\.ipg-emu/q2-ipg-emu$' > /dev/null
test -s "$demo"
case "$tag" in *-*) kind=(--prerelease --latest=false) ;; *) kind=(--prerelease=false --latest) ;; esac
title="iPod Games $version"

# Only "not found" means it is new; any other trouble stops here.
if ! at=$(gh api "repos/$GH_REPO/commits/tags/$tag" --jq .sha 2> /tmp/why); then
  if ! grep -qE 'HTTP (404|422)' /tmp/why; then cat /tmp/why; exit 1; fi
  gh release create "$tag" "$app" "$demo" --target "$GITHUB_SHA" --title "$title" --notes-file RELEASE_NOTES.md "${kind[@]}"
  echo "::notice::Released $tag"; exit 0
fi
if [ "$at" != "$GITHUB_SHA" ]; then echo "$tag is already released: nothing to publish"; exit 0; fi

# The tag is this commit: made on the website or by hand, or an earlier run of this
# stopped half way. Add what is missing; a published file is never replaced.
if ! gh release view "$tag" > /dev/null 2>&1; then
  gh release create "$tag" "$app" "$demo" --verify-tag --title "$title" --notes-file RELEASE_NOTES.md "${kind[@]}"
  echo "::notice::Released $tag"; exit 0
fi
have=$(gh release view "$tag" --json assets --jq '.assets[].name')
for f in "$app" "$demo"; do
  if grep -Fxq "$(basename "$f")" <<< "$have"; then echo "$(basename "$f") is there already"; else gh release upload "$tag" "$f"; fi
done
gh release edit "$tag" --title "$title" --notes-file RELEASE_NOTES.md "${kind[@]}"
echo "::notice::Filled in $tag"
