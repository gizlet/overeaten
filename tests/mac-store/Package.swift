// swift-tools-version: 6.0
import Foundation
import PackageDescription

let kit = ProcessInfo.processInfo.environment["GIZLET_MAC_KIT"] ?? "../../macos-launcher/GizletKit"
let package = Package(
    name: "StorePlaytest",
    platforms: [.macOS(.v14)],
    dependencies: [.package(name: "GizletKit", path: kit)],
    targets: [.executableTarget(name: "StorePlaytest", dependencies: [.product(name: "GizletCore", package: "GizletKit")])])
