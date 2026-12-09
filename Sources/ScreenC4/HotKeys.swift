import AppKit
import Carbon.HIToolbox

/// Carbon の RegisterEventHotKey を使ったグローバルショートカット（アクセシビリティ権限不要）
@MainActor
final class HotKeyManager {
    static let shared = HotKeyManager()
    private var handlers: [UInt32: @MainActor () -> Void] = [:]
    private var refs: [UInt32: EventHotKeyRef] = [:]
    private var nextID: UInt32 = 1

    private init() {
        var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        InstallEventHandler(GetApplicationEventTarget(), { _, event, _ -> OSStatus in
            var hk = EventHotKeyID()
            GetEventParameter(event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                              nil, MemoryLayout<EventHotKeyID>.size, nil, &hk)
            let id = hk.id
            Task { @MainActor in HotKeyManager.shared.handlers[id]?() }
            return noErr
        }, 1, &spec, nil, nil)
    }

    @discardableResult
    func register(_ shortcut: Shortcut, handler: @escaping @MainActor () -> Void) -> Bool {
        let id = nextID
        nextID += 1
        var ref: EventHotKeyRef?
        let hkID = EventHotKeyID(signature: OSType(0x5343_3443), id: id) // 'SC4C'
        let status = RegisterEventHotKey(shortcut.keyCode, shortcut.carbonModifiers, hkID, GetApplicationEventTarget(), 0, &ref)
        guard status == noErr, let ref else {
            NSLog("ScreenC4: hotkey registration failed (\(shortcut.displayString)) status=\(status)")
            return false
        }
        handlers[id] = handler
        refs[id] = ref
        return true
    }

    func unregisterAll() {
        for ref in refs.values { UnregisterEventHotKey(ref) }
        refs.removeAll()
        handlers.removeAll()
    }
}

// MARK: - Shortcut

struct Shortcut: Codable, Equatable {
    var keyCode: UInt32
    var carbonModifiers: UInt32

    init(keyCode: Int, carbonModifiers: Int) {
        self.keyCode = UInt32(keyCode)
        self.carbonModifiers = UInt32(carbonModifiers)
    }

    init(keyCode: UInt16, cocoa flags: NSEvent.ModifierFlags) {
        var m = 0
        if flags.contains(.command) { m |= cmdKey }
        if flags.contains(.option) { m |= optionKey }
        if flags.contains(.control) { m |= controlKey }
        if flags.contains(.shift) { m |= shiftKey }
        self.init(keyCode: Int(keyCode), carbonModifiers: m)
    }

    var cocoaModifiers: NSEvent.ModifierFlags {
        var f: NSEvent.ModifierFlags = []
        if carbonModifiers & UInt32(cmdKey) != 0 { f.insert(.command) }
        if carbonModifiers & UInt32(optionKey) != 0 { f.insert(.option) }
        if carbonModifiers & UInt32(controlKey) != 0 { f.insert(.control) }
        if carbonModifiers & UInt32(shiftKey) != 0 { f.insert(.shift) }
        return f
    }

    var keyName: String { KeyNames.name(for: keyCode) }

    var displayString: String {
        var s = ""
        if carbonModifiers & UInt32(controlKey) != 0 { s += "⌃" }
        if carbonModifiers & UInt32(optionKey) != 0 { s += "⌥" }
        if carbonModifiers & UInt32(shiftKey) != 0 { s += "⇧" }
        if carbonModifiers & UInt32(cmdKey) != 0 { s += "⌘" }
        return s + keyName
    }

    /// メニュー項目に表示するキー（1 文字のキーのみ）
    var menuKeyEquivalent: String? {
        let n = keyName
        guard n.count == 1, let c = n.first, c.isASCII else { return nil }
        return n.lowercased()
    }
}

enum KeyNames {
    private static let special: [Int: String] = [
        kVK_Return: "↩", kVK_Tab: "⇥", kVK_Space: "Space", kVK_Delete: "⌫", kVK_ForwardDelete: "⌦",
        kVK_Escape: "⎋", kVK_LeftArrow: "←", kVK_RightArrow: "→", kVK_UpArrow: "↑", kVK_DownArrow: "↓",
        kVK_Home: "↖", kVK_End: "↘", kVK_PageUp: "⇞", kVK_PageDown: "⇟",
        kVK_F1: "F1", kVK_F2: "F2", kVK_F3: "F3", kVK_F4: "F4", kVK_F5: "F5", kVK_F6: "F6",
        kVK_F7: "F7", kVK_F8: "F8", kVK_F9: "F9", kVK_F10: "F10", kVK_F11: "F11", kVK_F12: "F12",
        kVK_F13: "F13", kVK_F14: "F14", kVK_F15: "F15", kVK_F16: "F16", kVK_F17: "F17", kVK_F18: "F18", kVK_F19: "F19",
    ]

