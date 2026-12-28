import Foundation
import Observation

func L(_ key: String) -> String {
    NSLocalizedString(key, comment: "")
}

func L(_ key: String, _ args: CVarArg...) -> String {
    String(format: NSLocalizedString(key, comment: ""), arguments: args)
}

struct AuditFilterState: Equatable, Sendable {
    var pluginId: String? = nil
    var profileId: String? = nil
    var clientId: String? = nil
    var decision: String? = nil

    func toQuery(limit: UInt32? = Self.defaultAuditLimit) -> FfiAuditQuery {
        FfiAuditQuery(
            pluginId: pluginId.flatMap { $0.isEmpty ? nil : $0 },
            profileId: profileId.flatMap { $0.isEmpty ? nil : $0 },
            clientId: clientId.flatMap { $0.isEmpty ? nil : $0 },
            decision: decision.flatMap { $0.isEmpty ? nil : $0 },
            sinceTs: nil,
            untilTs: nil,
            limit: limit
        )
    }

    static let defaultAuditLimit: UInt32 = 100
    static let exportAuditLimit: UInt32 = 10_000
}

/// `@Observable` state holder matching Android `YadoriViewModel.kt`.
/// Security invariant: secret values are forwarded straight to Rust sealing and NEVER retained in state or logs.
@MainActor
@Observable
final class YadoriViewModel {
    static let maxPackageBytes = 50 * 1024 * 1024
    static let catalogRefreshMessage =
        "Catalog updated. Refresh the connection in your AI client if tools are cached."

    private let client: YadoriCoreClient
    private let bridge: PlatformBridge
    private let preferences: AppPreferences
    private let debugLog: DebugLogBuffer?

    var status = FfiCoreStatus(
        running: false,
        executionMode: "pulley",
        tunnelState: "disconnected",
        deviceId: nil,
        relayUrl: nil,
        pluginCount: 0,
        enabledPluginCount: 0,
        toolCount: 0
    )
    var plugins: [FfiPluginInfo] = []
    var pluginDetails: [String: FfiPluginDetail] = [:]
    var toolPolicies: [FfiToolPolicyInfo] = []
    var profiles: [FfiProfileInfo] = []
    var grants: [FfiGrantInfo] = []
    var recentAudit: [FfiAuditEntry] = []
    var auditEntries: [FfiAuditEntry] = []
    var auditFilter = AuditFilterState()
    var pendingApprovals: [FfiApprovalRequest] = []
    var pendingConsents: [FfiConsentRequest] = []
    var pendingInstallPreview: FfiInstallPreview?
    var activeConsentId: String?
    var showConsentSheet = false
    var catalogRefreshNotice: String?
    var endpointUrls: [String: String] = [:]
    var relayUrl: String
    var keepScreenAwake: Bool
    var autoConnectOnLaunch: Bool
    var requireBiometricsForConsent: Bool
    var apnsRegistered: Bool
    var apnsSandbox: Bool
    var errorMessage: String?
    var infoMessage: String?

    init(
        client: YadoriCoreClient,
        bridge: PlatformBridge,
        preferences: AppPreferences,
        debugLog: DebugLogBuffer? = nil
    ) {
        self.client = client
        self.bridge = bridge
        self.preferences = preferences
        self.debugLog = debugLog
        self.relayUrl = preferences.relayUrl
        self.keepScreenAwake = preferences.keepScreenAwake
        self.autoConnectOnLaunch = preferences.autoConnectOnLaunch
        self.requireBiometricsForConsent = preferences.requireBiometricsForConsent
        self.apnsRegistered = preferences.apnsToken != nil
        self.apnsSandbox = preferences.apnsSandbox
    }

    func refresh() {
        do {
            let st = client.status()
            let pluginList = try client.listPlugins()
            var details: [String: FfiPluginDetail] = [:]
            for plugin in pluginList {
                if let detail = try? client.getPluginDetail(id: plugin.id) {
                    details[plugin.id] = detail
                }
            }
            let policies = try client.listToolPolicies()
            let profileList = try client.listProfiles()
            let grantList = try client.listGrants()
            let recent = try client.queryAudit(
                query: FfiAuditQuery(
                    pluginId: nil,
                    profileId: nil,
                    clientId: nil,
                    decision: nil,
                    sinceTs: nil,
                    untilTs: nil,
                    limit: 10
                )
            )
            let filtered = try client.queryAudit(query: auditFilter.toQuery())
            var urls: [String: String] = [:]
            for profile in profileList {
                if let url = try? client.endpointUrl(profileSlug: profile.slug) {
                    urls[profile.slug] = url
                }
            }

            status = st
            plugins = pluginList
            pluginDetails = details
            toolPolicies = policies
            profiles = profileList
            grants = grantList
            recentAudit = recent
            auditEntries = filtered
            pendingApprovals = bridge.pendingApprovals
            pendingConsents = bridge.pendingConsents
            endpointUrls = urls
            relayUrl = preferences.relayUrl
            apnsRegistered = preferences.apnsToken != nil
            apnsSandbox = preferences.apnsSandbox
        } catch {
            setError(error)
        }
    }

