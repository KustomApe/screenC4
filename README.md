# ScreenC4

CleanShot X 風のスクリーンショット / 画面収録ツール（macOS 15 以降, **Rust** + AppKit + ScreenCaptureKit）。
メニューバー常駐アプリです。[objc2](https://github.com/madsmtm/objc2) で AppKit / ScreenCaptureKit / Vision / AVFoundation を直接呼び出しています。

## インストール（Homebrew）

このリポジトリ自体が Homebrew の tap になっています。private リポジトリなので、GitHub に SSH で接続できる環境で実行してください。

```bash
brew tap kustomape/screenc4 git@github.com:KustomApe/screenC4.git
brew install kustomape/screenc4/screenc4
```

ソースからビルドされ（Rust は Homebrew が用意します）、`$(brew --prefix)/opt/screenc4/ScreenC4.app` に入ります。

```bash
screenc4                 # 起動
screenc4 image.png       # 画像を注釈エディタで開く
ln -sf "$(brew --prefix)/opt/screenc4/ScreenC4.app" ~/Applications/   # Spotlight / Launchpad から開けるようにする
```

更新は `brew update && brew upgrade screenc4`、最新の master を使うなら `brew install --HEAD kustomape/screenc4/screenc4`。

初回起動時に「画面収録」の権限を求められます。**システム設定 › プライバシーとセキュリティ › 画面収録とシステムオーディオ録音** で ScreenC4 を許可し、アプリを再起動してください。
（アドホック署名のため、アップデート後は権限の再許可が必要になる場合があります。）

## 機能

| 機能 | ショートカット |
|---|---|
| 範囲キャプチャ（画面フリーズ・ルーペ・サイズ表示、Shift で正方形） | ⌥⇧4 |
| ウィンドウキャプチャ（ホバーでハイライト、範囲選択中にスペースでも切替） | ⌥⇧5 |
| 全画面キャプチャ（マウスのあるディスプレイ） | ⌥⇧3 |
| 前回の範囲を再キャプチャ | ⌥⇧6 |
| スクロールキャプチャ（範囲を選んでスクロール → 縦長画像に連結。もう一度押すと完了） | ⌥⇧7 |
| テキスト認識 OCR（日本語/英語 → クリップボード） | ⌥⇧2 |
| 画面収録 開始/停止（範囲 or 画面全体, MOV または GIF） | ⌥⇧R |

ショートカットは **設定 › ショートカット** で自由に変更できます（クリックしてキーを入力、Delete で解除、他の操作と重複した場合は自動で入れ替え）。

- **クイックアクセスオーバーレイ**: 撮影後に左下へサムネイル表示。コピー / 保存 / 注釈 / ピン留め、Finder や他アプリへドラッグ&ドロップ可
- **注釈エディタ**: 矢印・直線・四角・楕円・ペン・蛍光ペン・テキスト・モザイク・番号スタンプ・切り抜き、選択して移動/削除、取り消し/やり直し、ピンチズーム。ツールは 1 文字キー（A/L/R/O/P/H/T/B/N/C/V）で切替
- **スクロールキャプチャ**: 選択範囲を連続撮影し、重なり位置を自動検出してつなぎ合わせます。固定ヘッダー/フッターは 1 回だけ残ります。速くスクロールしすぎて追従できないときはパネルに警告が出るので、少し戻してください
- **GIF 書き出し**: 収録形式を GIF にするか、MOV のクイックアクセスにある「GIF」ボタンで変換（fps・最大幅は設定で変更可）
- **ピン留め**: 画像を最前面に浮かべる（スクロールで拡大縮小、右クリックで不透明度など、ダブルクリックで閉じる）
- 画像ファイル / クリップボード画像を開いて注釈
- 設定: キャプチャ後の動作（オーバーレイ/コピー/自動保存/効果音）、保存先、PNG/JPEG、ウィンドウの影、収録 fps・カーソル、ログイン時起動

設定は Swift 版と同じキー・同じバンドル ID（`app.screenc4.ScreenC4`）で保存されるので、そのまま引き継がれます。

## 開発

```bash
cargo test                      # つなぎ合わせ・注釈・ショートカット保存形式などのテスト
cargo clippy
./scripts/build-app.sh          # → build/ScreenC4.app（アドホック署名）
open build/ScreenC4.app
```

開発用のオプション（`build/ScreenC4.app/Contents/MacOS/ScreenC4` または `target/release/screenc4` に渡す）:

| オプション | 内容 |
|---|---|
| `--snapshot <画像> <出力先>` | 注釈エディタ・設定画面・クイックアクセスを描画して PNG を書き出す |
| `--ocr <画像>` | テキスト認識の結果を出力 |
| `--gif <動画>` | GIF 書き出しを試す |
| `--capture-test <出力先>` | 全画面とウィンドウのキャプチャを試す（画面収録の権限が必要） |

### リリース

```bash
./scripts/release.sh 0.2.0      # Cargo.toml と Formula のバージョンを上げてタグを作成
git push && git push origin v0.2.0
```

### 構成

| ファイル | 内容 |
|---|---|
| `src/main.rs` | アプリの起動、メインメニュー |
| `src/menubar.rs` | メニューバーのアイコンとメニュー |
| `src/hotkeys.rs` | Carbon のグローバルショートカット |
| `src/coordinator.rs` | キャプチャ操作の流れ |
| `src/capture.rs` | ScreenCaptureKit でのスクリーンショット |
| `src/selection.rs` | 範囲 / ウィンドウ選択オーバーレイ |
| `src/recorder.rs` | 画面収録（SCRecordingOutput） |
| `src/scroll.rs`, `src/stitcher.rs` | スクロールキャプチャと画像のつなぎ合わせ |
| `src/editor.rs`, `src/annotation.rs` | 注釈エディタ |
| `src/quick_access.rs`, `src/pin.rs`, `src/toast.rs` | クイックアクセス、ピン留め、通知 |
| `src/gif.rs`, `src/ocr.rs` | GIF 書き出し、テキスト認識 |
| `src/settings.rs`, `src/settings_window.rs` | 設定と設定画面 |
| `Formula/screenc4.rb` | Homebrew Formula |
