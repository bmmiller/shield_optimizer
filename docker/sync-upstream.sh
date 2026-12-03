#!/usr/bin/env bash
# Merges the upstream project's main branch into this fork's main.
#
# Upstream tags are never fetched or pushed: they belong to upstream's own
# release workflows, which would run in this fork. The version the web UI
# shows follows upstream automatically (v2/src-tauri/Cargo.toml).
#
# v2/Cargo.lock conflicts on most upstream releases (they bump versions; this
# fork adds the web-server crate). It is resolved here by taking upstream's
# lock file and letting cargo add back only what web-server needs, so it needs
# cargo on PATH. Any other conflict stops the merge for you to resolve.
#
#   docker/sync-upstream.sh          # merge, then review and `git push origin main`
#   docker/sync-upstream.sh --push   # merge and push
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
UPSTREAM_URL=https://github.com/bryanroscoe/shield_optimizer
push=0
[ "${1:-}" = --push ] && push=1

if ! git remote get-url upstream >/dev/null 2>&1; then
  git remote add upstream "$UPSTREAM_URL"
fi
git config remote.upstream.tagOpt --no-tags
[ -z "$(git status --porcelain)" ] || { echo "Commit or stash your changes first." >&2; exit 1; }
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || { echo "Run this on main." >&2; exit 1; }

app_version() { sed -n 's/^version = "\(.*\)"$/\1/p' v2/src-tauri/Cargo.toml | head -1; }
before=$(app_version)
git fetch --no-tags upstream main
git fetch --quiet origin main
if [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then
  echo "main differs from origin/main; push or pull first." >&2; exit 1
fi
if git merge-base --is-ancestor upstream/main HEAD; then
  echo "Already up to date with upstream (ATV Optimizer $before)."; exit 0
fi

refresh_lock() {
  (cd v2 && cargo metadata --format-version 1 >/dev/null)
}

if ! git merge --no-ff --no-edit -m "Merge upstream $(git rev-parse --short upstream/main) into main" upstream/main; then
  conflicted=$(git diff --name-only --diff-filter=U)
  if grep -qx 'v2/Cargo.lock' <<< "$conflicted"; then
    git checkout --theirs v2/Cargo.lock
    refresh_lock
    git add v2/Cargo.lock
  fi
  remaining=$(git diff --name-only --diff-filter=U)
  if [ -n "$remaining" ]; then
    echo
    echo "Resolve these conflicts, then \`git add\` them and \`git commit --no-edit\`:"
    sed 's/^/  /' <<< "$remaining"
    echo "(Or \`git merge --abort\` to back out.) Then run \`cd v2 && cargo metadata --locked\` to check the lock file."
    exit 1
  fi
  git commit --no-edit
fi

# The lock file must still cover web-server for the image's `cargo build --locked`.
if ! (cd v2 && cargo metadata --locked --format-version 1 >/dev/null 2>&1); then
  refresh_lock
  git add v2/Cargo.lock
  git commit -m "Refresh v2/Cargo.lock for web-server after the upstream merge"
fi

after=$(app_version)
echo
echo "Merged upstream. ATV Optimizer $before -> $after."
if [ "$push" -eq 1 ]; then
  git push origin main
  echo "Pushed. The Docker workflow publishes :edge; tag a release with docker/release.sh."
else
  echo "Review, then: git push origin main   (and docker/release.sh to publish a release)"
fi
