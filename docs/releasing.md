# Releasing

1. On `master`, run `scripts/release.sh <version>` (for example `scripts/release.sh 0.2.0`). It bumps `version` in `Cargo.toml`, updates `Cargo.lock`, points the `tag:` in `Formula/screenc4.rb` at `v<version>`, commits, and tags.
2. Push the commit and the tag: `git push && git push origin v0.2.0`.
3. Users update with `brew update && brew upgrade screenc4`.

## Homebrew

This repository is its own tap. `Formula/screenc4.rb` clones the tagged commit over HTTPS, builds with `scripts/build-app.sh` (Homebrew provides Rust as a build dependency), installs `ScreenC4.app` into the keg and adds a `screenc4` launcher to `bin`. `brew install --HEAD` builds `master` instead.

```sh
brew tap kustomape/screenc4 https://github.com/KustomApe/screenC4
brew trust kustomape/screenc4
brew install kustomape/screenc4/screenc4
brew test kustomape/screenc4/screenc4
```

To try formula changes before pushing, tap the working copy under another name: `brew tap kustomape/screenc4-dev /path/to/screenC4` and `brew trust kustomape/screenc4-dev`, then `brew install kustomape/screenc4-dev/screenc4`.

The repository is public, so no GitHub credentials are needed to install. Prebuilt release ZIPs and a cask in [`KustomApe/homebrew-tap`](https://github.com/KustomApe/homebrew-tap), as the other tools have, aren't set up yet.

## Signing

The app is signed ad hoc. Because the signature changes with every build, macOS may ask for the Screen Recording permission again after an upgrade. Signing with a Developer ID (and notarising) would keep the permission across versions; that isn't set up.
