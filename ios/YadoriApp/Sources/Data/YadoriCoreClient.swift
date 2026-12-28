import Foundation

protocol YadoriCoreClient: Sendable {
    func start() async throws
    func stop() async
    func status() -> FfiCoreStatus
    func onPush(data: [String: String]) async throws
    func connectTunnel(relayUrl: String, reason: FfiConnectReason) async throws -> String
    func disconnectTunnel() async
    func triggerReconnect()
    func updateFcmToken(_ fcmToken: String) async throws
    func updateApnsToken(_ apnsToken: String, sandbox: Bool) async throws
    func setFrameRecorder(path: String, recordBodies: Bool) throws
    func inspectPackage(bytes: Data) async throws -> FfiInstallPreview
    func installPackage(previewId: String, decisions: FfiPermissionDecisions) async throws -> FfiPluginInfo
    func installPackageDirect(bytes: Data, decisions: FfiPermissionDecisions) async throws -> FfiPluginInfo
    func uninstallPlugin(id: String) async throws
    func listPlugins() throws -> [FfiPluginInfo]
    func getPluginDetail(id: String) throws -> FfiPluginDetail
    func setPluginEnabled(id: String, enabled: Bool) async throws
    func setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) throws
    func deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) throws
    func listToolPolicies() throws -> [FfiToolPolicyInfo]
    func setPluginConfig(id: String, configJson: String) throws
    func setPluginSecret(id: String, key: String, value: String) throws
    func listProfiles() throws -> [FfiProfileInfo]
    func upsertProfile(id: String, slug: String, name: String) throws -> FfiProfileInfo
    func setProfilePlugins(profileId: String, pluginIds: [String]) throws
    func deleteProfile(id: String) throws
    func endpointUrl(profileSlug: String) throws -> String
    func listGrants() throws -> [FfiGrantInfo]
    func revokeGrant(id: String) async throws
    func resolveApproval(id: String, decision: FfiApprovalDecision)
    func resolveConsent(id: String, approved: Bool)
    func queryAudit(query: FfiAuditQuery) throws -> [FfiAuditEntry]
    func exportAuditJsonl(query: FfiAuditQuery) throws -> String
}

/// UniFFI-backed client that executes blocking Rust FFI operations on a dedicated background queue
/// so SwiftUI `@MainActor` stays responsive.
final class UniFfiYadoriCoreClient: YadoriCoreClient, @unchecked Sendable {
    private let handle: YadoriCoreHandle
    private let queue = DispatchQueue(label: "com.yadori.core.ffi", qos: .userInitiated, attributes: .concurrent)

    init(handle: YadoriCoreHandle) {
        self.handle = handle
    }

    private func runAsync<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            queue.async {
                do {
                    continuation.resume(returning: try work())
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    private func runAsyncNoThrow(_ work: @escaping @Sendable () -> Void) async {
        await withCheckedContinuation { continuation in
            queue.async {
                work()
                continuation.resume()
            }
        }
    }

    func start() async throws {
        try await runAsync { [handle] in try handle.start() }
    }

    func stop() async {
        await runAsyncNoThrow { [handle] in handle.stop() }
    }

    func status() -> FfiCoreStatus {
        handle.status()
    }

    func onPush(data: [String: String]) async throws {
        try await runAsync { [handle] in try handle.onPush(data: data) }
    }

    func connectTunnel(relayUrl: String, reason: FfiConnectReason) async throws -> String {
        try await runAsync { [handle] in try handle.connectTunnel(relayUrl: relayUrl, reason: reason) }
    }

    func disconnectTunnel() async {
        await runAsyncNoThrow { [handle] in handle.disconnectTunnel() }
    }

    func triggerReconnect() {
        handle.triggerReconnect()
    }

    func updateFcmToken(_ fcmToken: String) async throws {
        try await runAsync { [handle] in try handle.updateFcmToken(fcmToken: fcmToken) }
    }

    func updateApnsToken(_ apnsToken: String, sandbox: Bool) async throws {
        try await runAsync { [handle] in try handle.updateApnsToken(apnsToken: apnsToken, sandbox: sandbox) }
    }

    func setFrameRecorder(path: String, recordBodies: Bool) throws {
        try handle.setFrameRecorder(path: path, recordBodies: recordBodies)
    }

    func inspectPackage(bytes: Data) async throws -> FfiInstallPreview {
        try await runAsync { [handle] in try handle.inspectPackage(bytes: bytes) }
    }

    func installPackage(previewId: String, decisions: FfiPermissionDecisions) async throws -> FfiPluginInfo {
        try await runAsync { [handle] in try handle.installPackage(previewId: previewId, decisions: decisions) }
    }

    func installPackageDirect(bytes: Data, decisions: FfiPermissionDecisions) async throws -> FfiPluginInfo {
        try await runAsync { [handle] in try handle.installPackageDirect(bytes: bytes, decisions: decisions) }
    }

    func uninstallPlugin(id: String) async throws {
        try await runAsync { [handle] in try handle.uninstallPlugin(id: id) }
    }

    func listPlugins() throws -> [FfiPluginInfo] {
        try handle.listPlugins()
    }

    func getPluginDetail(id: String) throws -> FfiPluginDetail {
        try handle.getPluginDetail(id: id)
    }

    func setPluginEnabled(id: String, enabled: Bool) async throws {
        try await runAsync { [handle] in try handle.setPluginEnabled(id: id, enabled: enabled) }
    }

    func setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) throws {
        try handle.setToolPolicy(scope: scope, pluginId: pluginId, tool: tool, rule: rule)
    }

    func deleteToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) throws {
        try handle.deleteToolPolicy(scope: scope, pluginId: pluginId, tool: tool)
    }

    func listToolPolicies() throws -> [FfiToolPolicyInfo] {
        try handle.listToolPolicies()
    }

    func setPluginConfig(id: String, configJson: String) throws {
        try handle.setPluginConfig(id: id, configJson: configJson)
    }

    func setPluginSecret(id: String, key: String, value: String) throws {
        try handle.setPluginSecret(id: id, key: key, value: value)
    }

    func listProfiles() throws -> [FfiProfileInfo] {
        try handle.listProfiles()
    }

    func upsertProfile(id: String, slug: String, name: String) throws -> FfiProfileInfo {
        try handle.upsertProfile(id: id, slug: slug, name: name)
    }

    func setProfilePlugins(profileId: String, pluginIds: [String]) throws {
        try handle.setProfilePlugins(profileId: profileId, pluginIds: pluginIds)
    }

    func deleteProfile(id: String) throws {
        try handle.deleteProfile(id: id)
    }

    func endpointUrl(profileSlug: String) throws -> String {
        try handle.endpointUrl(profileSlug: profileSlug)
    }

    func listGrants() throws -> [FfiGrantInfo] {
        try handle.listGrants()
    }

    func revokeGrant(id: String) async throws {
        try await runAsync { [handle] in try handle.revokeGrant(id: id) }
    }

    func resolveApproval(id: String, decision: FfiApprovalDecision) {
        handle.resolveApproval(id: id, decision: decision)
    }

    func resolveConsent(id: String, approved: Bool) {
        handle.resolveConsent(id: id, approved: approved)
    }

    func queryAudit(query: FfiAuditQuery) throws -> [FfiAuditEntry] {
        try handle.queryAudit(q: query)
    }

    func exportAuditJsonl(query: FfiAuditQuery) throws -> String {
        try handle.exportAuditJsonl(q: query)
    }
}
