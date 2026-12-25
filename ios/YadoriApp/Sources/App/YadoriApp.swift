import SwiftUI
import UIKit

@main
struct YadoriApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @Environment(\.scenePhase) private var scenePhase

    private let container: AppContainer
    @State private var viewModel: YadoriViewModel
    @State private var backgroundDrainTask: Task<Void, Never>?

    init() {
        let appContainer = AppContainer()
        let vm = YadoriViewModel(
            client: appContainer.coreClient,
            bridge: appContainer.platformBridge,
            preferences: appContainer.preferences,
            debugLog: appContainer.debugLogBuffer
        )
        self.container = appContainer
        self._viewModel = State(initialValue: vm)
        appContainer.initializeAsync()
    }

    var body: some Scene {
        WindowGroup {
            MainTabView(container: container, viewModel: viewModel)
                .task {
                    appDelegate.container = container
                    appDelegate.onRefreshRequested = { [viewModel] in
                        viewModel.refresh()
                    }
                    appDelegate.onOpenConsent = { [viewModel] consentId in
                        viewModel.openConsent(consentId: consentId)
                    }
                    await container.awaitInitialized()
                    viewModel.refresh()
                    updateIdleTimer()
                }
                .onOpenURL { url in
                    Task {
                        await viewModel.inspectPackageFile(url: url)
                    }
                }
                .onChange(of: scenePhase) { _, newPhase in
                    handleScenePhaseChange(newPhase)
                }
                .onChange(of: viewModel.keepScreenAwake) { _, _ in
                    updateIdleTimer()
                }
                .onChange(of: viewModel.status.tunnelState) { _, _ in
                    updateIdleTimer()
                }
        }
    }

    private func handleScenePhaseChange(_ phase: ScenePhase) {
        switch phase {
        case .active:
            backgroundDrainTask?.cancel()
            backgroundDrainTask = nil
            Task {
                await container.awaitInitialized()
                if container.preferences.autoConnectOnLaunch && !container.preferences.relayUrl.isEmpty {
                    _ = await container.tunnelCoordinator.connectWithRetry(
                        relayUrl: container.preferences.relayUrl,
                        reason: .startup,
                        apnsToken: container.preferences.apnsToken,
                        apnsSandbox: container.preferences.apnsSandbox
                    )
                }
                viewModel.refresh()
                updateIdleTimer()
            }
        case .background:
            UIApplication.shared.isIdleTimerDisabled = false
            beginBackgroundDrain()
        case .inactive:
            break
        @unknown default:
            break
        }
    }

    @MainActor
    private func beginBackgroundDrain() {
        backgroundDrainTask?.cancel()
        final class BackgroundTaskBox: @unchecked Sendable {
            private let lock = NSLock()
            private var id: UIBackgroundTaskIdentifier = .invalid
            func set(_ newId: UIBackgroundTaskIdentifier) {
                lock.lock()
                id = newId
                lock.unlock()
            }
            func endIfNeeded() {
                lock.lock()
                let current = id
                id = .invalid
                lock.unlock()
                if current != .invalid {
                    UIApplication.shared.endBackgroundTask(current)
                }
            }
        }
        let box = BackgroundTaskBox()
        box.set(UIApplication.shared.beginBackgroundTask(withName: "yadori-tunnel-drain") {
            box.endIfNeeded()
        })
        backgroundDrainTask = Task {
            // Allow in-flight tool calls to finish before disconnecting (N-02 zero standby network).
            try? await Task.sleep(nanoseconds: 25_000_000_000)
            if !Task.isCancelled {
                await container.tunnelCoordinator.disconnect()
            }
            await MainActor.run {
                box.endIfNeeded()
            }
        }
    }

    private func updateIdleTimer() {
        let active = scenePhase == .active
        let tunnelActive = viewModel.status.tunnelState == "connected" || viewModel.status.tunnelState == "connecting"
        UIApplication.shared.isIdleTimerDisabled = active && tunnelActive && viewModel.keepScreenAwake
    }
}
