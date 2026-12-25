import SwiftUI
import UniformTypeIdentifiers

struct AuditJsonlDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.plainText] }
    var text: String

    init(text: String) {
        self.text = text
    }

    init(configuration: ReadConfiguration) throws {
        if let data = configuration.file.regularFileContents {
            self.text = String(decoding: data, as: UTF8.self)
        } else {
            self.text = ""
        }
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }
}

struct MainTabView: View {
    let container: AppContainer
    @Bindable var viewModel: YadoriViewModel

    @State private var selectedTab = 0
    @State private var debugLogs: [DebugLogEntry] = []
    @State private var showRelaySettings = false
    @State private var showDevMenu = false
    @State private var showPackageImporter = false
    @State private var showAuditExporter = false
    @State private var exportDocument = AuditJsonlDocument(text: "")
    @State private var logObserverId: UUID?
    @State private var stateObserverId: UUID?
    @State private var eventObserverId: UUID?

    var body: some View {
        ZStack(alignment: .bottom) {
            TabView(selection: $selectedTab) {
                HomeView(
                    viewModel: viewModel,
                    onConnect: {
                        if viewModel.relayUrl.isEmpty {
                            showRelaySettings = true
                        } else {
                            Task { await viewModel.connect() }
                        }
                    },
                    onDisconnect: {
                        Task { await viewModel.disconnect() }
                    },
                    onAddConnection: { selectedTab = 2 },
                    onOpenRelaySettings: { showRelaySettings = true },
                    onOpenDevMenu: { showDevMenu = true }
                )
                .tabItem {
                    Label(L("tab_home"), systemImage: "house.fill")
                }
                .tag(0)

                PluginsView(
                    viewModel: viewModel,
                    onPickPackage: { showPackageImporter = true }
                )
                .tabItem {
                    Label(L("tab_plugins"), systemImage: "puzzlepiece.extension.fill")
                }
                .tag(1)

                ConnectionsView(viewModel: viewModel)
                    .tabItem {
                        Label(L("tab_connections"), systemImage: "link")
                    }
                    .tag(2)

                SecurityView(viewModel: viewModel)
                    .tabItem {
                        Label(L("tab_security"), systemImage: "shield.fill")
                    }
                    .tag(3)

                LogsView(
                    viewModel: viewModel,
                    debugLogs: debugLogs,
                    onExportJsonl: {
                        switch viewModel.exportFilteredAuditJsonl() {
                        case .success(let jsonl):
                            exportDocument = AuditJsonlDocument(text: jsonl)
                            showAuditExporter = true
                        case .failure(let error):
                            viewModel.errorMessage = L("audit_export_failed", error.localizedDescription)
                        }
                    },
                    onClearDebugLogs: { container.debugLogBuffer.clear() }
                )
                .tabItem {
                    Label(L("tab_logs"), systemImage: "list.bullet.rectangle")
                }
                .tag(4)
            }

            if let message = viewModel.errorMessage ?? viewModel.infoMessage {
                let isError = viewModel.errorMessage != nil
                HStack(spacing: 12) {
                    Text(message)
                        .font(.footnote)
                        .foregroundStyle(isError ? Color.white : Color.primary)
                        .lineLimit(3)
                    Spacer(minLength: 4)
                    Button(L("action_close")) {
                        viewModel.clearMessages()
                    }
                    .font(.footnote.bold())
                    .foregroundStyle(isError ? Color.white : Color.accentColor)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(
                    RoundedRectangle(cornerRadius: 12)
                        .fill(isError ? Color.red : Color(.secondarySystemBackground))
                        .shadow(radius: 4)
                )
                .padding(.horizontal, 16)
                .padding(.bottom, 64)
            }
        }
        .onAppear {
            viewModel.refresh()
            if logObserverId == nil {
                logObserverId = container.debugLogBuffer.addObserver { entries in
                    Task { @MainActor in
                        debugLogs = entries
                    }
                }
            }
            if stateObserverId == nil {
                stateObserverId = container.platformBridge.addStateObserver {
                    Task { @MainActor in
                        viewModel.refresh()
                    }
                }
            }
            if eventObserverId == nil {
                eventObserverId = container.platformBridge.addEventObserver { _ in
                    Task { @MainActor in
                        viewModel.refresh()
                    }
                }
            }
        }
        .onDisappear {
            if let id = logObserverId {
                container.debugLogBuffer.removeObserver(id)
                logObserverId = nil
            }
            if let id = stateObserverId {
                container.platformBridge.removeStateObserver(id)
                stateObserverId = nil
            }
            if let id = eventObserverId {
                container.platformBridge.removeEventObserver(id)
                eventObserverId = nil
            }
        }
        .fileImporter(
            isPresented: $showPackageImporter,
            allowedContentTypes: [
                UTType(exportedAs: "io.github.kurosiko.yadori.package"),
                .zip,
                .data,
            ]
        ) { result in
            switch result {
            case .success(let url):
                Task { await viewModel.inspectPackageFile(url: url) }
            case .failure(let error):
                viewModel.errorMessage = L("package_read_failed", error.localizedDescription)
            }
        }
        .fileExporter(
            isPresented: $showAuditExporter,
            document: exportDocument,
            contentType: .plainText,
            defaultFilename: "yadori-audit.jsonl"
        ) { result in
            switch result {
            case .success:
                viewModel.infoMessage = L("audit_exported")
            case .failure(let error):
                viewModel.errorMessage = L("audit_export_failed", error.localizedDescription)
            }
        }
        .sheet(
            isPresented: Binding(
                get: { viewModel.pendingInstallPreview != nil },
                set: { if !$0 { viewModel.dismissInstallPreview() } }
            )
        ) {
            if let preview = viewModel.pendingInstallPreview {
                InstallPreviewSheet(
                    preview: preview,
                    onDismiss: { viewModel.dismissInstallPreview() },
                    onConfirm: { decisions, assignDefault in
                        Task {
                            await viewModel.confirmInstallPackage(
                                decisions: decisions,
                                assignToDefaultProfile: assignDefault
                            )
                        }
                    }
                )
            }
        }
        .sheet(isPresented: $showRelaySettings) {
            RelaySettingsSheet(
                initialRelayUrl: viewModel.relayUrl,
                defaultRelayUrl: container.preferences.defaultRelayUrl,
                onSave: { normalized in
                    viewModel.saveRelayUrl(normalized)
                }
            )
        }
        .sheet(isPresented: $viewModel.showConsentSheet) {
            ConsentSheet(viewModel: viewModel)
        }
        #if DEBUG
        .sheet(isPresented: $showDevMenu) {
            DeveloperMenuSheet(
                initialRelayUrl: container.preferences.relayUrl,
                initialRecordFrames: container.preferences.recordFrames,
                onSave: { relayUrl, recordFrames in
                    container.preferences.relayUrl = relayUrl
                    container.preferences.recordFrames = recordFrames
                    if recordFrames {
                        let framesUrl = container.coreDataDirectory.appendingPathComponent("frames.jsonl")
                        try? container.coreClient.setFrameRecorder(path: framesUrl.path, recordBodies: false)
                    }
                    viewModel.refresh()
                },
                onSimulateWake: {
                    Task { await viewModel.connect(reason: .pushWake) }
                },
                onDisconnect: {
                    Task { await viewModel.disconnect() }
                },
                onDumpStatus: {
                    viewModel.dumpStatusMessage()
                }
            )
        }
        #endif
    }
}

struct CatalogRefreshBanner: View {
    let onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text(L("catalog_refresh_notice"))
                .font(.footnote)
                .foregroundStyle(.primary)
            Spacer()
            Button(L("action_close"), action: onDismiss)
                .font(.footnote.bold())
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 10)
                .fill(Color.accentColor.opacity(0.14))
        )
    }
}
