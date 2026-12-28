import SwiftUI

struct RelaySettingsSheet: View {
    let defaultRelayUrl: String
    let onSave: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var relayUrl: String

    init(
        initialRelayUrl: String,
        defaultRelayUrl: String,
        onSave: @escaping (String) -> Void
    ) {
        self.defaultRelayUrl = defaultRelayUrl
        self.onSave = onSave
        self._relayUrl = State(initialValue: initialRelayUrl)
    }

    private var isValid: Bool {
        AppPreferences.isValidRelayUrl(relayUrl)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(L("relay_url_label"), text: $relayUrl)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityLabel(L("relay_url_label"))

                    if !isValid {
                        Text(L("relay_url_invalid"))
                            .font(.caption)
                            .foregroundStyle(.red)
                    }

                    Text(L("relay_url_default_hint", defaultRelayUrl))
                        .font(.caption)
                        .foregroundStyle(.secondary)

                    Button(L("action_reset_default")) {
                        relayUrl = defaultRelayUrl
                    }
                }
            }
            .navigationTitle(L("relay_settings_title"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("action_cancel")) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("action_save")) {
                        onSave(AppPreferences.normalizeRelayUrl(relayUrl))
                        dismiss()
                    }
                    .disabled(!isValid)
                }
            }
        }
    }
}
