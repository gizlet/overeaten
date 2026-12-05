import Foundation
import GizletCore

let tag = CommandLine.arguments[1]
let manager = FileManager.default
let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
defer { try? manager.removeItem(at: root) }
let library = AppLibrary(root: DataRoot(url: root))
let store = StoreInstaller(library: library, client: StoreClient())
let app: InstalledApp
do {
    let channel: StoreChannel = tag.contains("-dev.") ? .dev : .stable
    app = try await store.install(repo: "github.com/gizlet/overeaten", channel: channel, isRunning: { @Sendable _ in false }, progress: { _, _ in })
} catch {
    FileHandle.standardError.write(Data("Store install failed: \(error)\n".utf8))
    exit(1)
}
guard app.id == "io.gizlet.overeaten", store.origin(for: app.id)?.tag == tag else {
    FileHandle.standardError.write(Data("Unexpected installed app: \(app.id), \(String(describing: store.origin(for: app.id)))\n".utf8))
    exit(1)
}
let capture = root.appendingPathComponent("dining.png")
let game = Process()
game.executableURL = app.entry
game.currentDirectoryURL = app.directory
let headless = ProcessInfo.processInfo.environment["OVEREATEN_HEADLESS_CHECK"] == "1"
if headless { game.arguments = ["--check-install"] }
game.environment = ProcessInfo.processInfo.environment.merging([
    "GIZLET_APP_DIR": app.directory.path, "GIZLET_APP_ID": app.id,
    "GIZLET_SAVE_DIR": root.appendingPathComponent("saves").path, "GIZLET_LANG": "en",
    "GIZLET_PROFILE_ID": "playtest", "OVEREATEN_CAPTURE": capture.path,
    "OVEREATEN_WINDOW": "640x480", "OVEREATEN_SCENE": "dining"
]) { _, value in value }
try game.run()
game.waitUntilExit()
guard game.terminationStatus == 0 else { throw CocoaError(.executableRuntimeMismatch) }
if headless {
    print("Gizlet for macOS installed \(app.id) \(tag) and ran a meal in the installed binary.")
} else {
    let frame = try Data(contentsOf: capture)
    guard frame.starts(with: [137,80,78,71]), frame.count > 16_384 else {
        throw CocoaError(.executableRuntimeMismatch)
    }
    print("Gizlet for macOS installed \(app.id) \(tag) and rendered \(frame.count) PNG bytes.")
}
