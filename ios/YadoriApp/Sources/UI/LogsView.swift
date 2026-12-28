import SwiftUI

private struct AuditDetailTarget: Identifiable {
    let entry: FfiAuditEntry
    var id: Int64 { entry.id }
}

struct LogsView: View {
    @Bindable var viewModel: YadoriViewModel
    let debugLogs: [DebugLogEntry]
    let onExportJsonl: () -> Void
    let onClearDebugLogs: () -> Void

    @State private var showDebugTab = false
    @State private var selectedEntry: AuditDetailTarget?

    private let decisions: [String] = ["", "allow", "deny", "ask_rejected", "ask_timeout"]

    var body: some View {
        NavigationStack {
            List {
                #if DEBUG
                Section {
                    Picker("", selection: $showDebugTab) {
                        Text(L("section_audit_logs")).tag(false)
                        Text(L("section_debug_logs")).tag(true)
                    }
                    .pickerStyle(.segmented)
                }
                #endif

                if showDebugTab {
                    Section {
                        Button(L("action_clear"), action: onClearDebugLogs)
                    }
                    if debugLogs.isEmpty {
                        Section {
                            Text(L("no_debug_logs"))
                                .foregroundStyle(.secondary)
                        }
                    } else {
                        Section {
                            ForEach(debugLogs.reversed()) { log in
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("[\(log.level)] \(log.tag)")
                                        .font(.caption.monospaced().bold())
                                        .foregroundStyle(.secondary)
                                    Text(log.message)
                                        .font(.caption.monospaced())
                                }
                            }
                        }
                    }
                } else {
                    Section {
                        HStack(spacing: 8) {
                            Button(L("action_refresh")) {
                                viewModel.refresh()
                            }
                            .buttonStyle(.bordered)
                            Button(L("action_export_jsonl"), action: onExportJsonl)
                                .buttonStyle(.bordered)
                        }

                        Picker(
                            "Decision",
                            selection: Binding(
                                get: { viewModel.auditFilter.decision ?? "" },
                                set: { next in
                                    var updated = viewModel.auditFilter
                                    updated.decision = next.isEmpty ? nil : next
                                    viewModel.updateAuditFilter(updated)
                                }
                            )
                        ) {
                            ForEach(decisions, id: \.self) { value in
                                Text(value.isEmpty ? L("filter_all") : value).tag(value)
                            }
                        }

                        if !viewModel.plugins.isEmpty {
                            Picker(
                                L("filter_plugin_label"),
                                selection: Binding(
                                    get: { viewModel.auditFilter.pluginId ?? "" },
                                    set: { next in
                                        var updated = viewModel.auditFilter
                                        updated.pluginId = next.isEmpty ? nil : next
                                        viewModel.updateAuditFilter(updated)
                                    }
                                )
                            ) {
                                Text(L("filter_all")).tag("")
                                ForEach(viewModel.plugins, id: \.id) { plugin in
                                    Text(plugin.id).tag(plugin.id)
                                }
                            }
                        }

                        if !viewModel.profiles.isEmpty {
                            Picker(
                                L("filter_profile_label"),
                                selection: Binding(
                                    get: { viewModel.auditFilter.profileId ?? "" },
                                    set: { next in
                                        var updated = viewModel.auditFilter
                                        updated.profileId = next.isEmpty ? nil : next
                                        viewModel.updateAuditFilter(updated)
                                    }
                                )
                            ) {
                                Text(L("filter_all")).tag("")
                                ForEach(viewModel.profiles, id: \.id) { profile in
                                    Text(profile.slug).tag(profile.id)
                                }
                            }
                        }
                    }

                    if viewModel.auditEntries.isEmpty {
                        Section {
                            Text(L("no_audit_logs"))
                                .foregroundStyle(.secondary)
                        }
                    } else {
                        Section {
                            ForEach(viewModel.auditEntries, id: \.id) { entry in
                                Button {
                                    selectedEntry = AuditDetailTarget(entry: entry)
                                } label: {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text("\(entry.pluginId ?? "-").\(entry.tool ?? "-") · \(entry.decision)")
                                            .font(.subheadline.bold())
                                            .foregroundStyle(.primary)
                                        Text("profile=\(entry.profileId ?? "-") status=\(entry.status ?? "-")")
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                        Text("req=\(entry.requestId)")
                                            .font(.caption2.monospaced())
                                            .foregroundStyle(.secondary)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            .navigationTitle(L("tab_logs"))
            .refreshable {
                viewModel.refresh()
            }
            .sheet(item: $selectedEntry) { target in
                let entry = target.entry
                NavigationStack {
                    List {
                        LabeledContent("ts", value: String(entry.ts))
                        LabeledContent("request_id", value: entry.requestId)
                        LabeledContent("client_id", value: entry.clientId ?? "-")
                        LabeledContent("profile_id", value: entry.profileId ?? "-")
                        LabeledContent("plugin", value: entry.pluginId ?? "-")
                        LabeledContent("tool", value: entry.tool ?? "-")
                        LabeledContent("decision", value: entry.decision)
                        LabeledContent("reason", value: entry.reason ?? "-")
                        LabeledContent("status", value: entry.status ?? "-")
                        LabeledContent("duration_ms", value: entry.durationMs.map(String.init) ?? "-")
                        LabeledContent("output_bytes", value: entry.outputBytes.map(String.init) ?? "-")
                        if let egress = entry.egressJson {
                            Section("egress") {
                                Text(egress)
                                    .font(.caption.monospaced())
                                    .textSelection(.enabled)
                            }
                        }
                        if let preview = entry.argsPreview {
                            Section("args_preview") {
                                Text(preview)
                                    .font(.caption.monospaced())
                                    .textSelection(.enabled)
                            }
                        }
                    }
                    .navigationTitle(L("audit_detail_title", Int(entry.id)))
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(L("action_close")) {
                                selectedEntry = nil
                            }
                        }
                    }
                }
            }
        }
    }
}
