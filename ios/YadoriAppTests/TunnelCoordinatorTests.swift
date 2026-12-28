import XCTest
@testable import Yadori

final class FakeYadoriCoreClient: YadoriCoreClient, @unchecked Sendable {
    var currentStatus = FfiCoreStatus(
        running: true,
        executionMode: "pulley",
        tunnelState: "disconnected",
        deviceId: "dev_test",
        relayUrl: nil,
        pluginCount: 0,
        enabledPluginCount: 0,
        toolCount: 0
    )
    var plugins: [FfiPluginInfo] = []
    var details: [String: FfiPluginDetail] = [:]
    var policies: [FfiToolPolicyInfo] = []
    var profiles: [FfiProfileInfo] = [
        FfiProfileInfo(id: "default", slug: "default", name: "Default", pluginIds: [])
    ]
    var grants: [FfiGrantInfo] = []
    var audits: [FfiAuditEntry] = []
    var previewToReturn: FfiInstallPreview?

    var connectCalls: [(String, FfiConnectReason)] = []
    var connectFailuresRemaining = 0
    var disconnectCount = 0
    var onPushShouldFail = false
    var onPushCalls = 0
    var apnsUpdates: [(String, Bool)] = []
    var savedSecrets: [(String, String, String)] = []
    var resolvedApprovals: [(String, FfiApprovalDecision)] = []
    var resolvedConsents: [(String, Bool)] = []
    var revokedGrants: [String] = []
    var exportedJsonl = "{\"id\":1}\n"

    func start() async throws { currentStatus.running = true }
    func stop() async { currentStatus.running = false }
    func status() -> FfiCoreStatus { currentStatus }

    func onPush(data: [String: String]) async throws {
        onPushCalls += 1
        if onPushShouldFail {
            throw FfiError.Platform(msg: "push failed")
        }
    }

    func connectTunnel(relayUrl: String, reason: FfiConnectReason) async throws -> String {
        connectCalls.append((relayUrl, reason))
        if connectFailuresRemaining > 0 {
            connectFailuresRemaining -= 1
            throw FfiError.Platform(msg: "network down")
        }
        currentStatus.tunnelState = "connected"
        currentStatus.relayUrl = relayUrl
        return "dev_test"
    }

    func disconnectTunnel() async {
        disconnectCount += 1
        currentStatus.tunnelState = "disconnected"
    }

    func triggerReconnect() {}
    func updateFcmToken(_ fcmToken: String) async throws {}

    func updateApnsToken(_ apnsToken: String, sandbox: Bool) async throws {
        apnsUpdates.append((apnsToken, sandbox))
    }

    func setFrameRecorder(path: String, recordBodies: Bool) throws {}

    func inspectPackage(bytes: Data) async throws -> FfiInstallPreview {
        guard let preview = previewToReturn else {
            throw FfiError.Package(msg: "no preview configured")
        }
        return preview
    }

    func installPackage(previewId: String, decisions: FfiPermissionDecisions) async throws -> FfiPluginInfo {
        let info = FfiPluginInfo(
            id: previewToReturn?.pluginId ?? "demo",
            version: previewToReturn?.version ?? "1.0.0",
            name: previewToReturn?.name ?? "Demo",
            enabled: true,
            publisherKey: previewToReturn?.publisherKey ?? "pk",
            wasmSha256: "sha",
            toolCount: UInt32(previewToReturn?.tools.count ?? 0)
        )
        plugins.removeAll { $0.id == info.id }
        plugins.append(info)
        return info
    }

    func installPackageDirect(bytes: Data, decisions: FfiPermissionDecisions) async throws -> FfiPluginInfo {
        try await installPackage(previewId: "direct", decisions: decisions)
    }

    func uninstallPlugin(id: String) async throws {
        plugins.removeAll { $0.id == id }
        details.removeValue(forKey: id)
    }

    func listPlugins() throws -> [FfiPluginInfo] { plugins }
    func getPluginDetail(id: String) throws -> FfiPluginDetail {
        guard let d = details[id] else { throw FfiError.NotFound(msg: id) }
        return d
    }

    func setPluginEnabled(id: String, enabled: Bool) async throws {
        if let idx = plugins.firstIndex(where: { $0.id == id }) {
            plugins[idx].enabled = enabled
        }
    }

