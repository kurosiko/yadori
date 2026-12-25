import SwiftUI

struct HomeView: View {
    @Bindable var viewModel: YadoriViewModel
    let onConnect: () -> Void
    let onDisconnect: () -> Void
    let onAddConnection: () -> Void
    let onOpenRelaySettings: () -> Void
    let onOpenDevMenu: () -> Void

    var body: some View {
        NavigationStack {
            List {
                Section {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(viewModel.status.running ? L("status_running") : L("status_stopped"))
                            .font(.title2.bold())
                        Text(L("status_tunnel", viewModel.status.tunnelState))
                        Text(L("status_relay_url", viewModel.relayUrl.isEmpty ? "-" : viewModel.relayUrl))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                        Text(L("status_mode", viewModel.status.executionMode))
                        Text(
                            L(
                                "status_plugins_tools",
                                Int(viewModel.status.enabledPluginCount),
                                Int(viewModel.status.toolCount)
                            )
                        )
                        Text(
                            viewModel.apnsRegistered
                                ? L("apns_status_registered", viewModel.apnsSandbox ? "sandbox" : "production")
                                : L("apns_status_unavailable")
                        )
                        .font(.footnote)
                        .foregroundStyle(.secondary)

                        HStack(spacing: 8) {
                            Button(L("action_connect"), action: onConnect)
                                .buttonStyle(.borderedProminent)
                            Button(L("action_disconnect"), action: onDisconnect)
                                .buttonStyle(.bordered)
                        }
                        .padding(.top, 6)

                        HStack(spacing: 8) {
                            Button(L("action_add_connection"), action: onAddConnection)
                                .buttonStyle(.bordered)
                            Button(L("action_relay_settings"), action: onOpenRelaySettings)
                                .buttonStyle(.bordered)
                        }

                        #if DEBUG
                        Button(L("action_dev_menu"), action: onOpenDevMenu)
                            .buttonStyle(.bordered)
                        #endif
                    }
                    .padding(.vertical, 4)
                }

                if !viewModel.pendingApprovals.isEmpty {
                    Section(L("section_pending_approvals")) {
                        ForEach(viewModel.pendingApprovals, id: \.id) { req in
                            PendingApprovalRow(
                                req: req,
                                onResolve: { decision in
                                    viewModel.resolveApproval(approvalId: req.id, decision: decision)
                                },
                                onApproveAlways: {
                                    viewModel.approveAlways(req: req)
                                }
                            )
                        }
                    }
                }

                Section(L("section_connection_mode")) {
                    Toggle(
                        isOn: Binding(
                            get: { viewModel.keepScreenAwake },
                            set: { viewModel.setKeepScreenAwake($0) }
                        )
                    ) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L("keep_screen_awake_label"))
                            Text(L("keep_screen_awake_desc"))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityLabel(L("keep_screen_awake_label"))

                    Toggle(
                        isOn: Binding(
                            get: { viewModel.autoConnectOnLaunch },
                            set: { viewModel.setAutoConnectOnLaunch($0) }
                        )
                    ) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L("auto_connect_on_launch_label"))
                            Text(L("auto_connect_on_launch_desc"))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityLabel(L("auto_connect_on_launch_label"))

                    Toggle(
                        isOn: Binding(
                            get: { viewModel.requireBiometricsForConsent },
                            set: { viewModel.setRequireBiometricsForConsent($0) }
                        )
                    ) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L("biometrics_consent_label"))
                            Text(L("biometrics_consent_desc"))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityLabel(L("biometrics_consent_label"))
                }

                Section(L("ios_bg_guidance_title")) {
                    Text(L("ios_bg_guidance_body"))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }

                Section(L("section_recent_activity")) {
                    if viewModel.recentAudit.isEmpty {
                        Text(L("no_recent_activity"))
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(viewModel.recentAudit, id: \.id) { entry in
                            VStack(alignment: .leading, spacing: 2) {
                                Text("\(entry.pluginId ?? "-").\(entry.tool ?? "-") · \(entry.decision)")
                                    .font(.subheadline)
                                Text("status=\(entry.status ?? "-") req=\(entry.requestId)")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            .navigationTitle(L("app_name"))
            .refreshable {
                viewModel.refresh()
            }
        }
    }
}
