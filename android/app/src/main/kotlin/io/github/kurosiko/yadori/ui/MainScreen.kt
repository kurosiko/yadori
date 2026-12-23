package io.github.kurosiko.yadori.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Extension
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.automirrored.filled.ListAlt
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.core.AppContainer
import io.github.kurosiko.yadori.service.TunnelService
import kotlinx.coroutines.launch
import uniffi.yadori_ffi.FfiConnectReason

private data class NavTab(val labelRes: Int, val icon: ImageVector)

@Composable
fun MainScreen(
    container: AppContainer,
    viewModel: YadoriViewModel,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }
    val state by viewModel.state.collectAsState()
    var selectedTab by remember { mutableIntStateOf(0) }
    var showDevMenu by remember { mutableStateOf(false) }

    val tabs = listOf(
        NavTab(R.string.tab_home, Icons.Filled.Home),
        NavTab(R.string.tab_plugins, Icons.Filled.Extension),
        NavTab(R.string.tab_connections, Icons.Filled.Link),
        NavTab(R.string.tab_security, Icons.Filled.Security),
        NavTab(R.string.tab_logs, Icons.AutoMirrored.Filled.ListAlt),
    )

    LaunchedEffect(Unit) {
        viewModel.refresh()
        container.platformBridge.events.collect {
            viewModel.refresh()
        }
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

    val copiedText = stringResource(R.string.url_copied)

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
                    onConnect = {
                        val relayUrl = container.preferences.relayUrl
                        if (relayUrl.isBlank()) {
                            showDevMenu = true
                        } else {
                            context.startForegroundService(
                                Intent(context, TunnelService::class.java)
                                    .setAction(TunnelService.ACTION_CONNECT),
                            )
                            scope.launch { viewModel.connect(relayUrl) }
                        }
                    },
                    onDisconnect = {
                        context.startService(
                            Intent(context, TunnelService::class.java)
                                .setAction(TunnelService.ACTION_DISCONNECT),
                        )
                        scope.launch { viewModel.disconnect() }
                    },
                    onAddConnection = { selectedTab = 2 },
                    onOpenDevMenu = { showDevMenu = true },
                )

                1 -> PlaceholderTab(stringResource(R.string.tab_plugins))
                2 -> ConnectionsScreen(
                    state = state,
                    onCreateProfile = { slug, name -> viewModel.createProfile(slug, name) },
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
                )

                3 -> PlaceholderTab(stringResource(R.string.tab_security))
                4 -> PlaceholderTab(stringResource(R.string.tab_logs))
            }
        }
    }

    if (showDevMenu) {
        DeveloperMenuDialog(
            initialRelayUrl = container.preferences.relayUrl,
            initialUsePulley = container.preferences.usePulley,
            initialRecordFrames = container.preferences.recordFrames,
            onDismiss = { showDevMenu = false },
            onSave = { relayUrl, usePulley, recordFrames ->
                container.preferences.relayUrl = relayUrl
                container.preferences.usePulley = usePulley
                container.preferences.recordFrames = recordFrames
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

@Composable
private fun PlaceholderTab(title: String) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .padding(24.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(title)
            Text(stringResource(R.string.placeholder_m4))
        }
    }
}
