import Foundation
import UserNotifications

protocol NotificationSink: Sendable {
    func showPluginNotification(_ notification: FfiNotification)
    func showApprovalNotification(_ req: FfiApprovalRequest)
    func cancelApprovalNotification(approvalId: String)
    func showConsentNotification(_ req: FfiConsentRequest)
}

/// Manages local notifications and interactive `ask` approval actions via `UNUserNotificationCenter`.
/// Security invariant: never embeds tool arguments, tokens, or secrets in notification payloads.
final class IosNotificationManager: NotificationSink, @unchecked Sendable {
    static let approvalCategoryId = "yadori.approval"
    static let consentCategoryId = "yadori.consent"
    static let actionAllowOnce = "ALLOW_ONCE"
    static let actionAllowHour = "ALLOW_HOUR"
    static let actionDeny = "DENY"
    static let userInfoApprovalId = "approval_id"
    static let userInfoConsentId = "consent_id"

    private let center: UNUserNotificationCenter

    init(center: UNUserNotificationCenter = .current()) {
        self.center = center
    }

    func registerCategories() {
        let allowOnce = UNNotificationAction(
            identifier: Self.actionAllowOnce,
            title: NSLocalizedString("action_allow_once", comment: ""),
            options: []
        )
        let allowHour = UNNotificationAction(
            identifier: Self.actionAllowHour,
            title: NSLocalizedString("action_allow_hour", comment: ""),
            options: []
        )
        let deny = UNNotificationAction(
            identifier: Self.actionDeny,
            title: NSLocalizedString("action_deny", comment: ""),
            options: [.destructive]
        )
        let approvalCategory = UNNotificationCategory(
            identifier: Self.approvalCategoryId,
            actions: [allowOnce, allowHour, deny],
            intentIdentifiers: [],
            options: []
        )
        let consentCategory = UNNotificationCategory(
            identifier: Self.consentCategoryId,
            actions: [],
            intentIdentifiers: [],
            options: []
        )
        center.setNotificationCategories([approvalCategory, consentCategory])
    }

    func requestAuthorization() async -> Bool {
        do {
            return try await center.requestAuthorization(options: [.alert, .sound, .badge])
        } catch {
            return false
        }
    }

    func showPluginNotification(_ notification: FfiNotification) {
        let content = UNMutableNotificationContent()
        content.title = notification.title
        content.body = notification.body
        content.sound = .default
        let req = UNNotificationRequest(
            identifier: "plugin.\(UUID().uuidString)",
            content: content,
            trigger: nil
        )
        center.add(req, withCompletionHandler: nil)
    }

    func showApprovalNotification(_ req: FfiApprovalRequest) {
        let content = UNMutableNotificationContent()
        content.title = String(
            format: NSLocalizedString("notif_approval_title", comment: ""),
            req.pluginId,
            req.tool
        )
        content.body = String(
            format: NSLocalizedString("notif_approval_body", comment: ""),
            req.clientId
        )
        content.sound = .default
        content.categoryIdentifier = Self.approvalCategoryId
        content.userInfo = [Self.userInfoApprovalId: req.id]
        let request = UNNotificationRequest(
            identifier: Self.approvalRequestId(req.id),
            content: content,
            trigger: nil
        )
        center.add(request, withCompletionHandler: nil)
    }

    func cancelApprovalNotification(approvalId: String) {
        let identifier = Self.approvalRequestId(approvalId)
        center.removePendingNotificationRequests(withIdentifiers: [identifier])
        center.removeDeliveredNotifications(withIdentifiers: [identifier])
    }

    func showConsentNotification(_ req: FfiConsentRequest) {
        let content = UNMutableNotificationContent()
        content.title = String(
            format: NSLocalizedString("notif_consent_title", comment: ""),
            req.matchCode
        )
        content.body = String(
            format: NSLocalizedString("notif_consent_body", comment: ""),
            req.clientName ?? req.clientId,
            req.profileSlug
        )
        content.sound = .default
        content.categoryIdentifier = Self.consentCategoryId
        content.userInfo = [Self.userInfoConsentId: req.id]
        let request = UNNotificationRequest(
            identifier: "consent.\(req.id)",
            content: content,
            trigger: nil
        )
        center.add(request, withCompletionHandler: nil)
    }

    static func approvalRequestId(_ approvalId: String) -> String {
        "approval.\(approvalId)"
    }
}
