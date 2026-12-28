import SwiftUI

enum PolicySelection: Hashable {
    case defaultPolicy
    case allow
    case ask
    case deny
    case allowUntil
}

struct ToolPolicySheet: View {
    let pluginId: String
    let toolName: String
    let scopeLabel: String
    let defaultPolicy: String
    let readOnlyHint: Bool
    let onSave: (FfiPolicyRule?) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var selected: PolicySelection
    @State private var durationSecs: Int64 = 3600
    @State private var fallbackDeny = false

    private let durations: [(Int64, String)] = [
        (900, "policy_duration_15m"),
        (3600, "policy_duration_1h"),
        (21600, "policy_duration_6h"),
        (86400, "policy_duration_24h"),
    ]

    init(
        pluginId: String,
        toolName: String,
        scopeLabel: String,
        defaultPolicy: String,
        readOnlyHint: Bool,
        initialRule: PolicySelection = .defaultPolicy,
        onSave: @escaping (FfiPolicyRule?) -> Void
    ) {
        self.pluginId = pluginId
        self.toolName = toolName
        self.scopeLabel = scopeLabel
        self.defaultPolicy = defaultPolicy
        self.readOnlyHint = readOnlyHint
        self.onSave = onSave
        self._selected = State(initialValue: initialRule)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(L("policy_scope_label", scopeLabel))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    if !readOnlyHint {
                        Text(L("policy_write_caution"))
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }

                Section {
                    Picker("Policy", selection: $selected) {
                        Text(L("policy_default_label", defaultPolicy)).tag(PolicySelection.defaultPolicy)
                        Text(L("action_allow")).tag(PolicySelection.allow)
                        Text(L("action_ask")).tag(PolicySelection.ask)
                        Text(L("action_deny")).tag(PolicySelection.deny)
                        Text(L("policy_allow_until_label")).tag(PolicySelection.allowUntil)
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                }

                if selected == .allowUntil {
                    Section(L("policy_duration_label")) {
                        Picker(L("policy_duration_label"), selection: $durationSecs) {
                            ForEach(durations, id: \.0) { secs, key in
                                Text(L(key)).tag(secs)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    Section(L("policy_fallback_label")) {
                        Picker(L("policy_fallback_label"), selection: $fallbackDeny) {
                            Text(L("action_ask")).tag(false)
                            Text(L("action_deny")).tag(true)
                        }
                        .pickerStyle(.segmented)
                    }
                }
            }
            .navigationTitle(L("policy_dialog_title", pluginId, toolName))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("action_cancel")) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("action_save")) {
                        let now = Int64(Date().timeIntervalSince1970)
                        let rule: FfiPolicyRule?
                        switch selected {
                        case .defaultPolicy:
                            rule = nil
                        case .allow:
                            rule = .allow
                        case .ask:
                            rule = .ask
                        case .deny:
                            rule = .deny
                        case .allowUntil:
                            rule = .allowUntil(expiresAt: now + durationSecs, fallbackDeny: fallbackDeny)
                        }
                        onSave(rule)
                        dismiss()
                    }
                }
            }
        }
    }
}
