<div align="center">
    <img src="./Resources/icon.png" alt="ScreenC4 icon" width="112" height="112">
    <h1>ScreenC4</h1>
    <p><strong>macOS 向けのスクリーンショット・画面収録ツール。Rust 製。</strong></p>
    <p>
        <a href="./docs/guide.md">使い方</a> ·
        <a href="./docs/development.md">開発</a> ·
        <a href="./docs/releasing.md">リリース</a>
    </p>
</div>

## できること

- **キャプチャ**: 範囲 (画面フリーズ・ルーペ・サイズ表示、Shift で正方形)、ウィンドウ (ホバーでハイライト)、全画面、前回の範囲をもう一度。
- **スクロールキャプチャ**: 範囲を選んでスクロールすると、重なりを自動検出して縦長の 1 枚につなぎ合わせます。固定ヘッダー・フッターは 1 回だけ残ります。
- **画面収録**: 範囲または画面全体を MOV で収録。GIF での保存や、MOV から GIF への変換も (fps・最大幅を指定可)。
- **テキスト認識 (OCR)**: 選んだ範囲の文字 (日本語・英語) を読み取ってクリップボードへ。
- **クイックアクセス**: 撮影後に左下へサムネイル。コピー・保存・注釈・ピン留め、Finder や他のアプリへドラッグ&ドロップ。
- **注釈エディタ**: 矢印・直線・四角・楕円・ペン・蛍光ペン・テキスト・モザイク・番号スタンプ・切り抜き。移動・削除、取り消し・やり直し、ズーム。
- **ピン留め**: 画像を最前面に浮かべて表示 (拡大縮小・不透明度の変更)。
- **ショートカット**: すべての操作にグローバルショートカット (既定は ⌥⇧ + 数字)。設定画面で自由に変更できます。

起動するとメニューバーに常駐し、メニューかショートカットから操作します。

## インストール

```sh
brew tap kustomape/screenc4 https://github.com/KustomApe/screenC4
brew trust kustomape/screenc4
brew install kustomape/screenc4/screenc4     # ソースからビルド (screenc4 コマンドも入ります)
```

Homebrew 7 以降は公式以外の tap を `brew trust` で信頼するまで読み込みません。ビルドに使う Rust も Homebrew が入れます。更新は `brew update && brew upgrade screenc4` です。macOS 15 Sequoia 以降が必要です。アプリは `$(brew --prefix)/opt/screenc4/ScreenC4.app` に入り、`screenc4` で起動、`screenc4 画像.png` で画像を注釈エディタで開けます。Spotlight から開くには `ln -sf "$(brew --prefix)/opt/screenc4/ScreenC4.app" ~/Applications/` を実行してください。

以前 SSH の URL (`git@github.com:KustomApe/screenC4.git`) で tap した場合は、`brew tap` が `remote mismatch` で止まります。`brew tap --custom-remote kustomape/screenc4 https://github.com/KustomApe/screenC4` で HTTPS に切り替えてください。

> 初回起動時に **システム設定 › プライバシーとセキュリティ › 画面収録とシステムオーディオ録音** で ScreenC4 を許可し、アプリを再起動してください。アドホック署名のため、`brew upgrade` の後は許可し直しが必要になることがあります ([リリース](./docs/releasing.md))。

## ソースから

```sh
cargo run --release                              # 実行
cargo test                                       # テスト
scripts/build-app.sh                             # build/ScreenC4.app を作成
target/release/screenc4 --snapshot in.png out/   # 注釈エディタ・設定画面などを描画して PNG に書き出す
```

構成は [audio4nalyzer](https://github.com/KustomApe/audio4nalyzer) にならい、src/ にモジュールごとのソース、Resources/ に Info.plist とアイコン、Formula/ に Homebrew の Formula、scripts/ にビルド用のスクリプトを置いています。詳しくは [開発](./docs/development.md) を参照してください。
