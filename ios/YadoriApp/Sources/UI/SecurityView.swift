import SwiftUI

struct SecurityView: View {
    @Bindable var viewModel: YadoriViewModel

    private var allowUntilRules: [FfiToolPolicyInfo] {
        viewModel.toolPolicies.filter { $0.untilTs != nil }
    }

    var body: some View {
        NavigationStack {
            List {
                Section(L("policy_summary_title")) {
                    Text(L("policy_summary_body"))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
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

                Section(L("section_allow_until")) {
                    if allowUntilRules.isEmpty {
                        Text(L("no_allow_until"))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        let nowTs = Int64(Date().timeIntervalSince1970)
                        ForEach(allowUntilRules, id: \.self) { rule in
                            VStack(alignment: .leading, spacing: 4) {
                                Text("\(rule.pluginId).\(rule.tool)")
                                    .font(.subheadline.bold())
                                Text("\(rule.scope) · \(rule.policy)")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                if let untilTs = rule.untilTs {
                                    Text(
                                        L(
                                            "policy_remaining",
                                            YadoriViewModel.formatRemainingSeconds(untilTs: untilTs, nowTs: nowTs)
                                        )
                                    )
                                    .font(.caption)
                                    .foregroundStyle(Color.accentColor)
                                }
                                Button(L("action_reset")) {
                                    viewModel.resetToolPolicy(
                                        scope: parsePolicyScope(rule.scope),
                                        pluginId: rule.pluginId,
                                        tool: rule.tool
                                    )
                                }
                                .buttonStyle(.bordered)
                            }
                        }
                    }
                }

                Section(L("section_capability_matrix")) {
                    let details = viewModel.pluginDetails.values.sorted { $0.id < $1.id }
                    if details.isEmpty {
                        Text(L("no_plugins"))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        let approved = L("cap_approved")
                        let denied = L("cap_denied")
                        ForEach(details, id: \.id) { detail in
                            VStack(alignment: .leading, spacing: 2) {
                                Text("\(detail.name) (\(detail.id))")
                                    .font(.subheadline.bold())
                                if !detail.declaredNetworkHosts.isEmpty {
                                    Text(
                                        "\(L("install_cap_network", detail.declaredNetworkHosts.joined(separator: ", "))): " +
                                            (detail.approvedNetwork ? approved : denied)
                                    )
                                    .font(.caption)
                                }
                                if detail.requestsStorage {
                                    Text("\(L("install_cap_storage")): \(detail.approvedStorage ? approved : denied)")
                                        .font(.caption)
                                }
                                if detail.requestsNotifications {
                                    Text("\(L("install_cap_notifications")): \(detail.approvedNotifications ? approved : denied)")
                                        .font(.caption)
                                }
                                if detail.declaredNetworkHosts.isEmpty && !detail.requestsStorage && !detail.requestsNotifications {
                                    Text(L("install_cap_none"))
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }

                Section(L("section_policy_overrides")) {
                    if viewModel.toolPolicies.isEmpty {
                        Text(L("no_policy_overrides"))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(viewModel.toolPolicies, id: \.self) { rule in
                            VStack(alignment: .leading, spacing: 4) {
                                Text("\(rule.pluginId).\(rule.tool) -> \(rule.policy)")
                                    .font(.subheadline.bold())
                                Text(L("policy_scope_label", rule.scope))
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                Button(L("action_reset")) {
                                    viewModel.resetToolPolicy(
                                        scope: parsePolicyScope(rule.scope),
                                        pluginId: rule.pluginId,
                                        tool: rule.tool
                                    )
                                }
                                .buttonStyle(.bordered)
                            }
                        }
                    }
                }
            }
            .navigationTitle(L("tab_security"))
            .refreshable {
                viewModel.refresh()
            }
        }
    }
}

struct PendingApprovalRow: View {
    let req: FfiApprovalRequest
    let onResolve: (FfiApprovalDecision) -> Void
    let onApproveAlways: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("approval_card_title", req.pluginId, req.tool))
                .font(.subheadline.bold())
            Text(L("approval_card_body", req.clientId, req.profileId, Int(req.timeoutSecs)))
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack(spacing: 8) {
                Button(L("action_allow_once")) {
                    onResolve(.allowOnce)
                }
                .buttonStyle(.borderedProminent)
                Button(L("action_allow_hour")) {
                    onResolve(.allowForHour)
                }
                .buttonStyle(.bordered)
            }
            HStack(spacing: 8) {
                if let onApproveAlways {
                    Button(L("action_allow_always_client"), action: onApproveAlways)
                        .buttonStyle(.bordered)
                }
                Button(L("action_deny"), role: .destructive) {
                    onResolve(.deny)
                }
                .buttonStyle(.bordered)
            }
        }
        .padding(.vertical, 4)
    }
}

private func parsePolicyScope(_ scope: String) -> FfiPolicyScope {
    if scope == "global" {
        return .global
    } else if scope.hasPrefix("profile:") {
        return .profile(slug: String(scope.dropFirst("profile:".count)))
    } else if scope.hasPrefix("client:") {
        return .client(id: String(scope.dropFirst("client:".count)))
    }
    return .global
}
