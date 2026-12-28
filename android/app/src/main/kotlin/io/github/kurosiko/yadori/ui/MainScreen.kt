package io.github.kurosiko.yadori.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ListAlt
import androidx.compose.material.icons.filled.Extension
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.filled.Security
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.core.AppContainer
import io.github.kurosiko.yadori.service.TunnelService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.yadori_ffi.FfiConnectReason
import uniffi.yadori_ffi.FfiPolicyScope
import java.io.ByteArrayOutputStream
import java.io.File

private data class NavTab(val labelRes: Int, val icon: ImageVector)

@Composable
fun MainScreen(
    container: AppContainer,
    viewModel: YadoriViewModel,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }
    val state by viewModel.state.collectAsState()
    val debugLogs by container.debugLogBuffer.entries.collectAsState()
    val pendingApprovals by container.platformBridge.pendingApprovals.collectAsState()
    var selectedTab by remember { mutableIntStateOf(0) }
    var showDevMenu by remember { mutableStateOf(false) }
    var showRelaySettings by remember { mutableStateOf(false) }
    var relayUrlState by remember { mutableStateOf(container.preferences.relayUrl) }
    var permanentMode by remember { mutableStateOf(container.preferences.permanentMode) }
    var permanentChargingOnly by remember { mutableStateOf(container.preferences.permanentChargingOnly) }
    var autoConnectOnBoot by remember { mutableStateOf(container.preferences.autoConnectOnBoot) }

    val tabs = listOf(
        NavTab(R.string.tab_home, Icons.Filled.Home),
        NavTab(R.string.tab_plugins, Icons.Filled.Extension),
        NavTab(R.string.tab_connections, Icons.Filled.Link),
        NavTab(R.string.tab_security, Icons.Filled.Security),
        NavTab(R.string.tab_logs, Icons.AutoMirrored.Filled.ListAlt),
    )

    val copiedText = stringResource(R.string.url_copied)
    val auditExportedText = stringResource(R.string.audit_exported)

    val packagePickerLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    val stream = context.contentResolver.openInputStream(uri)
                        ?: error("Unable to open selected file")
                    stream.use { input ->
                        val out = ByteArrayOutputStream()
                        val buf = ByteArray(16 * 1024)
                        var total = 0
                        while (true) {
                            val read = input.read(buf)
                            if (read < 0) break
                            total += read
                            if (total > YadoriViewModel.MAX_PACKAGE_BYTES) {
                                error("Package exceeds 50 MB limit")
                            }
                            out.write(buf, 0, read)
                        }
                        out.toByteArray()
                    }
                }
            }.onSuccess { bytes ->
                viewModel.inspectPackageBytes(bytes)
            }.onFailure { err ->
                snackbarHostState.showSnackbar(
                    resources.getString(R.string.package_read_failed, err.message ?: err.javaClass.simpleName),
                )
            }
        }
    }

    val exportAuditLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.CreateDocument("application/x-ndjson"),
    ) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            viewModel.exportFilteredAuditJsonl()
                .onSuccess { jsonl ->
                    runCatching {
                        withContext(Dispatchers.IO) {
                            val stream = context.contentResolver.openOutputStream(uri)
                                ?: error("Unable to open destination file")
                            stream.use { out ->
                                out.write(jsonl.toByteArray(Charsets.UTF_8))
                            }
                        }
                    }.onSuccess {
                        snackbarHostState.showSnackbar(auditExportedText)
                    }.onFailure { err ->
                        snackbarHostState.showSnackbar(
                            resources.getString(
                                R.string.audit_export_failed,
                                err.message ?: err.javaClass.simpleName,
                            ),
                        )
                    }
                }
                .onFailure { err ->
                    snackbarHostState.showSnackbar(
                        resources.getString(
                            R.string.audit_export_failed,
                            err.message ?: err.javaClass.simpleName,
                        ),
                    )
                }
        }
    }

    LaunchedEffect(Unit) {
        viewModel.refresh()
        container.platformBridge.events.collect {
            viewModel.refresh()
        }
    }
    LaunchedEffect(pendingApprovals) {
        viewModel.refresh()
    }
    LaunchedEffect(state.errorMessage, state.infoMessage) {
        state.errorMessage?.let {
            snackbarHostState.showSnackbar(it)
            viewModel.clearMessages()
        }
        state.infoMessage?.let {
            snackbarHostState.showSnackbar(it)
            viewModel.clearMessages()
        }
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        bottomBar = {
            NavigationBar {
                tabs.forEachIndexed { index, tab ->
                    val label = stringResource(tab.labelRes)
                    NavigationBarItem(
                        selected = selectedTab == index,
                        onClick = {
                            selectedTab = index
                            viewModel.refresh()
                        },
                        icon = { Icon(tab.icon, contentDescription = label) },
                        label = { Text(label) },
                    )
                }
            }
        },
    ) { padding ->
        Box(modifier = Modifier.padding(padding)) {
            when (selectedTab) {
                0 -> HomeScreen(
                    state = state,
                    permanentMode = permanentMode,
                    permanentChargingOnly = permanentChargingOnly,
                    onSetPermanentMode = { enabled ->
                        permanentMode = enabled
                        container.preferences.permanentMode = enabled
                        if (container.preferences.relayUrl.isNotBlank()) {
                            if (enabled) {
                                context.startForegroundService(
                                    Intent(context, TunnelService::class.java)
                                        .setAction(TunnelService.ACTION_CONNECT),
                                )
                            } else {
                                context.startService(
                                    Intent(context, TunnelService::class.java)
                                        .setAction(TunnelService.ACTION_CONNECT),
                                )
                            }
                        }
                    },
                    onSetPermanentChargingOnly = { enabled ->
                        permanentChargingOnly = enabled
                        container.preferences.permanentChargingOnly = enabled
                        if (permanentMode && TunnelService.isRunning) {
                            context.startService(
                                Intent(context, TunnelService::class.java)
                                    .setAction(TunnelService.ACTION_REFRESH_MODE),
                            )
                        }
                    },
                    autoConnectOnBoot = autoConnectOnBoot,
                    onSetAutoConnectOnBoot = { enabled ->
                        autoConnectOnBoot = enabled
                        container.preferences.autoConnectOnBoot = enabled
                    },
                    onConnect = {
                        val relayUrl = container.preferences.relayUrl
                        if (relayUrl.isBlank()) {
                            showRelaySettings = true
                        } else {
                            context.startForegroundService(
                                Intent(context, TunnelService::class.java)
                                    .setAction(TunnelService.ACTION_CONNECT),
                            )
                        }
                    },
                    onDisconnect = {
                        if (TunnelService.isRunning) {
                            context.startService(
                                Intent(context, TunnelService::class.java)
                                    .setAction(TunnelService.ACTION_DISCONNECT),
                            )
                        } else {
                            scope.launch { viewModel.disconnect() }
                        }
                    },
                    onAddConnection = { selectedTab = 2 },
                    onOpenDevMenu = { showDevMenu = true },
                    onResolveApproval = { id, decision -> viewModel.resolveApproval(id, decision) },
                    onApproveAlways = { req -> viewModel.approveAlways(req) },
                    relayUrl = relayUrlState,
                    onOpenRelaySettings = { showRelaySettings = true },
                )

                1 -> PluginsScreen(
                    state = state,
                    onPickPackage = { packagePickerLauncher.launch(arrayOf("*/*")) },
                    onSetEnabled = { id, enabled -> scope.launch { viewModel.setPluginEnabled(id, enabled) } },
                    onUninstall = { id -> scope.launch { viewModel.uninstallPlugin(id) } },
                    onSetToolPolicy = { s, p, t, r -> viewModel.setToolPolicy(s, p, t, r) },
                    onResetToolPolicy = { s, p, t -> viewModel.resetToolPolicy(s, p, t) },
                    onSaveConfig = { id, json -> viewModel.savePluginConfig(id, json) },
                    onSaveSecret = { id, key, value -> viewModel.savePluginSecret(id, key, value) },
                    onDismissCatalogNotice = { viewModel.dismissCatalogRefreshNotice() },
                    onSetWriteToolsPolicy = { pluginId, allow -> viewModel.setWriteToolsPolicy(pluginId, allow) },
                )

                2 -> ConnectionsScreen(
                    state = state,
                    onCreateProfile = { slug, name -> viewModel.createProfile(slug, name) },
                    onUpdateProfile = { id, slug, name, ids -> viewModel.updateProfile(id, slug, name, ids) },
                    onDeleteProfile = { id -> viewModel.deleteProfile(id) },
                    onResendCatalog = { profile -> viewModel.resendProfileCatalog(profile) },
                    onSetProfileToolPolicy = { profileId, pluginId, tool, rule ->
                        val scopeObj = FfiPolicyScope.Profile(profileId)
                        if (rule == null) {
                            viewModel.resetToolPolicy(scopeObj, pluginId, tool)
                        } else {
                            viewModel.setToolPolicy(scopeObj, pluginId, tool, rule)
                        }
                    },
                    onCopyUrl = { url ->
                        val cm = context.getSystemService(ClipboardManager::class.java)
                        cm?.setPrimaryClip(ClipData.newPlainText("Yadori endpoint", url))
                        scope.launch { snackbarHostState.showSnackbar(copiedText) }
                    },
                    onShareUrl = { url ->
                        val shareIntent = Intent(Intent.ACTION_SEND).apply {
                            type = "text/plain"
                            putExtra(Intent.EXTRA_TEXT, url)
                        }
                        context.startActivity(Intent.createChooser(shareIntent, null))
                    },
                    onRevokeGrant = { grantId -> scope.launch { viewModel.revokeGrant(grantId) } },
                    onResolveConsent = { id, approved -> viewModel.resolveConsent(id, approved) },
                    onDismissCatalogNotice = { viewModel.dismissCatalogRefreshNotice() },
                )

                3 -> SecurityScreen(
                    state = state,
                    onResolveApproval = { id, decision -> viewModel.resolveApproval(id, decision) },
                    onResetToolPolicy = { s, p, t -> viewModel.resetToolPolicy(s, p, t) },
                    onApproveAlways = { req -> viewModel.approveAlways(req) },
                )

                4 -> LogsScreen(
                    state = state,
                    debugLogs = debugLogs,
                    onUpdateFilter = { filter -> viewModel.updateAuditFilter(filter) },
                    onRefresh = { viewModel.refresh() },
                    onExportJsonl = { exportAuditLauncher.launch("yadori-audit.jsonl") },
                    onClearDebugLogs = { container.debugLogBuffer.clear() },
                )
            }
        }
    }

    state.pendingInstallPreview?.let { preview ->
        InstallPreviewDialog(
            preview = preview,
            onDismiss = { viewModel.dismissInstallPreview() },
            onConfirm = { decisions, assignDefault ->
                scope.launch { viewModel.confirmInstallPackage(decisions, assignDefault) }
            },
        )
    }

    if (showRelaySettings) {
        RelaySettingsDialog(
            initialRelayUrl = relayUrlState,
            onDismiss = { showRelaySettings = false },
            onSave = { normalizedUrl ->
                if (normalizedUrl == BuildConfig.DEFAULT_RELAY_URL) {
                    container.preferences.resetRelayUrlToDefault()
                } else {
                    container.preferences.relayUrl = normalizedUrl
                }
                relayUrlState = container.preferences.relayUrl
                viewModel.refresh()
            },
        )
    }

    if (showDevMenu) {
        DeveloperMenuDialog(
            initialRelayUrl = container.preferences.relayUrl,
            initialUsePulley = container.preferences.usePulley,
            initialRecordFrames = container.preferences.recordFrames,
            onDismiss = { showDevMenu = false },
            onSave = { relayUrl, usePulley, recordFrames ->
                container.preferences.relayUrl = relayUrl
                relayUrlState = container.preferences.relayUrl
                container.preferences.usePulley = usePulley
                container.preferences.recordFrames = recordFrames
                if (BuildConfig.DEBUG && recordFrames) {
                    val framesFile = File(context.filesDir, "frames.jsonl")
                    runCatching {
                        container.coreClient.setFrameRecorder(framesFile.absolutePath, recordBodies = false)
                    }
                }
                viewModel.refresh()
            },
            onSimulateWake = {
                scope.launch {
                    val relay = container.preferences.relayUrl
                    if (relay.isNotBlank()) {
                        viewModel.connect(relay, FfiConnectReason.PUSH_WAKE)
                    }
                }
            },
            onDisconnect = { scope.launch { viewModel.disconnect() } },
            onDumpStatus = { viewModel.dumpStatusMessage() },
        )
    }
}
