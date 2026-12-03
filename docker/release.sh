#!/usr/bin/env bash
# Tags a release of the Docker web app image: web-vX.Y.Z.
#
# This fork's versions are its own and never reuse the upstream tag families
# (vX.Y.Z for the v1 script, v2-X.Y.Z for the desktop app, mobile-vX.Y.Z).
# The app version the UI shows always comes from upstream (v2/src-tauri/Cargo.toml).
# Pushing the tag makes .github/workflows/docker.yml publish the image as
# :X.Y.Z, :X.Y, :X, :latest and :app-<app version>, and create a GitHub release.
#
#   docker/release.sh              # next patch: 1.0.0 -> 1.0.1 (first release: 1.0.0)
#   docker/release.sh --minor      # 1.0.1 -> 1.1.0   (e.g. after pulling a new upstream release)
#   docker/release.sh --major      # 1.1.0 -> 2.0.0
#   docker/release.sh --set 1.4.0
#   add --yes to skip the confirmation
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

bump=patch set_version="" yes=0
while [ $# -gt 0 ]; do
  case "$1" in
    --patch) bump=patch ;;
    --minor) bump=minor ;;
    --major) bump=major ;;
    --set) set_version="${2:?--set needs a version}"; shift ;;
    --yes|-y) yes=1 ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

[ -z "$(git status --porcelain)" ] || { echo "Commit or stash your changes first." >&2; exit 1; }
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || { echo "Release from main." >&2; exit 1; }
git fetch --quiet origin main
git fetch --quiet origin 'refs/tags/web-v*:refs/tags/web-v*' 2>/dev/null || true
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || {
  echo "main differs from origin/main; push or pull first." >&2; exit 1; }

latest=$(git tag -l 'web-v*' | grep -E '^web-v[0-9]+\.[0-9]+\.[0-9]+$' | sed 's/^web-v//' | sort -V | tail -1 || true)
if [ -n "$set_version" ]; then
  next="$set_version"
elif [ -z "$latest" ]; then
  next=1.0.0
else
  IFS=. read -r major minor patch <<< "$latest"
  case "$bump" in
    major) next="$((major + 1)).0.0" ;;
    minor) next="$major.$((minor + 1)).0" ;;
    patch) next="$major.$minor.$((patch + 1))" ;;
  esac
fi
[[ "$next" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Not a version: $next" >&2; exit 1; }
if [ -n "$latest" ] && [ "$(printf '%s\n%s\n' "$latest" "$next" | sort -V | tail -1)" != "$next" -o "$latest" = "$next" ]; then
  echo "web-v$next is not newer than web-v$latest." >&2; exit 1
fi

app=$(sed -n 's/^version = "\(.*\)"$/\1/p' v2/src-tauri/Cargo.toml | head -1)
tag="web-v$next"
previous=none
[ -n "$latest" ] && previous="web-v$latest"
echo "Previous release: $previous"
echo "New release:      $tag  (ATV Optimizer $app, commit $(git rev-parse --short HEAD))"
if [ "$yes" -ne 1 ]; then
  read -r -p "Tag and push $tag? [y/N] " answer
  [[ "$answer" =~ ^[Yy]$ ]] || { echo "Nothing tagged."; exit 1; }
fi
git tag -a "$tag" -m "Web $next (ATV Optimizer $app)"
git push origin "$tag"
echo "Pushed $tag. The Docker workflow publishes the image and the GitHub release."
