package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.core.FgsQuotaTracker
import uniffi.yadori_ffi.FfiApprovalDecision
import uniffi.yadori_ffi.FfiApprovalRequest

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun HomeScreen(
    state: YadoriUiState,
    permanentMode: Boolean = false,
    permanentChargingOnly: Boolean = false,
    onSetPermanentMode: (Boolean) -> Unit = {},
    onSetPermanentChargingOnly: (Boolean) -> Unit = {},
    autoConnectOnBoot: Boolean = true,
    onSetAutoConnectOnBoot: (Boolean) -> Unit = {},
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onAddConnection: () -> Unit,
    onOpenDevMenu: () -> Unit,
    onResolveApproval: (approvalId: String, decision: FfiApprovalDecision) -> Unit = { _, _ -> },
    onApproveAlways: (FfiApprovalRequest) -> Unit = {},
    relayUrl: String = BuildConfig.DEFAULT_RELAY_URL,
    onOpenRelaySettings: () -> Unit = {},
) {
    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        text = if (state.status.running) {
                            stringResource(R.string.status_running)
                        } else {
                            stringResource(R.string.status_stopped)
                        },
                        style = MaterialTheme.typography.titleLarge,
                    )
                    Text(stringResource(R.string.status_tunnel, state.status.tunnelState))
                    Text(
                        stringResource(R.string.status_relay_url, relayUrl.ifBlank { "-" }),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Text(stringResource(R.string.status_mode, state.status.executionMode))
                    Text(
                        stringResource(
                            R.string.status_plugins_tools,
                            state.status.enabledPluginCount.toInt(),
                            state.status.toolCount.toInt(),
                        ),
                    )
                    Spacer(modifier = Modifier.height(6.dp))
                    Text(
                        stringResource(
                            R.string.status_fgs_usage,
                            FgsQuotaTracker.formatDuration(state.fgsElapsedMs),
                        ),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    LinearProgressIndicator(
                        progress = {
                            (state.fgsElapsedMs.toFloat() / FgsQuotaTracker.DAILY_LIMIT_MS.toFloat())
                                .coerceIn(0f, 1f)
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(modifier = Modifier.height(8.dp))
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Button(onClick = onConnect) {
                            Text(stringResource(R.string.action_connect))
                        }
                        OutlinedButton(onClick = onDisconnect) {
                            Text(stringResource(R.string.action_disconnect))
                        }
                        OutlinedButton(onClick = onAddConnection) {
                            Text(stringResource(R.string.action_add_connection))
                        }
                        OutlinedButton(
                            onClick = onOpenRelaySettings,
                            modifier = Modifier.testTag("relay_settings_button"),
                        ) {
                            Text(stringResource(R.string.action_relay_settings))
                        }
                    }
                    if (BuildConfig.DEBUG) {
                        OutlinedButton(onClick = onOpenDevMenu) {
                            Text(stringResource(R.string.action_dev_menu))
                        }
                    }
                }
            }
        }

        if (state.pendingApprovals.isNotEmpty()) {
            item {
                Text(
                    text = stringResource(R.string.section_pending_approvals),
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            items(state.pendingApprovals, key = { it.id }) { req ->
                PendingApprovalCard(
                    req = req,
                    onResolve = { decision -> onResolveApproval(req.id, decision) },
                    onApproveAlways = { onApproveAlways(req) },
                )
            }
        }

        item {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = stringResource(R.string.section_connection_mode),
                        style = MaterialTheme.typography.titleSmall,
                    )
                    androidx.compose.foundation.layout.Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val permanentModeLabel = stringResource(R.string.permanent_mode_label)
                        Text(
                            text = permanentModeLabel,
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        Switch(
                            checked = permanentMode,
                            onCheckedChange = onSetPermanentMode,
                            modifier = Modifier.semantics { contentDescription = permanentModeLabel },
                        )
                    }
                    androidx.compose.foundation.layout.Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val chargingOnlyLabel = stringResource(R.string.permanent_charging_only_label)
                        Text(
                            text = chargingOnlyLabel,
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Switch(
                            checked = permanentChargingOnly,
                            enabled = permanentMode,
                            onCheckedChange = onSetPermanentChargingOnly,
                            modifier = Modifier.semantics { contentDescription = chargingOnlyLabel },
                        )
                    }
                    Text(
                        text = if (BuildConfig.IS_GITHUB_FLAVOR) {
                            stringResource(R.string.permanent_mode_desc_github)
                        } else {
                            stringResource(R.string.permanent_mode_desc_play)
                        },
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    androidx.compose.foundation.layout.Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val autoConnectLabel = stringResource(R.string.auto_connect_on_boot_label)
                        Text(
                            text = autoConnectLabel,
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        Switch(
                            checked = autoConnectOnBoot,
                            onCheckedChange = onSetAutoConnectOnBoot,
                            modifier = Modifier.semantics { contentDescription = autoConnectLabel },
                        )
                    }
                    Text(
                        text = stringResource(R.string.auto_connect_on_boot_desc),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }

        if (state.fgsWarning) {
            item {
                Card(
                    colors = CardDefaults.cardColors(
                        containerColor = MaterialTheme.colorScheme.errorContainer,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = stringResource(R.string.warning_fgs_quota),
                        modifier = Modifier.padding(16.dp),
                        color = MaterialTheme.colorScheme.onErrorContainer,
                    )
                }
            }
        }

        item {
            Card(
                colors = CardDefaults.cardColors(
                    containerColor = MaterialTheme.colorScheme.surfaceVariant,
                ),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(modifier = Modifier.padding(16.dp)) {
                    Text(
                        text = stringResource(R.string.force_stop_guidance_title),
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = stringResource(R.string.force_stop_guidance_body),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }

        item {
            Text(
                text = stringResource(R.string.section_recent_activity),
                style = MaterialTheme.typography.titleMedium,
            )
        }

        if (state.recentAudit.isEmpty()) {
            item {
                Text(
                    text = stringResource(R.string.no_recent_activity),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        } else {
            items(state.recentAudit, key = { it.id }) { entry ->
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(12.dp)) {
                        Text(
                            text = "${entry.pluginId ?: "-"}.${entry.tool ?: "-"} · ${entry.decision}",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        Text(
                            text = "status=${entry.status ?: "-"} req=${entry.requestId}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        }
    }
}
