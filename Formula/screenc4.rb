# ScreenC4 の Homebrew Formula（このリポジトリ自体を tap として使う）
#
#   brew tap kustomape/screenc4 git@github.com:KustomApe/screenC4.git
#   brew install kustomape/screenc4/screenc4
#
# リポジトリが private なので、取得には GitHub に SSH で接続できる必要があります。
class Screenc4 < Formula
  desc "CleanShot-style screenshot and screen recording tool for the macOS menu bar"
  homepage "https://github.com/KustomApe/screenC4"
  url "git@github.com:KustomApe/screenC4.git", using: :git, tag: "v0.1.0"
  head "git@github.com:KustomApe/screenC4.git", using: :git, branch: "master"

  depends_on "rust" => :build
  depends_on macos: :sequoia

  def install
    system "./scripts/build-app.sh", buildpath/"build"
    prefix.install "build/ScreenC4.app"

    # `screenc4` でアプリを起動、`screenc4 画像...` で画像を注釈エディタで開く
    (bin/"screenc4").write <<~SH
      #!/bin/bash
      APP="#{opt_prefix}/ScreenC4.app"
      if [ $# -eq 0 ]; then exec /usr/bin/open "$APP"; fi
      exec /usr/bin/open -a "$APP" "$@"
    SH
  end

  def caveats
    <<~EOS
      ScreenC4.app was installed to:
        #{opt_prefix}/ScreenC4.app

      Start it with `screenc4` (or `open #{opt_prefix}/ScreenC4.app`).
      To find it in Spotlight / Launchpad, link it into Applications:
        ln -sf #{opt_prefix}/ScreenC4.app ~/Applications/ScreenC4.app

      On first launch, allow ScreenC4 in
        System Settings › Privacy & Security › Screen & System Audio Recording
      and relaunch it. The app is ad-hoc signed, so after `brew upgrade` you may
      need to allow it again.
    EOS
  end

  test do
    app = prefix/"ScreenC4.app"
    assert_path_exists app/"Contents/MacOS/ScreenC4"
    system "/usr/bin/plutil", "-lint", app/"Contents/Info.plist"
    system "/usr/bin/codesign", "--verify", app
  end
end
