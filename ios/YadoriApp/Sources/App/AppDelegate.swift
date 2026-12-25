import Foundation
import UIKit
import UserNotifications

final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate, @unchecked Sendable {
    var container: AppContainer?
    var onOpenConsent: (@MainActor (String?) -> Void)?
    var onRefreshRequested: (@MainActor () -> Void)?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        container?.notifications.registerCategories()
        Task {
            _ = await container?.notifications.requestAuthorization()
            await MainActor.run {
                application.registerForRemoteNotifications()
            }
        }
        return true
    }

    func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
    ) {
        let hexToken = deviceToken.map { String(format: "%02x", $0) }.joined()
        #if DEBUG
        let isSandbox = true
        #else
        let isSandbox = false
        #endif
        guard let container else { return }
        container.preferences.apnsToken = hexToken
        container.preferences.apnsSandbox = isSandbox
        // Security invariant: never log the raw APNs device token.
        container.debugLogBuffer.append(
            tag: "apns",
            level: "I",
            message: "registered for APNs (sandbox=\(isSandbox))"
        )
        let refresh = self.onRefreshRequested
        Task {
            await container.awaitInitialized()
            await container.tunnelCoordinator.syncApnsToken(apnsToken: hexToken, sandbox: isSandbox)
            await refresh?()
        }
    }

    func application(
        _ application: UIApplication,
        didFailToRegisterForRemoteNotificationsWithError error: Error
    ) {
        container?.debugLogBuffer.append(
            tag: "apns",
            level: "W",
            message: "APNs registration unavailable: \(type(of: error))"
        )
    }

    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any],
        fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void
    ) {
        guard let container else {
            completionHandler(.noData)
            return
        }
        var data: [String: String] = [:]
        for (key, value) in userInfo {
            if let k = key as? String, let v = value as? String {
                data[k] = v
            }
        }
        guard data["t"] == "wake" else {
            completionHandler(.noData)
            return
        }
        let kind = data["kind"] ?? "wake"
        container.debugLogBuffer.append(tag: "apns", level: "I", message: "APNs wake received kind=\(kind)")

        let refresh = self.onRefreshRequested
        Task {
            await container.awaitInitialized()
            let woke = await container.tunnelCoordinator.handleWake(
                data: data,
                fallbackRelayUrl: container.preferences.relayUrl,
                apnsToken: container.preferences.apnsToken,
                apnsSandbox: container.preferences.apnsSandbox
            )
            if woke {
                // Stay connected briefly within iOS background budget (~20s) to finish the wake call.
                try? await Task.sleep(nanoseconds: 20_000_000_000)
                if await MainActor.run(body: { UIApplication.shared.applicationState != .active }) {
                    await container.tunnelCoordinator.disconnect()
                }
                await refresh?()
                completionHandler(.newData)
            } else {
                completionHandler(.failed)
            }
        }
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .sound, .list])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        defer { completionHandler() }
        guard let container else { return }
        let userInfo = response.notification.request.content.userInfo
        let category = response.notification.request.content.categoryIdentifier

        if category == IosNotificationManager.approvalCategoryId,
           let approvalId = userInfo[IosNotificationManager.userInfoApprovalId] as? String {
            let decision: FfiApprovalDecision?
            switch response.actionIdentifier {
            case IosNotificationManager.actionAllowOnce:
                decision = .allowOnce
            case IosNotificationManager.actionAllowHour:
                decision = .allowForHour
            case IosNotificationManager.actionDeny:
                decision = .deny
            default:
                decision = nil
            }
            if let decision {
                container.coreClient.resolveApproval(id: approvalId, decision: decision)
                container.platformBridge.clearPendingApproval(id: approvalId)
                Task { @MainActor in
                    self.onRefreshRequested?()
                }
            }
            return
        }

        if category == IosNotificationManager.consentCategoryId {
            let consentId = userInfo[IosNotificationManager.userInfoConsentId] as? String
            Task { @MainActor in
                self.onOpenConsent?(consentId)
            }
        }
    }
}
