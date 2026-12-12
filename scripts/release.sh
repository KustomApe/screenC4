#!/bin/bash
# バージョンを上げてタグを打つ（Formula の tag も更新）。
#   ./scripts/release.sh 0.2.0
# その後 `git push && git push origin v0.2.0` で公開し、`brew upgrade screenc4` で更新できます。
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:?usage: scripts/release.sh <version>}"
TAG="v$VERSION"

sed -i '' "s/^version = \".*\"/version = \"$VERSION\"/" Cargo.toml
cargo update --workspace --offline >/dev/null 2>&1 || cargo generate-lockfile
sed -i '' "s/tag: \"v[^\"]*\"/tag: \"$TAG\"/" Formula/screenc4.rb

git add Cargo.toml Cargo.lock Formula/screenc4.rb
git commit -m "Release $TAG"
git tag "$TAG"
echo "✅ Tagged $TAG — push with: git push && git push origin $TAG"
