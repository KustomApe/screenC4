import AppKit
import ServiceManagement

enum SettingsKey {
    static let showQuickAccess = "showQuickAccess"
    static let copyToClipboard = "copyToClipboard"
    static let autoSave = "autoSave"
    static let playSound = "playSound"
    static let imageFormat = "imageFormat"
    static let saveDirectory = "saveDirectory"
    static let windowShadow = "windowShadow"
    static let quickAccessTimeout = "quickAccessTimeout"
    static let recordShowCursor = "recordShowCursor"
    static let recordFPS = "recordFPS"
    static let recordFormat = "recordFormat"
    static let gifFPS = "gifFPS"
    static let gifMaxWidth = "gifMaxWidth"
}

enum Settings {
    private static var d: UserDefaults { .standard }

    static func registerDefaults() {
        d.register(defaults: [
            SettingsKey.showQuickAccess: true,
            SettingsKey.copyToClipboard: true,
            SettingsKey.autoSave: false,
            SettingsKey.playSound: true,
            SettingsKey.imageFormat: "png",
            SettingsKey.saveDirectory: "",
            SettingsKey.windowShadow: false,
            SettingsKey.quickAccessTimeout: 15.0,
            SettingsKey.recordShowCursor: true,
            SettingsKey.recordFPS: 60,
            SettingsKey.recordFormat: "mov",
            SettingsKey.gifFPS: 15,
            SettingsKey.gifMaxWidth: 960,
        ])
    }

    static var showQuickAccess: Bool { d.bool(forKey: SettingsKey.showQuickAccess) }
    static var copyToClipboard: Bool { d.bool(forKey: SettingsKey.copyToClipboard) }
    static var autoSave: Bool { d.bool(forKey: SettingsKey.autoSave) }
    static var playSound: Bool { d.bool(forKey: SettingsKey.playSound) }
    static var imageFormat: String { d.string(forKey: SettingsKey.imageFormat) ?? "png" }
    static var windowShadow: Bool { d.bool(forKey: SettingsKey.windowShadow) }
    static var quickAccessTimeout: Double { d.double(forKey: SettingsKey.quickAccessTimeout) }
    static var recordShowCursor: Bool { d.bool(forKey: SettingsKey.recordShowCursor) }
    static var recordFPS: Int { max(10, d.integer(forKey: SettingsKey.recordFPS)) }
    static var recordFormat: String { d.string(forKey: SettingsKey.recordFormat) ?? "mov" }
    static var gifFPS: Int { max(1, d.integer(forKey: SettingsKey.gifFPS)) }
    static var gifMaxWidth: Int { d.integer(forKey: SettingsKey.gifMaxWidth) }

    static var saveDirectory: URL {
        get {
            if let p = d.string(forKey: SettingsKey.saveDirectory), !p.isEmpty {
                return URL(fileURLWithPath: p, isDirectory: true)
            }
            return FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
                ?? URL(fileURLWithPath: NSHomeDirectory())
        }
        set { d.set(newValue.path, forKey: SettingsKey.saveDirectory) }
    }

    static var launchAtLogin: Bool {
        get { SMAppService.mainApp.status == .enabled }
        set {
            do {
                if newValue { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            } catch {
                NSLog("ScreenC4: launch at login failed: \(error)")
            }
        }
    }
}
