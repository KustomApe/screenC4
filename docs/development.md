# Development

Building needs a Mac with macOS 15 or later and Rust (edition 2024, 1.85 or newer). The scripts in `scripts/` are plain Bash.

```sh
cargo run --release                   # start the menu bar app
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                            # stitching, annotations, shortcut storage, GIF frame planning
scripts/build-app.sh                  # build/ScreenC4.app, ad-hoc signed
```

Run the bundled app (`open build/ScreenC4.app`) rather than the bare binary when you test capturing: macOS grants Screen Recording to the app, and the bundle keeps its identity across rebuilds.

## Debug options

The binary takes a few options that exercise one part without the menu bar or the Screen Recording permission:

| Option | What it does |
| --- | --- |
| `--snapshot <image> <dir>` | Opens the image in the editor with sample annotations and writes `editor.png`, `rendered.png`, `settings.png` and `quick.png` to `<dir>`; also builds the menu and registers the hotkeys |
| `--ocr <image>` | Prints the recognised text |
| `--gif <video>` | Converts the video to a GIF next to it |
| `--capture-test <dir>` | Captures the display and the frontmost window to `<dir>` (needs the permission; does nothing without it) |

## Architecture

The app is a single binary that calls AppKit, ScreenCaptureKit, Vision and AVFoundation through [objc2](https://github.com/madsmtm/objc2).

| Location | What belongs here |
| --- | --- |
| `src/main.rs` | Startup, the app delegate, the main menu, debug options |
| `src/menubar.rs` | The status item and its menu |
| `src/hotkeys.rs` | Global shortcuts through Carbon `RegisterEventHotKey`, their storage and key names |
| `src/coordinator.rs` | The flow of each action: select, capture, deliver |
| `src/capture.rs` | Screenshots with ScreenCaptureKit, the window list |
| `src/selection.rs` | The full-screen overlay for picking an area or a window |
| `src/recorder.rs` | Screen recording with `SCRecordingOutput` |
| `src/scroll.rs`, `src/stitcher.rs` | Scrolling capture; the stitcher is pure Rust with tests |
| `src/editor.rs`, `src/annotation.rs` | The annotation editor; annotation geometry and drawing |
| `src/quick_access.rs`, `src/pin.rs`, `src/toast.rs` | The thumbnail overlay, pinned images, HUD messages |
| `src/gif.rs`, `src/ocr.rs` | GIF export, text recognition |
| `src/models.rs` | Images, encoding and saving, the pasteboard |
| `src/settings.rs`, `src/settings_window.rs` | `NSUserDefaults` keys and the settings window |
| `src/util.rs` | Geometry helpers, closures as target/action, main-queue and timer helpers |

Everything UI-related runs on the main thread. ScreenCaptureKit and Vision report through completion blocks, which hop back with `util::on_main`; stitching, OCR and GIF export run on background threads.

## Compatibility

Settings use the same `NSUserDefaults` keys and bundle identifier (`app.screenc4.ScreenC4`) as the earlier Swift version, and shortcuts are stored in the same JSON form, so existing preferences carry over.
