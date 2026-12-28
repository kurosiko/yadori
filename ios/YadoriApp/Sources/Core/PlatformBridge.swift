import Foundation

/// Swift implementation of UniFFI `FfiPlatform` callback trait.
/// Bridges Rust core crypto calls to Secure Enclave/Keychain and exposes async requests/events.
/// Security invariant: never logs secrets, tokens, grant JWS, or tool arguments.
final class PlatformBridge: FfiPlatform, @unchecked Sendable {
    private let crypto: KeychainCrypto
    private let notifications: NotificationSink
    private let debugLog: DebugLogBuffer?
    private let enableApprovalTimers: Bool
    private let lock = NSLock()

    private var _pendingApprovals: [FfiApprovalRequest] = []
    private var _pendingConsents: [FfiConsentRequest] = []
    private var approvalTimers: [String: Task<Void, Never>] = [:]
    private var stateObservers: [UUID: () -> Void] = [:]
    private var eventObservers: [UUID: (FfiCoreEvent) -> Void] = [:]

    init(
        crypto: KeychainCrypto,
        notifications: NotificationSink,
        debugLog: DebugLogBuffer? = nil,
        enableApprovalTimers: Bool = true
    ) {
        self.crypto = crypto
        self.notifications = notifications
        self.debugLog = debugLog
        self.enableApprovalTimers = enableApprovalTimers
    }

    var pendingApprovals: [FfiApprovalRequest] {
        lock.lock()
        defer { lock.unlock() }
        return _pendingApprovals
    }

    var pendingConsents: [FfiConsentRequest] {
        lock.lock()
        defer { lock.unlock() }
        return _pendingConsents
    }

    @discardableResult
    func addStateObserver(_ handler: @escaping () -> Void) -> UUID {
        let id = UUID()
        lock.lock()
        stateObservers[id] = handler
        lock.unlock()
        return id
    }

    func removeStateObserver(_ id: UUID) {
        lock.lock()
        stateObservers.removeValue(forKey: id)
        lock.unlock()
    }

    @discardableResult
    func addEventObserver(_ handler: @escaping (FfiCoreEvent) -> Void) -> UUID {
        let id = UUID()
        lock.lock()
        eventObservers[id] = handler
        lock.unlock()
        return id
    }

    func removeEventObserver(_ id: UUID) {
        lock.lock()
        eventObservers.removeValue(forKey: id)
        lock.unlock()
    }

    func devicePublicKey() -> Data {
        crypto.devicePublicKeySec1()
    }

    func sign(data: Data) throws -> Data {
        do {
            return try crypto.sign(data: data)
        } catch {
            throw FfiError.Platform(msg: error.localizedDescription)
        }
    }

    func seal(plaintext: Data) throws -> Data {
        do {
            return try crypto.seal(plaintext: plaintext)
        } catch {
            throw FfiError.Platform(msg: error.localizedDescription)
        }
    }

    func `open`(sealed: Data) throws -> Data {
        do {
            return try crypto.open(sealed: sealed)
        } catch {
            throw FfiError.Platform(msg: error.localizedDescription)
        }
    }

    func notify(notification: FfiNotification) throws {
        debugLog?.append(tag: "notify", level: "I", message: "plugin notification: \(notification.title)")
        notifications.showPluginNotification(notification)
    }

    func requestApproval(req: FfiApprovalRequest) {
        lock.lock()
        _pendingApprovals.removeAll { $0.id == req.id }
        _pendingApprovals.append(req)
        let observers = Array(stateObservers.values)
        lock.unlock()

        // Security invariant: never log tool arguments or secrets.
        debugLog?.append(
            tag: "approval",
            level: "I",
            message: "approval requested id=\(req.id) req=\(req.requestId) plugin=\(req.pluginId) tool=\(req.tool) timeout=\(req.timeoutSecs)s"
        )
        notifications.showApprovalNotification(req)
        scheduleApprovalTimeout(req)
        for observer in observers {
            observer()
        }
    }

    func requestConsent(req: FfiConsentRequest) {
        lock.lock()
        _pendingConsents.removeAll { $0.id == req.id }
        _pendingConsents.append(req)
        let observers = Array(stateObservers.values)
        lock.unlock()

        debugLog?.append(
            tag: "consent",
            level: "I",
            message: "consent requested id=\(req.id) client=\(req.clientId) profile=\(req.profileSlug) code=\(req.matchCode)"
        )
        notifications.showConsentNotification(req)
        for observer in observers {
            observer()
        }
    }

    func onEvent(ev: FfiCoreEvent) {
        debugLog?.append(tag: "core", level: "I", message: "event: \(ev)")
        lock.lock()
        let observers = Array(eventObservers.values)
        lock.unlock()
        for observer in observers {
            observer(ev)
        }
    }

    func clearPendingApproval(id: String) {
        lock.lock()
        approvalTimers.removeValue(forKey: id)?.cancel()
        _pendingApprovals.removeAll { $0.id == id }
        let observers = Array(stateObservers.values)
        lock.unlock()

        notifications.cancelApprovalNotification(approvalId: id)
        for observer in observers {
            observer()
        }
    }

    func clearPendingConsent(id: String) {
        lock.lock()
        _pendingConsents.removeAll { $0.id == id }
        let observers = Array(stateObservers.values)
        lock.unlock()

        for observer in observers {
            observer()
        }
    }

    private func scheduleApprovalTimeout(_ req: FfiApprovalRequest) {
        guard enableApprovalTimers else { return }
        let timeoutNs = req.timeoutSecs &* 1_000_000_000
        let requestId = req.requestId
        let approvalId = req.id
        let task = Task { [weak self] in
            if timeoutNs > 0 {
                try? await Task.sleep(nanoseconds: timeoutNs)
            }
            guard !Task.isCancelled, let self else { return }
            self.lock.lock()
            let stillPending = self._pendingApprovals.contains { $0.id == approvalId }
            if stillPending {
                self._pendingApprovals.removeAll { $0.id == approvalId }
            }
            self.approvalTimers.removeValue(forKey: approvalId)
            let observers = stillPending ? Array(self.stateObservers.values) : []
            self.lock.unlock()

            if stillPending {
                self.notifications.cancelApprovalNotification(approvalId: approvalId)
                self.debugLog?.append(
                    tag: "approval",
                    level: "I",
                    message: "approval timed out id=\(approvalId) req=\(requestId)"
                )
                for observer in observers {
                    observer()
                }
            }
        }
        lock.lock()
        approvalTimers.removeValue(forKey: approvalId)?.cancel()
        approvalTimers[approvalId] = task
        lock.unlock()
    }
}
