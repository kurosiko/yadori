import LocalAuthentication
import SwiftUI

struct ConsentSheet: View {
    @Bindable var viewModel: YadoriViewModel
    @Environment(\.dismiss) private var dismiss
    @State private var authError: String?

    private var target: FfiConsentRequest? {
        if let requested = viewModel.activeConsentId,
           let matched = viewModel.pendingConsents.first(where: { $0.id == requested }) {
            return matched
        }
        return viewModel.pendingConsents.first
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                if let target {
                    Text(L("consent_code_hint"))
                        .font(.subheadline)
                        .multilineTextAlignment(.center)
                    Text(target.matchCode)
                        .font(.system(size: 48, weight: .bold, design: .rounded))
                        .padding(.horizontal, 28)
                        .padding(.vertical, 12)
                        .background(
                            RoundedRectangle(cornerRadius: 16)
                                .fill(Color.accentColor.opacity(0.16))
                        )
                        .accessibilityLabel("Match code \(target.matchCode)")

                    VStack(alignment: .leading, spacing: 6) {
                        Text(L("consent_client", target.clientName ?? target.clientId))
                        Text(L("consent_redirect", target.redirectHost))
                        Text(L("consent_profile", target.profileSlug))
                        Text(L("consent_scopes", target.scopes.joined(separator: " ")))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
                    .background(
                        RoundedRectangle(cornerRadius: 12)
                            .fill(Color(.secondarySystemBackground))
                    )

                    if let authError {
                        Text(authError)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }

                    HStack(spacing: 12) {
                        Button(L("action_deny"), role: .destructive) {
                            viewModel.resolveConsent(consentId: target.id, approved: false)
                            dismiss()
                        }
                        .buttonStyle(.bordered)
                        .frame(maxWidth: .infinity)

                        Button(L("action_approve")) {
                            approveWithOptionalBiometrics(consentId: target.id)
                        }
                        .buttonStyle(.borderedProminent)
                        .frame(maxWidth: .infinity)
                    }
                } else {
                    Text(L("consent_none"))
                        .foregroundStyle(.secondary)
                    Button(L("action_close")) {
                        dismiss()
                    }
                    .buttonStyle(.bordered)
                }
            }
            .padding(24)
            .navigationTitle(L("consent_title"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L("action_close")) { dismiss() }
                }
            }
        }
    }

    private func approveWithOptionalBiometrics(consentId: String) {
        authError = nil
        guard viewModel.requireBiometricsForConsent else {
            viewModel.resolveConsent(consentId: consentId, approved: true)
            dismiss()
            return
        }
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            authError = L("consent_auth_failed")
            return
        }
        context.evaluatePolicy(
            .deviceOwnerAuthentication,
            localizedReason: L("consent_auth_reason")
        ) { success, _ in
            Task { @MainActor in
                if success {
                    viewModel.resolveConsent(consentId: consentId, approved: true)
                    dismiss()
                } else {
                    authError = L("consent_auth_failed")
                }
            }
        }
    }
}
