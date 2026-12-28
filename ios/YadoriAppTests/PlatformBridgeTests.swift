import XCTest
@testable import Yadori

private final class RecordingNotificationSink: NotificationSink, @unchecked Sendable {
    private let lock = NSLock()
    var pluginTitles: [String] = []
    var approvalIds: [String] = []
    var cancelledApprovalIds: [String] = []
    var consentIds: [String] = []

    func showPluginNotification(_ notification: FfiNotification) {
        lock.lock()
        pluginTitles.append(notification.title)
        lock.unlock()
    }

    func showApprovalNotification(_ req: FfiApprovalRequest) {
        lock.lock()
        approvalIds.append(req.id)
        lock.unlock()
    }

    func cancelApprovalNotification(approvalId: String) {
        lock.lock()
        cancelledApprovalIds.append(approvalId)
        lock.unlock()
    }

    func showConsentNotification(_ req: FfiConsentRequest) {
        lock.lock()
        consentIds.append(req.id)
        lock.unlock()
    }
}

final class PlatformBridgeTests: XCTestCase {
    func testCryptoForwardingEventsAndPendingState() throws {
        let sink = RecordingNotificationSink()
        let log = DebugLogBuffer()
        let bridge = PlatformBridge(
            crypto: InMemoryKeychainCrypto(),
            notifications: sink,
            debugLog: log,
            enableApprovalTimers: false
        )

        let pub = bridge.devicePublicKey()
        XCTAssertEqual(pub.count, 65)
        let sig = try bridge.sign(data: Data("abc".utf8))
        XCTAssertEqual(sig.count, 64)
        let sealed = try bridge.seal(plaintext: Data("super_secret_value".utf8))
        XCTAssertEqual(try bridge.`open`(sealed: sealed), Data("super_secret_value".utf8))

        try bridge.notify(notification: FfiNotification(title: "Hello", body: "World"))
        XCTAssertEqual(sink.pluginTitles, ["Hello"])

        let approval = FfiApprovalRequest(
            id: "ap_1",
            requestId: "req_1",
            clientId: "client_1",
            profileId: "default",
            pluginId: "modile",
            tool: "submit_assignment",
            reason: "write",
            timeoutSecs: 45
        )
        bridge.requestApproval(req: approval)
        XCTAssertEqual(bridge.pendingApprovals.map(\.id), ["ap_1"])
        XCTAssertEqual(sink.approvalIds, ["ap_1"])

        bridge.clearPendingApproval(id: "ap_1")
        XCTAssertTrue(bridge.pendingApprovals.isEmpty)
        XCTAssertEqual(sink.cancelledApprovalIds, ["ap_1"])

        let consent = FfiConsentRequest(
            id: "c_1",
            clientId: "client_1",
            clientName: "Claude",
            redirectHost: "claude.ai",
            profileSlug: "default",
            scopes: ["tools:read"],
            matchCode: "42",
            expiresAt: 1_900_000_000
        )
        bridge.requestConsent(req: consent)
        XCTAssertEqual(bridge.pendingConsents.map(\.id), ["c_1"])
        bridge.clearPendingConsent(id: "c_1")
        XCTAssertTrue(bridge.pendingConsents.isEmpty)

        var seenEvent: FfiCoreEvent?
        bridge.addEventObserver { ev in seenEvent = ev }
        bridge.onEvent(ev: .started)
        XCTAssertEqual(seenEvent, .started)

        // Ensure secrets never appear in debug logs
        let combinedLogs = log.entries.map(\.message).joined(separator: "\n")
        XCTAssertFalse(combinedLogs.contains("super_secret_value"))
    }

    func testApprovalTimeoutAutoClearsAndCancelsNotification() async {
        let sink = RecordingNotificationSink()
        let bridge = PlatformBridge(
            crypto: InMemoryKeychainCrypto(),
            notifications: sink,
            enableApprovalTimers: true
        )
        let approval = FfiApprovalRequest(
            id: "ap_timeout",
            requestId: "req_t",
            clientId: "client_1",
            profileId: "default",
            pluginId: "modile",
            tool: "submit_assignment",
            reason: "write",
            timeoutSecs: 0
        )
        bridge.requestApproval(req: approval)
        try? await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertTrue(bridge.pendingApprovals.isEmpty)
        XCTAssertTrue(sink.cancelledApprovalIds.contains("ap_timeout"))
    }
}