    func setKeepScreenAwake(_ enabled: Bool) {
        keepScreenAwake = enabled
        preferences.keepScreenAwake = enabled
    }

    func setAutoConnectOnLaunch(_ enabled: Bool) {
        autoConnectOnLaunch = enabled
        preferences.autoConnectOnLaunch = enabled
    }

    func setRequireBiometricsForConsent(_ enabled: Bool) {
        requireBiometricsForConsent = enabled
        preferences.requireBiometricsForConsent = enabled
    }

    func saveRelayUrl(_ normalizedUrl: String) {
        if normalizedUrl == preferences.defaultRelayUrl {
            preferences.resetRelayUrlToDefault()
        } else {
            preferences.relayUrl = normalizedUrl
        }
        relayUrl = preferences.relayUrl
        refresh()
    }

    func connect(relayUrl: String? = nil, reason: FfiConnectReason = .user) async {
        let target = (relayUrl ?? preferences.relayUrl).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else {
            errorMessage = "Relay URL is required"
            return
        }
        do {
            _ = try await client.connectTunnel(relayUrl: target, reason: reason)
            if let token = preferences.apnsToken, !token.isEmpty {
                try? await client.updateApnsToken(token, sandbox: preferences.apnsSandbox)
            }
            refresh()
        } catch {
            setError(error)
        }
    }

    func disconnect() async {
        await client.disconnectTunnel()
        refresh()
    }

    func inspectPackageFile(url: URL) async {
        let accessing = url.startAccessingSecurityScopedResource()
        defer {
            if accessing {
                url.stopAccessingSecurityScopedResource()
            }
        }
        do {
            let values = try url.resourceValues(forKeys: [.fileSizeKey])
            if let fileSize = values.fileSize, fileSize > Self.maxPackageBytes {
                errorMessage = "Package exceeds 50 MB limit"
                return
            }
            let bytes = try Data(contentsOf: url)
            await inspectPackageBytes(bytes)
        } catch {
            errorMessage = L("package_read_failed", error.localizedDescription)
        }
    }

    func inspectPackageBytes(_ bytes: Data) async {
        guard !bytes.isEmpty else {
            errorMessage = "Package file is empty"
            return
        }
        guard bytes.count <= Self.maxPackageBytes else {
            errorMessage = "Package exceeds 50 MB limit"
            return
        }
        do {
            let preview = try await client.inspectPackage(bytes: bytes)
            debugLog?.append(
                tag: "plugin",
                level: "I",
                message: "inspected package id=\(preview.pluginId) version=\(preview.version)"
            )
            pendingInstallPreview = preview
        } catch {
            setError(error)
        }
    }

    func dismissInstallPreview() {
        pendingInstallPreview = nil
    }

    @discardableResult
    func confirmInstallPackage(
        decisions: FfiPermissionDecisions,
        assignToDefaultProfile: Bool = true
    ) async -> Bool {
        guard let preview = pendingInstallPreview else { return false }
        do {
            let info = try await client.installPackage(previewId: preview.previewId, decisions: decisions)
            if assignToDefaultProfile {
                if let defaultProfile = try client.listProfiles().first(where: { $0.slug == "default" }),
                   !defaultProfile.pluginIds.contains(info.id) {
                    try client.setProfilePlugins(
                        profileId: defaultProfile.id,
                        pluginIds: defaultProfile.pluginIds + [info.id]
                    )
                }
            }
            debugLog?.append(
                tag: "plugin",
                level: "I",
                message: "installed plugin id=\(info.id) version=\(info.version)"
            )
            pendingInstallPreview = nil
            infoMessage = "Installed \(info.name) v\(info.version)"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
            return true
        } catch {
            setError(error)
            return false
        }
    }

