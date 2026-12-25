import XCTest
@testable import Yadori

private final class SilentNotificationSink: NotificationSink, @unchecked Sendable {
    func showPluginNotification(_ notification: FfiNotification) {}
    func showApprovalNotification(_ req: FfiApprovalRequest) {}
    func cancelApprovalNotification(approvalId: String) {}
    func showConsentNotification(_ req: FfiConsentRequest) {}
}

@MainActor
final class YadoriViewModelTests: XCTestCase {
    private func makeHarness() -> (YadoriViewModel, FakeYadoriCoreClient, PlatformBridge, DebugLogBuffer, UserDefaults, String) {
        let suiteName = "io.github.kurosiko.yadori.vm.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        let prefs = AppPreferences(defaults: defaults, defaultRelayUrl: "https://yadori.kurosiko.com")
        let fake = FakeYadoriCoreClient()
        let log = DebugLogBuffer()
        let bridge = PlatformBridge(
            crypto: InMemoryKeychainCrypto(),
            notifications: SilentNotificationSink(),
            debugLog: log,
            enableApprovalTimers: false
        )
        let vm = YadoriViewModel(client: fake, bridge: bridge, preferences: prefs, debugLog: log)
        return (vm, fake, bridge, log, defaults, suiteName)
    }

    func testBulkWriteToolsPolicyPreservesDenyAndProfileOverridesWhileClearingTempAllowUntilAsk() {
        let (vm, fake, _, _, defaults, suite) = makeHarness()
        defer { defaults.removePersistentDomain(forName: suite) }

        fake.plugins = [
            FfiPluginInfo(
                id: "modile",
                version: "1.0.0",
                name: "Modile",
                enabled: true,
                publisherKey: "pk",
                wasmSha256: "sha",
                toolCount: 2
            )
        ]
        fake.details["modile"] = FfiPluginDetail(
            id: "modile",
            version: "1.0.0",
            name: "Modile",
            description: "Moodle",
            enabled: true,
            publisherKey: "pk",
            wasmSha256: "sha",
            configSchemaJson: nil,
            configJson: "{}",
            declaredNetworkHosts: ["moodle.example.edu"],
            approvedNetwork: true,
            requestsStorage: false,
            approvedStorage: false,
            requestsNotifications: false,
            approvedNotifications: false,
            secrets: [],
            tools: [
                FfiPluginToolInfo(
                    name: "list_assignments",
                    title: nil,
                    description: nil,
                    readOnlyHint: true,
                    destructiveHint: false,
                    idempotentHint: true,
                    openWorldHint: true,
                    defaultPolicy: "allow",
                    effectiveDefaultPolicy: "allow",
                    globalPolicy: nil,
                    globalUntilTs: nil
                ),
                FfiPluginToolInfo(
                    name: "submit_assignment",
                    title: nil,
                    description: nil,
                    readOnlyHint: false,
                    destructiveHint: true,
                    idempotentHint: false,
                    openWorldHint: true,
                    defaultPolicy: "ask",
                    effectiveDefaultPolicy: "ask",
                    globalPolicy: nil,
                    globalUntilTs: nil
                ),
            ]
        )
        fake.policies = [
            FfiToolPolicyInfo(scope: "client:c1", pluginId: "modile", tool: "submit_assignment", policy: "allow_until_ask", untilTs: 1_900_000_000),
            FfiToolPolicyInfo(scope: "client:c2", pluginId: "modile", tool: "submit_assignment", policy: "deny", untilTs: nil),
            FfiToolPolicyInfo(scope: "profile:exam", pluginId: "modile", tool: "submit_assignment", policy: "ask", untilTs: nil),
        ]

        vm.setWriteToolsPolicy(pluginId: "modile", allowWithoutAsk: true)
        // Stale client temp allow_until_ask cleared; explicit deny and profile overrides preserved.
        XCTAssertFalse(fake.policies.contains { $0.scope == "client:c1" })
        XCTAssertTrue(fake.policies.contains { $0.scope == "client:c2" && $0.policy == "deny" })
        XCTAssertTrue(fake.policies.contains { $0.scope == "profile:exam" && $0.policy == "ask" })
        XCTAssertTrue(fake.policies.contains { $0.scope == "global" && $0.tool == "submit_assignment" && $0.policy == "allow" })
        XCTAssertFalse(fake.policies.contains { $0.tool == "list_assignments" })
    }

    func testSecretSaveIsWriteOnlyAndNeverLogged() {
        let (vm, fake, _, log, defaults, suite) = makeHarness()
        defer { defaults.removePersistentDomain(forName: suite) }

        let secretVal = "TOP_SECRET_MOODLE_TOKEN_XYZ"
        XCTAssertTrue(vm.savePluginSecret(id: "modile", key: "moodle_token", value: secretVal))
        XCTAssertEqual(fake.savedSecrets.count, 1)
        XCTAssertEqual(fake.savedSecrets[0].2, secretVal)

        let combinedLogs = log.entries.map(\.message).joined(separator: "\n")
        XCTAssertFalse(combinedLogs.contains(secretVal))
        XCTAssertFalse((vm.infoMessage ?? "").contains(secretVal))
    }

    func testInstallProfileGrantRevokeAndAuditExportWorkflows() async {
        let (vm, fake, bridge, _, defaults, suite) = makeHarness()
        defer { defaults.removePersistentDomain(forName: suite) }

        fake.previewToReturn = FfiInstallPreview(
            previewId: "pv_1",
            pluginId: "echo_http",
            name: "Echo HTTP",
            version: "0.2.0",
            description: "desc",
            publisherKey: "pk1",
            publisherFingerprint: "fp1",
            tofuStatus: .firstInstall,
            requiredNetworkHosts: ["example.com"],
            requestsStorage: false,
            requestsNotifications: false,
            secrets: [],
            tools: [FfiToolPreview(name: "fetch", readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: true)],
            warnings: []
        )

        await vm.inspectPackageBytes(Data([1, 2, 3]))
        XCTAssertEqual(vm.pendingInstallPreview?.pluginId, "echo_http")

        let installed = await vm.confirmInstallPackage(
            decisions: FfiPermissionDecisions(network: true, storage: false, notifications: false)
        )
        XCTAssertTrue(installed)
        XCTAssertTrue(vm.profiles.first(where: { $0.slug == "default" })?.pluginIds.contains("echo_http") == true)

        vm.createProfile(slug: "university", name: "University")
        XCTAssertTrue(vm.profiles.contains { $0.slug == "university" })

        fake.grants = [
            FfiGrantInfo(
                id: "g_1",
                clientId: "c1",
                clientName: "Claude",
                profileId: "default",
                scopes: ["tools:read"],
                createdAt: 1,
                expiresAt: 2_000_000_000,
                revokedAt: nil
            )
        ]
        await vm.revokeGrant(grantId: "g_1")
        XCTAssertEqual(fake.revokedGrants, ["g_1"])

        let req = FfiApprovalRequest(
            id: "ap_always",
            requestId: "r_1",
            clientId: "c_claude",
            profileId: "default",
            pluginId: "echo_http",
            tool: "fetch",
            reason: "write",
            timeoutSecs: 45
        )
        bridge.requestApproval(req: req)
        vm.approveAlways(req: req)
        XCTAssertTrue(fake.policies.contains { $0.scope == "client:c_claude" && $0.policy == "allow" })
        XCTAssertEqual(fake.resolvedApprovals.last?.1, .allowOnce)

        let exported = try? vm.exportFilteredAuditJsonl().get()
        XCTAssertEqual(exported, "{\"id\":1}\n")
    }
}