    func setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) throws {
        let scopeStr: String
        switch scope {
        case .global: scopeStr = "global"
        case .profile(let slug): scopeStr = "profile:\(slug)"
        case .client(let id): scopeStr = "client:\(id)"
        }
        policies.removeAll { $0.scope == scopeStr && $0.pluginId == pluginId && $0.tool == tool }
        let policyName: String
        let untilTs: Int64?
        switch rule {
        case .allow:
            policyName = "allow"
            untilTs = nil
        case .ask:
            policyName = "ask"
            untilTs = nil
        case .deny:
            policyName = "deny"
            untilTs = nil
        case .allowUntil(let expiresAt, let fallbackDeny):
            policyName = fallbackDeny ? "allow_until_deny" : "allow_until_ask"
            untilTs = expiresAt
        }
        policies.append(FfiToolPolicyInfo(scope: scopeStr, pluginId: pluginId, tool: tool, policy: policyName, untilTs: untilTs))
    }

    func deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) throws {
        let scopeStr: String
        switch scope {
        case .global: scopeStr = "global"
        case .profile(let slug): scopeStr = "profile:\(slug)"
        case .client(let id): scopeStr = "client:\(id)"
        }
        policies.removeAll { $0.scope == scopeStr && $0.pluginId == pluginId && $0.tool == tool }
    }

    func listToolPolicies() throws -> [FfiToolPolicyInfo] { policies }
    func setPluginConfig(id: String, configJson: String) throws {}

    func setPluginSecret(id: String, key: String, value: String) throws {
        savedSecrets.append((id, key, value))
    }

    func listProfiles() throws -> [FfiProfileInfo] { profiles }

    func upsertProfile(id: String, slug: String, name: String) throws -> FfiProfileInfo {
        let existingIds = profiles.first(where: { $0.id == id })?.pluginIds ?? []
        let info = FfiProfileInfo(id: id, slug: slug, name: name, pluginIds: existingIds)
        profiles.removeAll { $0.id == id }
        profiles.append(info)
        return info
    }

    func setProfilePlugins(profileId: String, pluginIds: [String]) throws {
        if let idx = profiles.firstIndex(where: { $0.id == profileId }) {
            profiles[idx].pluginIds = pluginIds
        }
    }

    func deleteProfile(id: String) throws {
        profiles.removeAll { $0.id == id }
    }

    func endpointUrl(profileSlug: String) throws -> String {
        guard let relay = currentStatus.relayUrl else {
            throw FfiError.Invalid(msg: "not registered")
        }
        return "\(relay)/d/dev_test/p/\(profileSlug)/mcp"
    }

    func listGrants() throws -> [FfiGrantInfo] { grants }

    func revokeGrant(id: String) async throws {
        revokedGrants.append(id)
        if let idx = grants.firstIndex(where: { $0.id == id }) {
            grants[idx].revokedAt = 1_800_000_000
        }
    }

    func resolveApproval(id: String, decision: FfiApprovalDecision) {
        resolvedApprovals.append((id, decision))
    }

    func resolveConsent(id: String, approved: Bool) {
        resolvedConsents.append((id, approved))
    }

    func queryAudit(query: FfiAuditQuery) throws -> [FfiAuditEntry] {
        audits.filter { entry in
            if let p = query.pluginId, entry.pluginId != p { return false }
            if let d = query.decision, entry.decision != d { return false }
            return true
        }
    }

    func exportAuditJsonl(query: FfiAuditQuery) throws -> String {
        exportedJsonl
    }
}

final class TunnelCoordinatorTests: XCTestCase {
    func testConnectIfNeededDeduplicatesActiveSameRelayAndSyncsApnsTokenWithoutLoggingToken() async throws {
        let fake = FakeYadoriCoreClient()
        let log = DebugLogBuffer()
        let coord = TunnelCoordinator(clientProvider: { fake }, debugLog: log)
        let token = String(repeating: "ab", count: 32)

        let first = try await coord.connectIfNeeded(
            relayUrl: "https://yadori.kurosiko.com",
            reason: .user,
            apnsToken: token,
            apnsSandbox: true
        )
        XCTAssertTrue(first)
        XCTAssertEqual(fake.connectCalls.count, 1)
        XCTAssertEqual(fake.apnsUpdates.count, 1)

        // Second call with same active relay skips duplicate connectTunnel
        let second = try await coord.connectIfNeeded(
            relayUrl: "https://yadori.kurosiko.com",
            reason: .startup,
            apnsToken: token,
            apnsSandbox: true
        )
        XCTAssertTrue(second)
        XCTAssertEqual(fake.connectCalls.count, 1)
        XCTAssertEqual(fake.apnsUpdates.count, 2)

        let logged = log.entries.map(\.message).joined(separator: "\n")
        XCTAssertFalse(logged.contains(token))
    }

    func testConnectWithRetrySucceedsAfterTransientFailures() async {
        let fake = FakeYadoriCoreClient()
        fake.connectFailuresRemaining = 2
        let coord = TunnelCoordinator(clientProvider: { fake })

        let ok = await coord.connectWithRetry(
            relayUrl: "https://yadori.kurosiko.com",
            reason: .startup,
            apnsToken: nil,
            apnsSandbox: true,
            retryDelaysNs: [1_000_000, 1_000_000],
            waitBeforeRetry: { _ in }
        )
        XCTAssertTrue(ok)
        XCTAssertEqual(fake.connectCalls.count, 3)
    }

    func testHandleWakeFallsBackToConnectTunnelWhenOnPushFails() async {
        let fake = FakeYadoriCoreClient()
        fake.onPushShouldFail = true
        let coord = TunnelCoordinator(clientProvider: { fake })

        let ok = await coord.handleWake(
            data: ["t": "wake", "rid": "r1"],
            fallbackRelayUrl: "https://yadori.kurosiko.com",
            apnsToken: nil,
            apnsSandbox: false
        )
        XCTAssertTrue(ok)
        XCTAssertEqual(fake.onPushCalls, 1)
        XCTAssertEqual(fake.connectCalls.count, 1)
        XCTAssertEqual(fake.connectCalls[0].1, .pushWake)
    }
}
