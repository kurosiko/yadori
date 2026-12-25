#if DEBUG
import SwiftUI

struct DeveloperMenuSheet: View {
    let onSave: (String, Bool) -> Void
    let onSimulateWake: () -> Void
    let onDisconnect: () -> Void
    let onDumpStatus: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var relayUrl: String
    @State private var recordFrames: Bool

    init(
        initialRelayUrl: String,
        initialRecordFrames: Bool,
        onSave: @escaping (String, Bool) -> Void,
        onSimulateWake: @escaping () -> Void,
        onDisconnect: @escaping () -> Void,
        onDumpStatus: @escaping () -> Void
    ) {
        self.onSave = onSave
        self.onSimulateWake = onSimulateWake
        self.onDisconnect = onDisconnect
        self.onDumpStatus = onDumpStatus
        self._relayUrl = State(initialValue: initialRelayUrl)
        self._recordFrames = State(initialValue: initialRecordFrames)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(L("dev_relay_url_label"), text: $relayUrl)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityLabel(L("dev_relay_url_label"))

                    Toggle(L("dev_record_frames_label"), isOn: $recordFrames)
                        .accessibilityLabel(L("dev_record_frames_label"))
                }
                Section {
                    Button(L("action_simulate_wake"), action: onSimulateWake)
                    Button(L("action_disconnect"), action: onDisconnect)
                    Button(L("action_dump_status"), action: onDumpStatus)
                }
            }
            .navigationTitle(L("dev_menu_title"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("action_cancel")) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("action_save")) {
                        onSave(relayUrl, recordFrames)
                        dismiss()
                    }
                    .disabled(!AppPreferences.isValidRelayUrl(relayUrl))
                }
            }
        }
    }
}
#endif
