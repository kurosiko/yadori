import SwiftUI
import UIKit

private struct QrUrlTarget: Identifiable {
    let url: String
    var id: String { url }
}

private struct ProfileEditTarget: Identifiable {
    let profile: FfiProfileInfo
    var id: String { profile.id }
}

struct ConnectionsView: View {
    @Bindable var viewModel: YadoriViewModel

    @State private var showCreateProfile = false
    @State private var newSlug = ""
    @State private var newName = ""
    @State private var editingProfile: ProfileEditTarget?
    @State private var qrTarget: QrUrlTarget?

    var body: some View {
        NavigationStack {
            List {
                if viewModel.catalogRefreshNotice != nil {
                    Section {
                        CatalogRefreshBanner {
                            viewModel.dismissCatalogRefreshNotice()
                        }
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(Color.clear)
                    }
                }

                if !viewModel.pendingConsents.isEmpty {
                    Section(L("section_pending_consents")) {
                        ForEach(viewModel.pendingConsents, id: \.id) { consent in
                            VStack(alignment: .leading, spacing: 6) {
                                Text("\(consent.clientName ?? consent.clientId) · code \(consent.matchCode)")
                                    .font(.subheadline.bold())
                                Text(L("consent_profile", consent.profileSlug))
                                    .font(.caption)
                                HStack(spacing: 8) {
                                    Button(L("action_approve")) {
                                        viewModel.openConsent(consentId: consent.id)
                                    }
                                    .buttonStyle(.borderedProminent)
                                    Button(L("action_deny"), role: .destructive) {
                                        viewModel.resolveConsent(consentId: consent.id, approved: false)
                                    }
                                    .buttonStyle(.bordered)
                                }
                            }
                            .padding(.vertical, 2)
                        }
                    }
                }

                Section(L("section_profiles")) {
                    Button(L("action_create_profile")) {
                        newSlug = ""
                        newName = ""
                        showCreateProfile = true
                    }
                    ForEach(viewModel.profiles, id: \.id) { profile in
                        let endpoint = viewModel.endpointUrls[profile.slug]
                        VStack(alignment: .leading, spacing: 6) {
                            Text("\(profile.name) (\(profile.slug))")
                                .font(.headline)
                            Text(L("profile_plugins_count", profile.pluginIds.count))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            HStack(spacing: 8) {
                                Button(L("action_edit")) {
                                    editingProfile = ProfileEditTarget(profile: profile)
                                }
                                .buttonStyle(.bordered)
                                Button(L("action_resend_catalog")) {
                                    viewModel.resendProfileCatalog(profile: profile)
                                }
                                .buttonStyle(.bordered)
                            }
                            if let endpoint {
                                Text(endpoint)
                                    .font(.caption.monospaced())
                                    .textSelection(.enabled)
                                HStack(spacing: 8) {
                                    Button(L("action_copy_url")) {
                                        UIPasteboard.general.string = endpoint
                                        viewModel.infoMessage = L("url_copied")
                                    }
                                    .buttonStyle(.bordered)
                                    ShareLink(item: endpoint) {
                                        Text(L("action_share_url"))
                                    }
                                    .buttonStyle(.bordered)
                                    Button(L("action_show_qr")) {
                                        qrTarget = QrUrlTarget(url: endpoint)
                                    }
                                    .buttonStyle(.bordered)
                                }
                            } else {
                                Text(L("no_relay_url"))
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                }

                Section(L("section_grants")) {
                    if viewModel.grants.isEmpty {
                        Text(L("no_grants"))
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(viewModel.grants, id: \.id) { grant in
                            let isRevoked = grant.revokedAt != nil
                            VStack(alignment: .leading, spacing: 4) {
                                Text(grant.clientName ?? grant.clientId)
                                    .font(.subheadline.bold())
                                Text(
                                    "profile=\(grant.profileId) · " +
                                        (isRevoked ? L("grant_revoked_label") : L("grant_active_label"))
                                )
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                if !isRevoked {
                                    Button(L("action_revoke"), role: .destructive) {
                                        Task { await viewModel.revokeGrant(grantId: grant.id) }
                                    }
                                    .buttonStyle(.bordered)
                                }
                            }
                            .padding(.vertical, 2)
                        }
                    }
                }
            }
            .navigationTitle(L("tab_connections"))
            .refreshable {
                viewModel.refresh()
            }
            .alert(L("action_create_profile"), isPresented: $showCreateProfile) {
                TextField(L("profile_slug_label"), text: $newSlug)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                TextField(L("profile_name_label"), text: $newName)
                Button(L("action_save")) {
                    viewModel.createProfile(slug: newSlug, name: newName)
                }
                Button(L("action_cancel"), role: .cancel) {}
            }
            .sheet(item: $editingProfile) { target in
                ProfileEditorSheet(
                    viewModel: viewModel,
                    profile: target.profile
                )
            }
            .sheet(item: $qrTarget) { target in
                NavigationStack {
                    VStack(spacing: 16) {
                        QrCodeView(content: target.url)
                        Text(target.url)
                            .font(.caption.monospaced())
                            .multilineTextAlignment(.center)
                            .textSelection(.enabled)
                            .padding(.horizontal)
                    }
                    .padding()
                    .navigationTitle(L("action_show_qr"))
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(L("action_close")) {
                                qrTarget = nil
                            }
                        }
                    }
                }
            }
        }
    }
}

private struct ProfileToolEditTarget: Identifiable {
    let pluginId: String
    let toolName: String
    var id: String { "\(pluginId).\(toolName)" }
}

private struct ProfileEditorSheet: View {
    @Bindable var viewModel: YadoriViewModel
    let profile: FfiProfileInfo

