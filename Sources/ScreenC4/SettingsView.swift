import AppKit
import SwiftUI

@MainActor
final class SettingsWindowController {
    private static var window: NSWindow?

    static func show() {
        if window == nil {
            let host = NSHostingController(rootView: SettingsView())
            let w = NSWindow(contentViewController: host)
            w.title = "ScreenC4 設定"
            w.styleMask = [.titled, .closable]
            w.isReleasedWhenClosed = false
            w.center()
            window = w
        }
        NSApp.activate()
        window?.makeKeyAndOrderFront(nil)
    }
}

struct SettingsView: View {
    @AppStorage(SettingsKey.showQuickAccess) private var showQuickAccess = true
    @AppStorage(SettingsKey.copyToClipboard) private var copyToClipboard = true
    @AppStorage(SettingsKey.autoSave) private var autoSave = false
    @AppStorage(SettingsKey.playSound) private var playSound = true
    @AppStorage(SettingsKey.imageFormat) private var imageFormat = "png"
    @AppStorage(SettingsKey.saveDirectory) private var saveDirectory = ""
    @AppStorage(SettingsKey.windowShadow) private var windowShadow = false
    @AppStorage(SettingsKey.quickAccessTimeout) private var quickAccessTimeout = 15.0
    @AppStorage(SettingsKey.recordShowCursor) private var recordShowCursor = true
    @AppStorage(SettingsKey.recordFPS) private var recordFPS = 60
    @AppStorage(SettingsKey.recordFormat) private var recordFormat = "mov"
    @AppStorage(SettingsKey.gifFPS) private var gifFPS = 15
    @AppStorage(SettingsKey.gifMaxWidth) private var gifMaxWidth = 960
    @State private var launchAtLogin = Settings.launchAtLogin
    @State private var shortcutRevision = 0

    var body: some View {
        Form {
            Section("キャプチャ後の動作") {
                Toggle("クイックアクセスオーバーレイを表示", isOn: $showQuickAccess)
                Toggle("クリップボードにコピー", isOn: $copyToClipboard)
                Toggle("自動的に保存", isOn: $autoSave)
                Toggle("シャッター音を鳴らす", isOn: $playSound)
                Picker("オーバーレイを自動で閉じる", selection: $quickAccessTimeout) {
                    Text("5 秒後").tag(5.0)
                    Text("15 秒後").tag(15.0)
                    Text("30 秒後").tag(30.0)
                    Text("閉じない").tag(0.0)
                }
            }
            Section("保存") {
                LabeledContent("保存先") {
                    HStack {
                        Text(Settings.saveDirectory.path.replacingOccurrences(of: NSHomeDirectory(), with: "~"))
                            .lineLimit(1).truncationMode(.middle)
                            .foregroundStyle(.secondary)
                        Button("変更…", action: chooseFolder)
                    }
                }
                Picker("画像形式", selection: $imageFormat) {
                    Text("PNG").tag("png")
                    Text("JPEG").tag("jpg")
                }
                Toggle("ウィンドウキャプチャに影を含める", isOn: $windowShadow)
            }
            Section("画面収録") {
                Toggle("カーソルを表示", isOn: $recordShowCursor)
                Picker("フレームレート", selection: $recordFPS) {
                    Text("30 fps").tag(30)
                    Text("60 fps").tag(60)
                }
                Picker("保存形式", selection: $recordFormat) {
                    Text("動画 (MOV)").tag("mov")
                    Text("GIF アニメーション").tag("gif")
                }
                Picker("GIF のフレームレート", selection: $gifFPS) {
                    Text("10 fps").tag(10)
                    Text("15 fps").tag(15)
                    Text("20 fps").tag(20)
                    Text("30 fps").tag(30)
                }
                Picker("GIF の最大幅", selection: $gifMaxWidth) {
                    Text("480 px").tag(480)
                    Text("720 px").tag(720)
                    Text("960 px").tag(960)
                    Text("1280 px").tag(1280)
                    Text("元のサイズ").tag(0)
                }
                Text("MOV で保存した収録も、クイックアクセスの「GIF」ボタンからいつでも変換できます。")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("ショートカット") {
                ForEach(HotKeyAction.allCases) { action in
                    LabeledContent(action.title) {
                        ShortcutRecorder(action: action, revision: $shortcutRevision)
                    }
                }
                HStack {
                    Text("クリックしてキーを入力（Esc で取消、Delete で解除）")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("デフォルトに戻す") {
                        HotKeys.resetToDefaults()
                        HotKeys.registerAll()
                        shortcutRevision += 1
                    }
                }
                Text("範囲選択中: スペースでウィンドウ選択 / Shift で正方形 / Return で全画面 / Esc でキャンセル")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("一般") {
                Toggle("ログイン時に起動", isOn: $launchAtLogin)
                    .onChange(of: launchAtLogin) { _, v in Settings.launchAtLogin = v }
            }
        }
        .formStyle(.grouped)
        .frame(width: 500, height: 720)
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.directoryURL = Settings.saveDirectory
        if panel.runModal() == .OK, let url = panel.url {
            saveDirectory = url.path
        }
    }
}
