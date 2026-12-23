package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.core.DebugLogEntry
import uniffi.yadori_ffi.FfiAuditEntry

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun LogsScreen(
    state: YadoriUiState,
    debugLogs: List<DebugLogEntry>,
    onUpdateFilter: (AuditFilterState) -> Unit,
    onRefresh: () -> Unit,
    onExportJsonl: () -> Unit,
    onClearDebugLogs: () -> Unit,
) {
    var showDebugTab by remember { mutableStateOf(false) }
    var selectedEntry by remember { mutableStateOf<FfiAuditEntry?>(null) }
    val decisionOptions = listOf(null to R.string.filter_all, "allow" to null, "deny" to null, "ask_rejected" to null, "ask_timeout" to null)

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Text(
                text = stringResource(R.string.tab_logs),
                style = MaterialTheme.typography.titleLarge,
            )
        }

        if (BuildConfig.DEBUG) {
            item {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = !showDebugTab,
                        onClick = { showDebugTab = false },
                        label = { Text(stringResource(R.string.section_audit_logs)) },
                    )
                    FilterChip(
                        selected = showDebugTab,
                        onClick = { showDebugTab = true },
                        label = { Text(stringResource(R.string.section_debug_logs)) },
                    )
                }
            }
        }

        if (showDebugTab && BuildConfig.DEBUG) {
            item {
                OutlinedButton(onClick = onClearDebugLogs) {
                    Text(stringResource(R.string.action_clear))
                }
            }
            if (debugLogs.isEmpty()) {
                item {
                    Text(
                        stringResource(R.string.no_debug_logs),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            } else {
                items(debugLogs.asReversed(), key = { it.id }) { log ->
                    Card(modifier = Modifier.fillMaxWidth()) {
                        Column(modifier = Modifier.padding(10.dp)) {
                            Text(
                                text = "[${log.level}] ${log.tag}",
                                style = MaterialTheme.typography.labelSmall,
                                fontFamily = FontFamily.Monospace,
                            )
                            Text(
                                text = log.message,
                                style = MaterialTheme.typography.bodySmall,
                                fontFamily = FontFamily.Monospace,
                            )
                        }
                    }
                }
            }
        } else {
            item {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(onClick = onRefresh) {
                        Text(stringResource(R.string.action_refresh))
                    }
                    OutlinedButton(onClick = onExportJsonl) {
                        Text(stringResource(R.string.action_export_jsonl))
                    }
                }
            }
            item {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    decisionOptions.forEach { (value, labelRes) ->
                        FilterChip(
                            selected = state.auditFilter.decision == value,
                            onClick = { onUpdateFilter(state.auditFilter.copy(decision = value)) },
                            label = {
                                Text(labelRes?.let { stringResource(it) } ?: value.orEmpty())
                            },
                        )
                    }
                }
            }
            if (state.plugins.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            stringResource(R.string.filter_plugin_label),
                            style = MaterialTheme.typography.labelSmall,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            FilterChip(
                                selected = state.auditFilter.pluginId == null,
                                onClick = { onUpdateFilter(state.auditFilter.copy(pluginId = null)) },
                                label = { Text(stringResource(R.string.filter_all)) },
                            )
                            state.plugins.forEach { plugin ->
                                FilterChip(
                                    selected = state.auditFilter.pluginId == plugin.id,
                                    onClick = { onUpdateFilter(state.auditFilter.copy(pluginId = plugin.id)) },
                                    label = { Text(plugin.id) },
                                )
                            }
                        }
                    }
                }
            }
            if (state.profiles.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            stringResource(R.string.filter_profile_label),
                            style = MaterialTheme.typography.labelSmall,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            FilterChip(
                                selected = state.auditFilter.profileId == null,
                                onClick = { onUpdateFilter(state.auditFilter.copy(profileId = null)) },
                                label = { Text(stringResource(R.string.filter_all)) },
                            )
                            state.profiles.forEach { profile ->
                                FilterChip(
                                    selected = state.auditFilter.profileId == profile.id,
                                    onClick = { onUpdateFilter(state.auditFilter.copy(profileId = profile.id)) },
                                    label = { Text(profile.slug) },
                                )
                            }
                        }
                    }
                }
            }

            if (state.auditEntries.isEmpty()) {
                item {
                    Text(
                        stringResource(R.string.no_audit_logs),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            } else {
                items(state.auditEntries, key = { it.id }) { entry ->
                    Card(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { selectedEntry = entry },
                    ) {
                        Column(
                            modifier = Modifier.padding(12.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text(
                                text = "${entry.pluginId ?: "-"}.${entry.tool ?: "-"} · ${entry.decision}",
                                style = MaterialTheme.typography.titleSmall,
                            )
                            Text(
                                text = "profile=${entry.profileId ?: "-"} status=${entry.status ?: "-"}",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Text(
                                text = "req=${entry.requestId}",
                                style = MaterialTheme.typography.labelSmall,
                                fontFamily = FontFamily.Monospace,
                            )
                        }
                    }
                }
            }
        }
    }

    selectedEntry?.let { entry ->
        AlertDialog(
            onDismissRequest = { selectedEntry = null },
            title = { Text(stringResource(R.string.audit_detail_title, entry.id.toInt())) },
            text = {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 420.dp)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text("ts: ${entry.ts}", style = MaterialTheme.typography.bodySmall)
                    Text("request_id: ${entry.requestId}", style = MaterialTheme.typography.bodySmall)
                    Text("client_id: ${entry.clientId ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("profile_id: ${entry.profileId ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("plugin: ${entry.pluginId ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("tool: ${entry.tool ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("decision: ${entry.decision}", style = MaterialTheme.typography.bodySmall)
                    Text("reason: ${entry.reason ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("status: ${entry.status ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("duration_ms: ${entry.durationMs ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    Text("output_bytes: ${entry.outputBytes ?: "-"}", style = MaterialTheme.typography.bodySmall)
                    entry.egressJson?.let { egress ->
                        Text("egress: $egress", style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                    }
                    entry.argsPreview?.let { preview ->
                        Text("args_preview: $preview", style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { selectedEntry = null }) {
                    Text(stringResource(R.string.action_close))
                }
            },
        )
    }
}
