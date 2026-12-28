import SwiftUI

struct PluginsView: View {
    @Bindable var viewModel: YadoriViewModel
    let onPickPackage: () -> Void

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

                Section {
                    Button(action: onPickPackage) {
                        Label(L("action_install_plugin"), systemImage: "square.and.arrow.down")
                    }
                }

                if viewModel.plugins.isEmpty {
                    Section {
                        Text(L("no_plugins"))
                            .foregroundStyle(.secondary)
                    }
                } else {
                    Section {
                        ForEach(viewModel.plugins, id: \.id) { plugin in
                            NavigationLink {
                                PluginDetailView(
                                    viewModel: viewModel,
                                    pluginId: plugin.id,
                                    onPickUpdatePackage: onPickPackage
                                )
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(plugin.name)
                                            .font(.headline)
                                        Text(L("plugin_version_tools", plugin.version, Int(plugin.toolCount)))
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                        Text(plugin.enabled ? L("plugin_enabled_label") : L("plugin_disabled_label"))
                                            .font(.caption2)
                                            .foregroundStyle(plugin.enabled ? .green : .secondary)
                                    }
                                    Spacer()
                                    Toggle(
                                        "",
                                        isOn: Binding(
                                            get: { plugin.enabled },
                                            set: { enabled in
                                                Task {
                                                    await viewModel.setPluginEnabled(id: plugin.id, enabled: enabled)
                                                }
                                            }
                                        )
                                    )
                                    .labelsHidden()
                                    .accessibilityLabel(
                                        "\(plugin.name): \(plugin.enabled ? L("plugin_enabled_label") : L("plugin_disabled_label"))"
                                    )
                                }
                            }
                        }
                    }
                }
            }
            .navigationTitle(L("tab_plugins"))
            .refreshable {
                viewModel.refresh()
            }
        }
    }
}

private struct ToolEditTarget: Identifiable {
    let tool: FfiPluginToolInfo
    var id: String { tool.name }
}

struct PluginDetailView: View {
    @Bindable var viewModel: YadoriViewModel
    let pluginId: String
    let onPickUpdatePackage: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var editingTool: ToolEditTarget?
    @State private var showUninstallConfirm = false
    @State private var showBulkAllowConfirm = false
    @State private var showWriteOnly = false

    private var detail: FfiPluginDetail? {
        viewModel.pluginDetails[pluginId]
    }

    private var writeTools: [FfiPluginToolInfo] {
        detail?.tools.filter { !$0.readOnlyHint } ?? []
    }

    private var displayedTools: [FfiPluginToolInfo] {
        guard let detail else { return [] }
        return showWriteOnly ? writeTools : detail.tools
    }

    private var allowedWriteCount: Int {
        writeTools.filter { $0.globalPolicy == "allow" }.count
    }

    private var hasAnyWriteOverride: Bool {
        guard let detail else { return false }
        return writeTools.contains { tool in
            tool.globalPolicy != nil || viewModel.toolPolicies.contains {
                $0.scope.hasPrefix("client:") &&
                    $0.pluginId == detail.id &&
                    $0.tool == tool.name &&
                    $0.policy == "allow_until_ask"
            }
        }
    }

    var body: some View {
        Group {
            if let detail {
                detailContent(detail)
            } else {
                Text(pluginId)
                    .foregroundStyle(.secondary)
                    .onAppear { dismiss() }
            }
        }
        .navigationTitle(detail?.name ?? pluginId)
    }

    @ViewBuilder
    private func detailContent(_ detail: FfiPluginDetail) -> some View {
        List {
            Section {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(detail.name)
                            .font(.title3.bold())
                        Text("\(detail.id) · v\(detail.version)")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Toggle(
                        "",
                        isOn: Binding(
                            get: { detail.enabled },
                            set: { enabled in
                                Task { await viewModel.setPluginEnabled(id: detail.id, enabled: enabled) }
                            }
                        )
                    )
                    .labelsHidden()
                    .accessibilityLabel(
                        "\(detail.name): \(detail.enabled ? L("plugin_enabled_label") : L("plugin_disabled_label"))"
                    )
                }

                if !detail.description.isEmpty {
                    Text(detail.description)
                        .font(.subheadline)
                }

                let pubKey = detail.publisherKey.isEmpty ? "-" : String(detail.publisherKey.prefix(24))
                Text(L("plugin_publisher_label", pubKey))
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)

                HStack(spacing: 8) {
                    Button(L("action_update_plugin"), action: onPickUpdatePackage)
                        .buttonStyle(.bordered)
                    Button(L("action_uninstall"), role: .destructive) {
                        showUninstallConfirm = true
                    }
                    .buttonStyle(.bordered)
                }
            }

