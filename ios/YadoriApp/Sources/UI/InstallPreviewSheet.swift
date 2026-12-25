import SwiftUI

struct InstallPreviewSheet: View {
    let preview: FfiInstallPreview
    let onDismiss: () -> Void
    let onConfirm: (FfiPermissionDecisions, Bool) -> Void

    @State private var allowNetwork: Bool
    @State private var allowStorage: Bool
    @State private var allowNotifications: Bool
    @State private var assignDefault = true
    @State private var keyChangeConfirmed = false

    init(
        preview: FfiInstallPreview,
        onDismiss: @escaping () -> Void,
        onConfirm: @escaping (FfiPermissionDecisions, Bool) -> Void
    ) {
        self.preview = preview
        self.onDismiss = onDismiss
        self.onConfirm = onConfirm
        self._allowNetwork = State(initialValue: !preview.requiredNetworkHosts.isEmpty)
        self._allowStorage = State(initialValue: preview.requestsStorage)
        self._allowNotifications = State(initialValue: preview.requestsNotifications)
    }

    private var hasNetwork: Bool { !preview.requiredNetworkHosts.isEmpty }
    private var hasWriteTool: Bool { preview.tools.contains { !$0.readOnlyHint } }
    private var keyChanged: Bool {
        if case .publisherChanged = preview.tofuStatus { return true }
        return false
    }
    private var installEnabled: Bool { !keyChanged || keyChangeConfirmed }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text("\(preview.name) (\(preview.pluginId)) v\(preview.version)")
                        .font(.headline)
                    if !preview.description.isEmpty {
                        Text(preview.description)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }

                Section {
                    switch preview.tofuStatus {
                    case .firstInstall:
                        Text(L("install_tofu_first"))
                            .font(.subheadline.bold())
                        Text(
                            preview.publisherFingerprint.map { L("install_publisher_fingerprint", $0) }
                                ?? L("install_unsigned")
                        )
                        .font(.caption.monospaced())
                    case .samePublisher:
                        Text(L("install_tofu_same"))
                            .font(.subheadline.bold())
                        if let fp = preview.publisherFingerprint {
                            Text(L("install_publisher_fingerprint", fp))
                                .font(.caption.monospaced())
                        }
                    case .publisherChanged(let previousKey, let newKey):
                        Text(L("install_tofu_changed_title"))
                            .font(.subheadline.bold())
                            .foregroundStyle(.red)
                        Text(
                            L(
                                "install_tofu_changed_body",
                                String(previousKey.prefix(24)),
                                String(newKey.prefix(24))
                            )
                        )
                        .font(.caption.monospaced())
                        .foregroundStyle(.red)
                        Toggle(L("install_confirm_key_change"), isOn: $keyChangeConfirmed)
                    }
                }

                if !preview.warnings.isEmpty {
                    Section(L("section_warnings")) {
                        ForEach(preview.warnings, id: \.self) { warning in
                            Text("• \(warning)")
                                .font(.footnote)
                        }
                    }
                }

                Section(L("section_capabilities")) {
                    if !hasNetwork && !preview.requestsStorage && !preview.requestsNotifications {
                        Text(L("install_cap_none"))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                    if hasNetwork {
                        Toggle(
                            L("install_cap_network", preview.requiredNetworkHosts.joined(separator: ", ")),
                            isOn: $allowNetwork
                        )
                    }
                    if preview.requestsStorage {
                        Toggle(L("install_cap_storage"), isOn: $allowStorage)
                    }
                    if preview.requestsNotifications {
                        Toggle(L("install_cap_notifications"), isOn: $allowNotifications)
                    }
                    if !preview.secrets.isEmpty {
                        Text(L("install_declared_secrets", preview.secrets.joined(separator: ", ")))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                Section(L("section_tools_policies")) {
                    if hasWriteTool {
                        Text(L("install_write_tool_note"))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    ForEach(preview.tools, id: \.name) { tool in
                        HStack {
                            Text(tool.name)
                                .font(.subheadline.monospaced())
                            Spacer()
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
                    }
                }

                Section {
                    Toggle(L("install_assign_default"), isOn: $assignDefault)
                }
            }
            .navigationTitle(L("install_preview_title"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("action_cancel"), action: onDismiss)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("action_install")) {
                        onConfirm(
                            FfiPermissionDecisions(
                                network: hasNetwork && allowNetwork,
                                storage: preview.requestsStorage && allowStorage,
                                notifications: preview.requestsNotifications && allowNotifications
                            ),
                            assignDefault
                        )
                    }
                    .disabled(!installEnabled)
                }
            }
        }
    }
}