    @Environment(\.dismiss) private var dismiss
    @State private var displayName: String
    @State private var selectedPlugins: Set<String>
    @State private var showDeleteConfirm = false
    @State private var editingOverride: ProfileToolEditTarget?

    init(viewModel: YadoriViewModel, profile: FfiProfileInfo) {
        self.viewModel = viewModel
        self.profile = profile
        self._displayName = State(initialValue: profile.name)
        self._selectedPlugins = State(initialValue: Set(profile.pluginIds))
    }

    private var profilePolicies: [FfiToolPolicyInfo] {
        viewModel.toolPolicies.filter { $0.scope == "profile:\(profile.id)" }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(L("profile_name_label"), text: $displayName)
                        .accessibilityLabel(L("profile_name_label"))
                }

                Section(L("profile_included_plugins")) {
                    if viewModel.plugins.isEmpty {
                        Text(L("no_plugins"))
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(viewModel.plugins, id: \.id) { plugin in
                            Toggle(
                                "\(plugin.name) (\(plugin.id))",
                                isOn: Binding(
                                    get: { selectedPlugins.contains(plugin.id) },
                                    set: { isOn in
                                        if isOn {
                                            selectedPlugins.insert(plugin.id)
                                        } else {
                                            selectedPlugins.remove(plugin.id)
                                        }
                                    }
                                )
                            )
                        }
                    }
                }

                Section(L("profile_tool_overrides")) {
                    ForEach(Array(selectedPlugins).sorted(), id: \.self) { pluginId in
                        if let detail = viewModel.pluginDetails[pluginId] {
                            ForEach(detail.tools, id: \.name) { tool in
                                let existing = profilePolicies.first {
                                    $0.pluginId == pluginId && $0.tool == tool.name
                                }
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text("\(pluginId).\(tool.name)")
                                            .font(.caption.monospaced())
                                        Text(existing?.policy ?? tool.effectiveDefaultPolicy)
                                            .font(.caption2)
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button(L("action_change_policy")) {
                                        editingOverride = ProfileToolEditTarget(
                                            pluginId: pluginId,
                                            toolName: tool.name
                                        )
                                    }
                                    .buttonStyle(.bordered)
                                }
                            }
                        }
                    }
                }

                if profile.slug != "default" {
                    Section {
                        Button(L("action_delete"), role: .destructive) {
                            showDeleteConfirm = true
                        }
                    }
                }
            }
            .navigationTitle(L("profile_edit_title", profile.slug))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("action_cancel")) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("action_save")) {
                        viewModel.updateProfile(
                            id: profile.id,
                            slug: profile.slug,
                            name: displayName,
                            pluginIds: Array(selectedPlugins).sorted()
                        )
                        dismiss()
                    }
                }
            }
            .sheet(item: $editingOverride) { target in
                let tool = viewModel.pluginDetails[target.pluginId]?.tools.first { $0.name == target.toolName }
                let existing = profilePolicies.first {
                    $0.pluginId == target.pluginId && $0.tool == target.toolName
                }
                let initial: PolicySelection = {
                    switch existing?.policy {
                    case "allow": return .allow
                    case "ask": return .ask
                    case "deny": return .deny
                    case "allow_until_ask", "allow_until_deny": return .allowUntil
                    default: return .defaultPolicy
                    }
                }()
                ToolPolicySheet(
                    pluginId: target.pluginId,
                    toolName: target.toolName,
                    scopeLabel: "profile:\(profile.id)",
                    defaultPolicy: tool?.effectiveDefaultPolicy ?? "ask",
                    readOnlyHint: tool?.readOnlyHint ?? false,
                    initialRule: initial,
                    onSave: { rule in
                        let scope = FfiPolicyScope.profile(slug: profile.id)
                        if let rule {
                            viewModel.setToolPolicy(
                                scope: scope,
                                pluginId: target.pluginId,
                                tool: target.toolName,
                                rule: rule
                            )
                        } else {
                            viewModel.resetToolPolicy(
                                scope: scope,
                                pluginId: target.pluginId,
                                tool: target.toolName
                            )
                        }
                    }
                )
            }
            .alert(L("action_delete"), isPresented: $showDeleteConfirm) {
                Button(L("action_delete"), role: .destructive) {
                    viewModel.deleteProfile(id: profile.id)
                    dismiss()
                }
                Button(L("action_cancel"), role: .cancel) {}
            } message: {
                Text(L("profile_delete_confirm", profile.slug))
            }
        }
    }
}