            Section(L("section_capabilities")) {
                let approved = L("cap_approved")
                let denied = L("cap_denied")
                if !detail.declaredNetworkHosts.isEmpty {
                    Text(
                        "\(L("install_cap_network", detail.declaredNetworkHosts.joined(separator: ", "))): " +
                            (detail.approvedNetwork ? approved : denied)
                    )
                    .font(.footnote)
                }
                if detail.requestsStorage {
                    Text("\(L("install_cap_storage")): \(detail.approvedStorage ? approved : denied)")
                        .font(.footnote)
                }
                if detail.requestsNotifications {
                    Text("\(L("install_cap_notifications")): \(detail.approvedNotifications ? approved : denied)")
                        .font(.footnote)
                }
                if detail.declaredNetworkHosts.isEmpty && !detail.requestsStorage && !detail.requestsNotifications {
                    Text(L("install_cap_none"))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }

            if !writeTools.isEmpty {
                Section(L("policy_write_bulk_title")) {
                    Text(L("policy_write_bulk_status", allowedWriteCount, writeTools.count))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Button(L("action_allow_all_write")) {
                        showBulkAllowConfirm = true
                    }
                    Button(L("action_reset_all_write")) {
                        viewModel.setWriteToolsPolicy(pluginId: detail.id, allowWithoutAsk: false)
                    }
                    .disabled(!hasAnyWriteOverride)
                }
            }

            Section(L("section_tools_policies")) {
                if !writeTools.isEmpty && writeTools.count < detail.tools.count {
                    Picker("", selection: $showWriteOnly) {
                        Text(L("tool_filter_all", detail.tools.count)).tag(false)
                        Text(L("tool_filter_write", writeTools.count)).tag(true)
                    }
                    .pickerStyle(.segmented)
                }

                ForEach(displayedTools, id: \.name) { tool in
                    let currentLabel = tool.globalPolicy ?? tool.effectiveDefaultPolicy
                    let extraOverrides = viewModel.toolPolicies.filter {
                        $0.pluginId == detail.id && $0.tool == tool.name && $0.scope != "global"
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text(tool.title ?? tool.name)
                            .font(.subheadline.bold())
                        Text(tool.name)
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                        if let desc = tool.description, !desc.isEmpty {
                            Text(desc)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        HStack(spacing: 6) {
                            Text(tool.readOnlyHint ? L("badge_read_only") : L("badge_write"))
                                .font(.caption2)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Capsule().fill(Color.secondary.opacity(0.16)))
                            if tool.destructiveHint {
                                Text(L("badge_destructive"))
                                    .font(.caption2)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(Capsule().fill(Color.red.opacity(0.18)))
                                    .foregroundStyle(.red)
                            }
                        }
                        Text(L("policy_current_line", tool.effectiveDefaultPolicy, currentLabel))
                            .font(.caption)
                        if let untilTs = tool.globalUntilTs {
                            Text(L("policy_remaining", YadoriViewModel.formatRemainingSeconds(untilTs: untilTs)))
                                .font(.caption)
                                .foregroundStyle(Color.accentColor)
                        }
                        ForEach(extraOverrides, id: \.scope) { ov in
                            let ovText: String = {
                                if let untilTs = ov.untilTs {
                                    return "\(ov.policy) (\(YadoriViewModel.formatRemainingSeconds(untilTs: untilTs)))"
                                }
                                return ov.policy
                            }()
                            Text(L("policy_extra_override_line", ov.scope, ovText))
                                .font(.caption)
                                .foregroundStyle(
                                    (ov.policy == "deny" || ov.policy == "allow_until_deny")
                                        ? Color.red
                                        : Color.accentColor
                                )
                        }
                        Button(L("action_change_policy")) {
                            editingTool = ToolEditTarget(tool: tool)
                        }
                        .buttonStyle(.bordered)
                        .padding(.top, 2)
                    }
                    .padding(.vertical, 2)
                }
            }

            ConfigSchemaSection(
                schemaJson: detail.configSchemaJson,
                currentConfigJson: detail.configJson,
                onSaveConfig: { json in
                    viewModel.savePluginConfig(id: detail.id, configJson: json)
                }
            )

            SecretsSection(
                detail: detail,
                onSaveSecret: { key, value in
                    viewModel.savePluginSecret(id: detail.id, key: key, value: value)
                }
            )
        }
        .sheet(item: $editingTool) { target in
            let initial: PolicySelection = {
                switch target.tool.globalPolicy {
                case "allow": return .allow
                case "ask": return .ask
                case "deny": return .deny
                case "allow_until_ask", "allow_until_deny": return .allowUntil
                default: return .defaultPolicy
                }
            }()
            ToolPolicySheet(
                pluginId: detail.id,
                toolName: target.tool.name,
                scopeLabel: "global",
                defaultPolicy: target.tool.effectiveDefaultPolicy,
                readOnlyHint: target.tool.readOnlyHint,
                initialRule: initial,
                onSave: { rule in
                    if let rule {
                        viewModel.setToolPolicy(
                            scope: .global,
                            pluginId: detail.id,
                            tool: target.tool.name,
                            rule: rule
                        )
                    } else {
                        viewModel.resetToolPolicy(
                            scope: .global,
                            pluginId: detail.id,
                            tool: target.tool.name
                        )
                    }
                }
            )
        }
        .alert(
            L("policy_write_bulk_confirm_title"),
            isPresented: $showBulkAllowConfirm
        ) {
            Button(L("action_allow_all_write"), role: .destructive) {
                viewModel.setWriteToolsPolicy(pluginId: detail.id, allowWithoutAsk: true)
            }
            Button(L("action_cancel"), role: .cancel) {}
        } message: {
            Text(L("policy_write_bulk_confirm_body", writeTools.map(\.name).joined(separator: ", ")))
        }
        .alert(
            L("plugin_uninstall_title", detail.name),
            isPresented: $showUninstallConfirm
        ) {
            Button(L("action_uninstall"), role: .destructive) {
                Task {
                    await viewModel.uninstallPlugin(id: detail.id)
                    dismiss()
                }
            }
            Button(L("action_cancel"), role: .cancel) {}
        } message: {
            Text(L("plugin_uninstall_body"))
        }
    }
}