    func setPluginEnabled(id: String, enabled: Bool) async {
        do {
            try await client.setPluginEnabled(id: id, enabled: enabled)
            debugLog?.append(tag: "plugin", level: "I", message: "plugin id=\(id) enabled=\(enabled)")
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    func uninstallPlugin(id: String) async {
        do {
            try await client.uninstallPlugin(id: id)
            debugLog?.append(tag: "plugin", level: "I", message: "uninstalled plugin id=\(id)")
            infoMessage = "Uninstalled \(id)"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    func setToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) {
        do {
            try client.setToolPolicy(scope: scope, pluginId: pluginId, tool: tool, rule: rule)
            if case .global = scope, case .allow = rule {
                try clearTemporaryAskOverridesForTool(pluginId: pluginId, tool: tool)
            }
            debugLog?.append(
                tag: "policy",
                level: "I",
                message: "set policy plugin=\(pluginId) tool=\(tool) scope=\(scopeLabel(scope))"
            )
            infoMessage = "Updated policy for \(pluginId).\(tool)"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    /// Bulk-sets all write tools (`!readOnlyHint`) for a plugin to global `Allow` or resets to `ask`.
    /// Clears stale temporary `client:*` `allow_until_ask` rows while strictly preserving explicit
    /// `deny`, `allow_until_deny`, `ask`, and `profile:` rules.
    func setWriteToolsPolicy(pluginId: String, allowWithoutAsk: Bool) {
        do {
            let detail = try client.getPluginDetail(id: pluginId)
            let writeTools = detail.tools.filter { !$0.readOnlyHint }
            guard !writeTools.isEmpty else { return }
            for tool in writeTools {
                if allowWithoutAsk {
                    try client.setToolPolicy(
                        scope: .global,
                        pluginId: pluginId,
                        tool: tool.name,
                        rule: .allow
                    )
                } else {
                    try client.deleteToolPolicy(
                        scope: .global,
                        pluginId: pluginId,
                        tool: tool.name
                    )
                }
                try clearTemporaryAskOverridesForTool(pluginId: pluginId, tool: tool.name)
            }
            let action = allowWithoutAsk ? "allow" : "reset_to_ask"
            debugLog?.append(
                tag: "policy",
                level: "I",
                message: "bulk write policy plugin=\(pluginId) action=\(action) count=\(writeTools.count)"
            )
            infoMessage = allowWithoutAsk
                ? "Allowed \(writeTools.count) write tools for \(pluginId)"
                : "Reset \(writeTools.count) write tools to ask for \(pluginId)"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    private func clearTemporaryAskOverridesForTool(pluginId: String, tool: String) throws {
        let stale = try client.listToolPolicies().filter { row in
            row.scope.hasPrefix("client:") &&
                row.pluginId == pluginId &&
                row.tool == tool &&
                row.policy == "allow_until_ask"
        }
        for row in stale {
            let clientId = String(row.scope.dropFirst("client:".count))
            try client.deleteToolPolicy(scope: .client(id: clientId), pluginId: pluginId, tool: tool)
        }
    }

    func resetToolPolicy(scope: FfiPolicyScope, pluginId: String, tool: String) {
        do {
            try client.deleteToolPolicy(scope: scope, pluginId: pluginId, tool: tool)
            debugLog?.append(
                tag: "policy",
                level: "I",
                message: "reset policy plugin=\(pluginId) tool=\(tool) scope=\(scopeLabel(scope))"
            )
            infoMessage = "Reset policy for \(pluginId).\(tool)"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    @discardableResult
    func savePluginConfig(id: String, configJson: String) -> Bool {
        do {
            try client.setPluginConfig(id: id, configJson: configJson)
            debugLog?.append(tag: "plugin", level: "I", message: "saved config for plugin=\(id)")
            infoMessage = "Configuration saved"
            refresh()
            return true
        } catch {
            setError(error)
            return false
        }
    }

    @discardableResult
    func savePluginSecret(id: String, key: String, value: String) -> Bool {
        guard !value.isEmpty else {
            errorMessage = "Secret value cannot be empty"
            return false
        }
        do {
            try client.setPluginSecret(id: id, key: key, value: value)
            debugLog?.append(tag: "plugin", level: "I", message: "updated secret key=\(key) for plugin=\(id)")
            infoMessage = "Secret updated: \(key)"
            refresh()
            return true
        } catch {
            setError(error)
            return false
        }
    }

    func createProfile(slug: String, name: String) {
        let cleanSlug = slug.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanName = trimmedName.isEmpty ? cleanSlug : trimmedName
        guard cleanSlug.range(of: "^[a-z0-9][a-z0-9-]{0,31}$", options: .regularExpression) != nil else {
            errorMessage = "Invalid profile slug"
            return
        }
        do {
            _ = try client.upsertProfile(id: cleanSlug, slug: cleanSlug, name: cleanName)
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    func updateProfile(id: String, slug: String, name: String, pluginIds: [String]) {
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanName = trimmedName.isEmpty ? slug : trimmedName
        do {
            _ = try client.upsertProfile(id: id, slug: slug, name: cleanName)
            try client.setProfilePlugins(profileId: id, pluginIds: pluginIds)
            debugLog?.append(
                tag: "profile",
                level: "I",
                message: "updated profile slug=\(slug) plugins=\(pluginIds.count)"
            )
            infoMessage = "Profile updated: \(cleanName)"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    func deleteProfile(id: String) {
        do {
            try client.deleteProfile(id: id)
            debugLog?.append(tag: "profile", level: "I", message: "deleted profile id=\(id)")
            infoMessage = "Profile deleted"
            catalogRefreshNotice = Self.catalogRefreshMessage
            refresh()
        } catch {
            setError(error)
        }
    }

    func resendProfileCatalog(profile: FfiProfileInfo) {
        do {
            _ = try client.upsertProfile(id: profile.id, slug: profile.slug, name: profile.name)
            debugLog?.append(tag: "profile", level: "I", message: "catalog resend requested slug=\(profile.slug)")
            catalogRefreshNotice = Self.catalogRefreshMessage
            infoMessage = "Catalog refreshed: \(profile.slug)"
            refresh()
        } catch {
            setError(error)
        }
    }

    func dismissCatalogRefreshNotice() {
        catalogRefreshNotice = nil
    }

    func revokeGrant(grantId: String) async {
        do {
            try await client.revokeGrant(id: grantId)
            refresh()
        } catch {
            setError(error)
        }
    }

    func resolveApproval(approvalId: String, decision: FfiApprovalDecision) {
        client.resolveApproval(id: approvalId, decision: decision)
        bridge.clearPendingApproval(id: approvalId)
        refresh()
    }

    func approveAlways(req: FfiApprovalRequest) {
        do {
            try client.setToolPolicy(
                scope: .client(id: req.clientId),
                pluginId: req.pluginId,
                tool: req.tool,
                rule: .allow
            )
            client.resolveApproval(id: req.id, decision: .allowOnce)
            bridge.clearPendingApproval(id: req.id)
            debugLog?.append(
                tag: "policy",
                level: "I",
                message: "always allowed plugin=\(req.pluginId) tool=\(req.tool) client=\(req.clientId)"
            )
            infoMessage = "Always allowed \(req.pluginId).\(req.tool) for client"
            refresh()
        } catch {
            setError(error)
        }
    }

    func openConsent(consentId: String?) {
        activeConsentId = consentId
        showConsentSheet = true
        refresh()
    }

    func resolveConsent(consentId: String, approved: Bool) {
        client.resolveConsent(id: consentId, approved: approved)
        bridge.clearPendingConsent(id: consentId)
        showConsentSheet = false
        activeConsentId = nil
        refresh()
    }

    func updateAuditFilter(_ filter: AuditFilterState) {
        auditFilter = filter
        do {
            auditEntries = try client.queryAudit(query: filter.toQuery())
        } catch {
            setError(error)
        }
    }

    func exportFilteredAuditJsonl() -> Result<String, Error> {
        do {
            return .success(try client.exportAuditJsonl(query: auditFilter.toQuery(limit: AuditFilterState.exportAuditLimit)))
        } catch {
            setError(error)
            return .failure(error)
        }
    }

    @discardableResult
    func dumpStatusMessage() -> String {
        let st = client.status()
        let msg = "running=\(st.running) engine=\(st.executionMode) tunnel=\(st.tunnelState) " +
            "plugins=\(st.enabledPluginCount)/\(st.pluginCount) tools=\(st.toolCount) " +
            "device=\(st.deviceId ?? "unregistered")"
        infoMessage = msg
        return msg
    }

    func clearMessages() {
        errorMessage = nil
        infoMessage = nil
    }

    private func setError(_ error: Error) {
        let message = error.localizedDescription
        debugLog?.append(tag: "vm", level: "E", message: message)
        errorMessage = message
    }

    private func scopeLabel(_ scope: FfiPolicyScope) -> String {
        switch scope {
        case .global:
            return "global"
        case .profile(let slug):
            return "profile:\(slug)"
        case .client(let id):
            return "client:\(id)"
        }
    }

    static func formatRemainingSeconds(
        untilTs: Int64,
        nowTs: Int64 = Int64(Date().timeIntervalSince1970)
    ) -> String {
        let remaining = max(0, untilTs - nowTs)
        if remaining <= 0 { return "expired" }
        let hours = remaining / 3600
        let minutes = (remaining % 3600) / 60
        let seconds = remaining % 60
        if hours > 0 {
            return "\(hours)h \(minutes)m"
        } else if minutes > 0 {
            return "\(minutes)m \(seconds)s"
        } else {
            return "\(seconds)s"
        }
    }
}
