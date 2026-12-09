import AppKit
import SwiftUI

/// 設定画面のショートカット入力欄
struct ShortcutRecorder: View {
    let action: HotKeyAction
    @Binding var revision: Int
    @State private var shortcut: Shortcut?
    @State private var recording = false
    @State private var monitor = MonitorBox()

    var body: some View {
        HStack(spacing: 4) {
            Button(action: { recording ? stop() : start() }) {
                Text(recording ? "キーを入力…" : (shortcut?.displayString ?? "なし"))
                    .monospacedDigit()
                    .frame(minWidth: 96)
                    .foregroundStyle(recording ? Color.accentColor : (shortcut == nil ? .secondary : .primary))
            }
            Button {
                apply(nil)
            } label: {
                Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
            }
            .buttonStyle(.borderless)
            .help("ショートカットを解除")
            .opacity(shortcut != nil && !recording ? 1 : 0)
            .disabled(shortcut == nil || recording)
        }
        .onAppear { shortcut = HotKeys.shortcut(for: action) }
        .onChange(of: revision) { _, _ in shortcut = HotKeys.shortcut(for: action) }
        .onDisappear { if recording { stop() } }
    }

    private func start() {
        // 登録済みのホットキーは入力を横取りするので、入力中は一旦解除する
        HotKeyManager.shared.unregisterAll()
        recording = true
        monitor.token = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            MainActor.assumeIsolated { handle(event) }
            return nil
        }
    }

    private func handle(_ event: NSEvent) {
        switch Int(event.keyCode) {
        case 53: // Esc: キャンセル
            stop()
            return
        case 51, 117: // Delete: 解除
            apply(nil)
            return
        default:
            break
        }
        let mods = event.modifierFlags.intersection([.command, .option, .control, .shift])
        let hasMainModifier = !mods.intersection([.command, .option, .control]).isEmpty
        guard hasMainModifier || KeyNames.isFunctionKey(event.keyCode) else {
            NSSound.beep() // ⌘ ⌥ ⌃ のいずれかが必要（F キーは単独可）
            return
        }
        apply(Shortcut(keyCode: event.keyCode, cocoa: mods))
    }

    private func apply(_ s: Shortcut?) {
        HotKeys.set(s, for: action)
        shortcut = s
        revision += 1
        stop()
    }

    private func stop() {
        if let t = monitor.token { NSEvent.removeMonitor(t) }
        monitor.token = nil
        recording = false
        HotKeys.registerAll()
    }

    final class MonitorBox { var token: Any? }
}
