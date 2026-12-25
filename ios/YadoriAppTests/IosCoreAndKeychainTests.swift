import XCTest
@testable import Yadori

private final class TestFfiNotificationSink: NotificationSink, @unchecked Sendable {
    func showPluginNotification(_ notification: FfiNotification) {}
    func showApprovalNotification(_ req: FfiApprovalRequest) {}
    func cancelApprovalNotification(approvalId: String) {}
    func showConsentNotification(_ req: FfiConsentRequest) {}
}

final class IosCoreAndKeychainTests: XCTestCase {
    func testRealCoreStartsInPulleyModeAndInstallsBundledHello() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("yadori-ios-core-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let bridge = PlatformBridge(
            crypto: InMemoryKeychainCrypto(),
            notifications: TestFfiNotificationSink(),
            enableApprovalTimers: false
        )
        let handle = try YadoriCoreHandle(
            config: FfiCoreConfig(
                dataDir: tmpDir.path,
                executionMode: .cranelift, // iOS MUST force Pulley regardless of requested mode.
                verificationMode: .requireSignature,
                askTimeoutSecs: 45,
                rateLimitPerMin: 30,
                auditRetentionDays: 30
            ),
            platform: bridge
        )

        try handle.start()
        defer { handle.stop() }

        let status = handle.status()
        XCTAssertTrue(status.running)
        XCTAssertEqual(status.executionMode, "pulley")

        let helloUrl = try XCTUnwrap(
            Bundle(for: AppContainer.self).url(forResource: "hello", withExtension: "yadori")
                ?? Bundle.main.url(forResource: "hello", withExtension: "yadori")
        )
        let bytes = try Data(contentsOf: helloUrl)
        let info = try handle.installPackageDirect(
            bytes: bytes,
            decisions: FfiPermissionDecisions(network: false, storage: false, notifications: false)
        )
        XCTAssertEqual(info.id, "hello")
        XCTAssertTrue(info.enabled)
        XCTAssertTrue(try handle.listPlugins().contains { $0.id == "hello" })
        XCTAssertTrue(try handle.listProfiles().contains { $0.slug == "default" })
    }
}
