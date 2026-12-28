import Foundation

/// Coordinates tunnel connections, APNs wakes, retry backoff, and graceful disconnects
/// (parity with Android `TunnelCoordinator.kt`).
/// Security invariant: never logs APNs tokens, payloads, or secrets.
actor TunnelCoordinator {
    static let defaultRetryDelaysNs: [UInt64] = [
        3_000_000_000,
        6_000_000_000,
        12_000_000_000,
    ]

    private let clientProvider: @Sendable () throws -> YadoriCoreClient
    private let debugLog: DebugLogBuffer?
    private var networkWaiters: [UUID: CheckedContinuation<Void, Never>] = [:]

    init(
        clientProvider: @escaping @Sendable () throws -> YadoriCoreClient,
        debugLog: DebugLogBuffer? = nil
    ) {
        self.clientProvider = clientProvider
        self.debugLog = debugLog
    }

    func onNetworkAvailable() {
        let waiters = networkWaiters
        networkWaiters.removeAll()
        for (_, continuation) in waiters {
            continuation.resume()
        }
    }

    @discardableResult
    func connectIfNeeded(
        relayUrl: String,
        reason: FfiConnectReason,
        apnsToken: String?,
        apnsSandbox: Bool
    ) async throws -> Bool {
        let normalizedUrl = relayUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !normalizedUrl.isEmpty else { return false }

        let client = try clientProvider()
        let status = client.status()
        let alreadyActiveForSameRelay =
            (status.tunnelState == "connected" || status.tunnelState == "connecting") &&
            status.relayUrl?.trimmingCharacters(in: .whitespacesAndNewlines) == normalizedUrl

        if !alreadyActiveForSameRelay {
            _ = try await client.connectTunnel(relayUrl: normalizedUrl, reason: reason)
            debugLog?.append(tag: "tunnel", level: "I", message: "tunnel connect requested reason=\(reason)")
        }
        await syncApnsToken(client: client, apnsToken: apnsToken, sandbox: apnsSandbox)
        return true
    }

    @discardableResult
    func connectWithRetry(
        relayUrl: String,
        reason: FfiConnectReason,
        apnsToken: String?,
        apnsSandbox: Bool,
        retryDelaysNs: [UInt64] = TunnelCoordinator.defaultRetryDelaysNs,
        waitBeforeRetry: (@Sendable (UInt64) async -> Void)? = nil
    ) async -> Bool {
        guard !relayUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return false
        }
        for attempt in 0...retryDelaysNs.count {
            do {
                return try await connectIfNeeded(
                    relayUrl: relayUrl,
                    reason: reason,
                    apnsToken: apnsToken,
                    apnsSandbox: apnsSandbox
                )
            } catch is CancellationError {
                return false
            } catch {
                debugLog?.append(
                    tag: "tunnel",
                    level: "W",
                    message: "tunnel connect attempt \(attempt + 1) failed: \(type(of: error))"
                )
            }
            if attempt < retryDelaysNs.count {
                let delayNs = retryDelaysNs[attempt]
                if let waitBeforeRetry {
                    await waitBeforeRetry(delayNs)
                } else {
                    await waitForNetworkOrTimeout(nanoseconds: delayNs)
                }
            }
        }
        return false
    }

    @discardableResult
    func handleWake(
        data: [String: String],
        fallbackRelayUrl: String,
        apnsToken: String?,
        apnsSandbox: Bool
    ) async -> Bool {
        guard let client = try? clientProvider() else {
            return false
        }
        var wakeOk = false
        do {
            try await client.onPush(data: data)
            wakeOk = true
        } catch {
            debugLog?.append(
                tag: "tunnel",
                level: "W",
                message: "onPush failed: \(type(of: error)); attempting fallback connect"
            )
        }

        if !wakeOk {
            let normalizedFallback = fallbackRelayUrl.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !normalizedFallback.isEmpty else { return false }
            do {
                _ = try await client.connectTunnel(relayUrl: normalizedFallback, reason: .pushWake)
            } catch {
                debugLog?.append(
                    tag: "tunnel",
                    level: "W",
                    message: "fallback wake connect failed: \(type(of: error))"
                )
                return false
            }
        }

        await syncApnsToken(client: client, apnsToken: apnsToken, sandbox: apnsSandbox)
        return true
    }

    func disconnect() async {
        guard let client = try? clientProvider() else { return }
        await client.disconnectTunnel()
        debugLog?.append(tag: "tunnel", level: "I", message: "tunnel disconnected")
    }

    func syncApnsToken(apnsToken: String?, sandbox: Bool) async {
        guard let client = try? clientProvider() else { return }
        await syncApnsToken(client: client, apnsToken: apnsToken, sandbox: sandbox)
    }

    private func syncApnsToken(client: YadoriCoreClient, apnsToken: String?, sandbox: Bool) async {
        guard let token = apnsToken, !token.isEmpty else { return }
        do {
            try await client.updateApnsToken(token, sandbox: sandbox)
            debugLog?.append(tag: "apns", level: "I", message: "APNs token synced (sandbox=\(sandbox))")
        } catch {
            debugLog?.append(tag: "apns", level: "W", message: "APNs token sync deferred: \(type(of: error))")
        }
    }

    private func waitForNetworkOrTimeout(nanoseconds: UInt64) async {
        let waiterId = UUID()
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            networkWaiters[waiterId] = continuation
            Task { [weak self] in
                try? await Task.sleep(nanoseconds: nanoseconds)
                await self?.resumeWaiter(id: waiterId)
            }
        }
    }

    private func resumeWaiter(id: UUID) {
        if let continuation = networkWaiters.removeValue(forKey: id) {
            continuation.resume()
        }
    }
}