    static func isFunctionKey(_ code: UInt16) -> Bool {
        [kVK_F1, kVK_F2, kVK_F3, kVK_F4, kVK_F5, kVK_F6, kVK_F7, kVK_F8, kVK_F9, kVK_F10, kVK_F11, kVK_F12,
         kVK_F13, kVK_F14, kVK_F15, kVK_F16, kVK_F17, kVK_F18, kVK_F19].contains(Int(code))
    }

    static func name(for keyCode: UInt32) -> String {
        if let s = special[Int(keyCode)] { return s }
        guard let src = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue(),
              let ptr = TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData) else { return "#\(keyCode)" }
        let data = Unmanaged<CFData>.fromOpaque(ptr).takeUnretainedValue() as Data
        var dead: UInt32 = 0
        var length = 0
        var chars = [UniChar](repeating: 0, count: 4)
        let status = data.withUnsafeBytes { raw -> OSStatus in
            guard let layout = raw.bindMemory(to: UCKeyboardLayout.self).baseAddress else { return -1 }
            return UCKeyTranslate(layout, UInt16(keyCode), UInt16(kUCKeyActionDisplay), 0, UInt32(LMGetKbdType()),
                                  OptionBits(kUCKeyTranslateNoDeadKeysBit), &dead, 4, &length, &chars)
        }
        guard status == noErr, length > 0 else { return "#\(keyCode)" }
        return String(utf16CodeUnits: chars, count: length).uppercased()
    }
}

// MARK: - Actions

enum HotKeyAction: String, CaseIterable, Identifiable {
    case area, window, fullscreen, previous, scrolling, ocr, record

    var id: String { rawValue }

    var title: String {
        switch self {
        case .area: "範囲をキャプチャ"
        case .window: "ウィンドウをキャプチャ"
        case .fullscreen: "全画面をキャプチャ"
        case .previous: "前回の範囲をキャプチャ"
        case .scrolling: "スクロールキャプチャ"
        case .ocr: "テキストを認識 (OCR)"
        case .record: "画面収録 開始/停止"
        }
    }

    var defaultShortcut: Shortcut {
        let m = optionKey | shiftKey
        return switch self {
        case .area: Shortcut(keyCode: kVK_ANSI_4, carbonModifiers: m)
        case .window: Shortcut(keyCode: kVK_ANSI_5, carbonModifiers: m)
        case .fullscreen: Shortcut(keyCode: kVK_ANSI_3, carbonModifiers: m)
        case .previous: Shortcut(keyCode: kVK_ANSI_6, carbonModifiers: m)
        case .scrolling: Shortcut(keyCode: kVK_ANSI_7, carbonModifiers: m)
        case .ocr: Shortcut(keyCode: kVK_ANSI_2, carbonModifiers: m)
        case .record: Shortcut(keyCode: kVK_ANSI_R, carbonModifiers: m)
        }
    }

    @MainActor func perform(fromMenu: Bool = false) {
        let c = CaptureCoordinator.shared
        switch self {
        case .area: c.captureArea(fromMenu: fromMenu)
        case .window: c.captureWindow(fromMenu: fromMenu)
        case .fullscreen: c.captureFullscreen(fromMenu: fromMenu)
        case .previous: c.capturePreviousArea(fromMenu: fromMenu)
        case .scrolling: c.captureScrolling(fromMenu: fromMenu)
        case .ocr: c.captureText(fromMenu: fromMenu)
        case .record: c.toggleRecording(fromMenu: fromMenu)
        }
    }
}

enum HotKeys {
    private struct Stored: Codable { var shortcut: Shortcut? }
    private static func key(_ a: HotKeyAction) -> String { "hotkey.\(a.rawValue)" }

    /// 割り当て（nil = なし）。未設定ならデフォルト
    static func shortcut(for action: HotKeyAction) -> Shortcut? {
        guard let data = UserDefaults.standard.data(forKey: key(action)),
              let stored = try? JSONDecoder().decode(Stored.self, from: data) else { return action.defaultShortcut }
        return stored.shortcut
    }

    /// 割り当てを保存。他の操作と重複していればそちらを解除する
    @MainActor static func set(_ shortcut: Shortcut?, for action: HotKeyAction) {
        if let shortcut {
            for other in HotKeyAction.allCases where other != action && self.shortcut(for: other) == shortcut {
                store(nil, for: other)
            }
        }
        store(shortcut, for: action)
    }

    private static func store(_ shortcut: Shortcut?, for action: HotKeyAction) {
        if let data = try? JSONEncoder().encode(Stored(shortcut: shortcut)) {
            UserDefaults.standard.set(data, forKey: key(action))
        }
    }

    @MainActor static func resetToDefaults() {
        for a in HotKeyAction.allCases { UserDefaults.standard.removeObject(forKey: key(a)) }
    }

    @MainActor static func registerAll() {
        HotKeyManager.shared.unregisterAll()
        for a in HotKeyAction.allCases {
            guard let s = shortcut(for: a) else { continue }
            HotKeyManager.shared.register(s) { a.perform() }
        }
    }
}
