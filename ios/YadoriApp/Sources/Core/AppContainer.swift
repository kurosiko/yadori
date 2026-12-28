import Foundation
import Network

/// Manual dependency container matching Android `AppContainer.kt`.
final class AppContainer: @unchecked Sendable {
    let debugLogBuffer = DebugLogBuffer()
    let preferences = AppPreferences()
    let notifications = IosNotificationManager()
    let crypto: KeychainCrypto
    let platformBridge: PlatformBridge
    let coreClient: YadoriCoreClient
    let tunnelCoordinator: TunnelCoordinator

    private let pathMonitor = NWPathMonitor()
    private let monitorQueue = DispatchQueue(label: "com.yadori.network.monitor")
    private var initTask: Task<Void, Never>?
    private var monitorStarted = false
    private let lock = NSLock()

    init() {
        let cryptoImpl: KeychainCrypto
        do {
            cryptoImpl = try IosKeychainCryptoManager()
        } catch {
            debugLogBuffer.append(
                tag: "crypto",
                level: "E",
                message: "Keychain init failed (\(type(of: error))); falling back to ephemeral in-memory keys"
            )
            cryptoImpl = InMemoryKeychainCrypto()
        }
        self.crypto = cryptoImpl

        let bridge = PlatformBridge(
            crypto: cryptoImpl,
            notifications: notifications,
            debugLog: debugLogBuffer
        )
        self.platformBridge = bridge

        let dataDir = Self.prepareCoreDataDirectory()
        let config = FfiCoreConfig(
            dataDir: dataDir.path,
            executionMode: .pulley,
            verificationMode: .requireSignature,
            askTimeoutSecs: 45,
            rateLimitPerMin: 30,
            auditRetentionDays: 30
        )

        let handle: YadoriCoreHandle
        do {
            handle = try YadoriCoreHandle(config: config, platform: bridge)
        } catch {
            fatalError("Failed to initialize YadoriCoreHandle: \(error)")
        }

        #if DEBUG
        if preferences.recordFrames {
            let framesUrl = dataDir.appendingPathComponent("frames.jsonl")
            try? handle.setFrameRecorder(path: framesUrl.path, recordBodies: false)
        }
        #endif

        let client = UniFfiYadoriCoreClient(handle: handle)
        self.coreClient = client
        self.tunnelCoordinator = TunnelCoordinator(
            clientProvider: { client },
            debugLog: debugLogBuffer
        )
        notifications.registerCategories()
    }

    var coreDataDirectory: URL {
        Self.prepareCoreDataDirectory()
    }

    func initializeAsync() {
        lock.lock()
        if initTask != nil {
            lock.unlock()
            return
        }
        let task = Task { [weak self] in
            guard let self else { return }
            do {
                try await self.coreClient.start()
                await self.installBundledHelloIfNeeded()
                self.startNetworkMonitor()
                if self.preferences.autoConnectOnLaunch && !self.preferences.relayUrl.isEmpty {
                    _ = await self.tunnelCoordinator.connectWithRetry(
                        relayUrl: self.preferences.relayUrl,
                        reason: .startup,
                        apnsToken: self.preferences.apnsToken,
                        apnsSandbox: self.preferences.apnsSandbox
                    )
                } else {
                    await self.tunnelCoordinator.syncApnsToken(
                        apnsToken: self.preferences.apnsToken,
                        sandbox: self.preferences.apnsSandbox
                    )
                }
            } catch {
                self.debugLogBuffer.append(
                    tag: "init",
                    level: "E",
                    message: "failed to initialize YadoriCore: \(type(of: error))"
                )
            }
        }
        initTask = task
        lock.unlock()
    }

    func awaitInitialized() async {
        lock.lock()
        let task = initTask
        lock.unlock()
        await task?.value
    }

    private func installBundledHelloIfNeeded() async {
        let existing = (try? coreClient.listPlugins()) ?? []
        if existing.contains(where: { $0.id == "hello" }) {
            return
        }
        guard let url = Bundle.main.url(forResource: "hello", withExtension: "yadori") else {
            debugLogBuffer.append(tag: "init", level: "W", message: "bundled hello.yadori not found in app bundle")
            return
        }
        do {
            let bytes = try Data(contentsOf: url)
            let info = try await coreClient.installPackageDirect(
                bytes: bytes,
                decisions: FfiPermissionDecisions(network: false, storage: false, notifications: false)
            )
            let profiles = try coreClient.listProfiles()
            let defaultProfile: FfiProfileInfo
            if let found = profiles.first(where: { $0.slug == "default" }) {
                defaultProfile = found
            } else {
                defaultProfile = try coreClient.upsertProfile(id: "default", slug: "default", name: "Default")
            }
            if !defaultProfile.pluginIds.contains(info.id) {
                try coreClient.setProfilePlugins(
                    profileId: defaultProfile.id,
                    pluginIds: defaultProfile.pluginIds + [info.id]
                )
            }
            debugLogBuffer.append(tag: "init", level: "I", message: "installed bundled hello plugin v\(info.version)")
        } catch {
            debugLogBuffer.append(tag: "init", level: "W", message: "failed to install bundled hello: \(type(of: error))")
        }
    }

    private func startNetworkMonitor() {
        lock.lock()
        if monitorStarted {
            lock.unlock()
            return
        }
        monitorStarted = true
        lock.unlock()

        pathMonitor.pathUpdateHandler = { [weak self] path in
            guard let self, path.status == .satisfied else { return }
            self.coreClient.triggerReconnect()
            Task {
                await self.tunnelCoordinator.onNetworkAvailable()
            }
        }
        pathMonitor.start(queue: monitorQueue)
    }

    private static func prepareCoreDataDirectory() -> URL {
        let fm = FileManager.default
        let base = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? fm.temporaryDirectory
        var dir = base.appendingPathComponent("yadori-core", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)

        // Exclude SQLite database and device metadata from iCloud/iTunes backups (matches Android allowBackup=false).
        var resourceValues = URLResourceValues()
        resourceValues.isExcludedFromBackup = true
        try? dir.setResourceValues(resourceValues)
        return dir
    }
}