private struct ConfigSchemaSection: View {
    let schemaJson: String?
    let currentConfigJson: String
    let onSaveConfig: (String) -> Bool

    @State private var values: [String: String] = [:]
    @State private var validationError: String?
    @State private var initializedKey = ""

    var body: some View {
        let result = ConfigSchemaParser.parse(schemaJson: schemaJson, currentConfigJson: currentConfigJson)
        Section(L("section_configuration")) {
            switch result {
            case .failure(let err):
                Text(L("config_parse_error", err.localizedDescription))
                    .font(.footnote)
                    .foregroundStyle(.red)
            case .success(let model):
                if model.isEmpty {
                    Text(L("no_config_schema"))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(model.fields) { field in
                        ConfigFieldRow(
                            field: field,
                            value: Binding(
                                get: { values[field.path] ?? "" },
                                set: { next in
                                    values[field.path] = next
                                    validationError = nil
                                }
                            )
                        )
                    }
                    if let validationError {
                        Text(validationError)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                    Button(L("action_save")) {
                        switch model.validateAndSerialize(values) {
                        case .success(let json):
                            if onSaveConfig(json) {
                                validationError = nil
                            }
                        case .failure(let err):
                            validationError = err.localizedDescription
                        }
                    }
                    .onAppear {
                        let key = "\(schemaJson ?? "")::\(currentConfigJson)"
                        if initializedKey != key {
                            initializedKey = key
                            values = model.initialValues
                        }
                    }
                }
            }
        }
    }
}

private struct ConfigFieldRow: View {
    let field: ConfigFieldSpec
    @Binding var value: String

    private var labelText: String {
        field.required ? "\(field.title) *" : field.title
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            switch field.kind {
            case .text, .integer, .number:
                TextField(labelText, text: $value)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityLabel(labelText)
                if let desc = field.description, !desc.isEmpty {
                    Text(desc)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            case .booleanToggle:
                Text(labelText)
                    .font(.subheadline)
                Picker(labelText, selection: $value) {
                    Text(L("config_boolean_true")).tag("true")
                    Text(L("config_boolean_false")).tag("false")
                    if !field.required {
                        Text(L("config_boolean_unset")).tag("")
                    }
                }
                .pickerStyle(.segmented)
            case .enumChoice(let options):
                Picker(labelText, selection: $value) {
                    if !field.required {
                        Text(L("config_boolean_unset")).tag("")
                    }
                    ForEach(options.map { enumOptionKey($0) }, id: \.self) { optionKey in
                        Text(optionKey).tag(optionKey)
                    }
                }
            }
        }
    }
}

private struct SecretsSection: View {
    let detail: FfiPluginDetail
    let onSaveSecret: (String, String) -> Bool

    var body: some View {
        Section(L("section_secrets")) {
            if detail.secrets.isEmpty {
                Text(L("no_secrets"))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(detail.secrets, id: \.key) { secret in
                    SecretInputRow(
                        pluginId: detail.id,
                        secret: secret,
                        onSaveSecret: { value in onSaveSecret(secret.key, value) }
                    )
                }
            }
        }
    }
}

private struct SecretInputRow: View {
    let pluginId: String
    let secret: FfiPluginSecretInfo
    let onSaveSecret: (String) -> Bool

    @State private var input = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(secret.label)
                    .font(.subheadline.bold())
                Spacer()
                Text(secret.configured ? L("badge_configured") : L("badge_not_set"))
                    .font(.caption2)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(Color.secondary.opacity(0.16)))
                if secret.required {
                    Text(L("badge_required"))
                        .font(.caption2)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Capsule().fill(Color.orange.opacity(0.2)))
                }
            }
            SecureField(L("secret_replace_hint"), text: $input)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityLabel(secret.label)
            Button(L("secret_save_action")) {
                if onSaveSecret(input) {
                    input = ""
                }
            }
            .buttonStyle(.bordered)
            .disabled(input.isEmpty)
        }
        .padding(.vertical, 2)
    }
}
