package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R
import uniffi.yadori_ffi.FfiInstallPreview
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiTofuStatus

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun InstallPreviewDialog(
    preview: FfiInstallPreview,
    onDismiss: () -> Unit,
    onConfirm: (decisions: FfiPermissionDecisions, assignToDefaultProfile: Boolean) -> Unit,
) {
    val hasNetwork = preview.requiredNetworkHosts.isNotEmpty()
    var allowNetwork by remember(preview.previewId) { mutableStateOf(hasNetwork) }
    var allowStorage by remember(preview.previewId) { mutableStateOf(preview.requestsStorage) }
    var allowNotifications by remember(preview.previewId) { mutableStateOf(preview.requestsNotifications) }
    var assignDefault by remember(preview.previewId) { mutableStateOf(true) }
    var keyChangeConfirmed by remember(preview.previewId) { mutableStateOf(false) }

    val keyChanged = preview.tofuStatus is FfiTofuStatus.PublisherChanged
    val installEnabled = !keyChanged || keyChangeConfirmed
    val hasWriteTool = preview.tools.any { !it.readOnlyHint }

    AlertDialog(
        onDismissRequest = onDismiss,
        modifier = Modifier.testTag("install_preview_dialog"),
        title = { Text(stringResource(R.string.install_preview_title)) },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 460.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "${preview.name} (${preview.pluginId}) v${preview.version}",
                    style = MaterialTheme.typography.titleMedium,
                )
                if (preview.description.isNotBlank()) {
                    Text(preview.description, style = MaterialTheme.typography.bodySmall)
                }

                // Publisher & TOFU status
                when (val tofu = preview.tofuStatus) {
                    FfiTofuStatus.FirstInstall -> {
                        Card(modifier = Modifier.fillMaxWidth()) {
                            Column(modifier = Modifier.padding(10.dp)) {
                                Text(
                                    stringResource(R.string.install_tofu_first),
                                    style = MaterialTheme.typography.labelLarge,
                                )
                                Text(
                                    preview.publisherFingerprint?.let {
                                        stringResource(R.string.install_publisher_fingerprint, it)
                                    } ?: stringResource(R.string.install_unsigned),
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    }
                    FfiTofuStatus.SamePublisher -> {
                        Card(
                            colors = CardDefaults.cardColors(
                                containerColor = MaterialTheme.colorScheme.secondaryContainer,
                            ),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(modifier = Modifier.padding(10.dp)) {
                                Text(
                                    stringResource(R.string.install_tofu_same),
                                    style = MaterialTheme.typography.labelLarge,
                                )
                                preview.publisherFingerprint?.let {
                                    Text(
                                        stringResource(R.string.install_publisher_fingerprint, it),
                                        style = MaterialTheme.typography.bodySmall,
                                    )
                                }
                            }
                        }
                    }
                    is FfiTofuStatus.PublisherChanged -> {
                        Card(
                            colors = CardDefaults.cardColors(
                                containerColor = MaterialTheme.colorScheme.errorContainer,
                            ),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(
                                modifier = Modifier.padding(10.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(
                                    stringResource(R.string.install_tofu_changed_title),
                                    style = MaterialTheme.typography.labelLarge,
                                    color = MaterialTheme.colorScheme.onErrorContainer,
                                )
                                Text(
                                    stringResource(
                                        R.string.install_tofu_changed_body,
                                        tofu.previousKey.take(24),
                                        tofu.newKey.take(24),
                                    ),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onErrorContainer,
                                )
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Checkbox(
                                        checked = keyChangeConfirmed,
                                        onCheckedChange = { keyChangeConfirmed = it },
                                        modifier = Modifier.testTag("confirm_key_change_checkbox"),
                                    )
                                    Text(
                                        stringResource(R.string.install_confirm_key_change),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onErrorContainer,
                                    )
                                }
                            }
                        }
                    }
                }

                // Warnings
                if (preview.warnings.isNotEmpty()) {
                    Card(
                        colors = CardDefaults.cardColors(
                            containerColor = MaterialTheme.colorScheme.tertiaryContainer,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(
                            modifier = Modifier.padding(10.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                stringResource(R.string.section_warnings),
                                style = MaterialTheme.typography.labelLarge,
                            )
                            preview.warnings.forEach { warning ->
                                Text("• $warning", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }

                // Capabilities (manifest + explicit user consent)
                Text(
                    stringResource(R.string.section_capabilities),
                    style = MaterialTheme.typography.titleSmall,
                )
                if (!hasNetwork && !preview.requestsStorage && !preview.requestsNotifications) {
                    Text(
                        stringResource(R.string.install_cap_none),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (hasNetwork) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        val networkLabel = stringResource(
                            R.string.install_cap_network,
                            preview.requiredNetworkHosts.joinToString(", "),
                        )
                        Text(
                            networkLabel,
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Switch(
                            checked = allowNetwork,
                            onCheckedChange = { allowNetwork = it },
                            modifier = Modifier
                                .testTag("install_cap_network_switch")
                                .semantics { contentDescription = networkLabel },
                        )
                    }
                }
                if (preview.requestsStorage) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        val storageLabel = stringResource(R.string.install_cap_storage)
                        Text(
                            storageLabel,
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Switch(
                            checked = allowStorage,
                            onCheckedChange = { allowStorage = it },
                            modifier = Modifier
                                .testTag("install_cap_storage_switch")
                                .semantics { contentDescription = storageLabel },
                        )
                    }
                }
                if (preview.requestsNotifications) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        val notifLabel = stringResource(R.string.install_cap_notifications)
                        Text(
                            notifLabel,
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Switch(
                            checked = allowNotifications,
                            onCheckedChange = { allowNotifications = it },
                            modifier = Modifier
                                .testTag("install_cap_notifications_switch")
                                .semantics { contentDescription = notifLabel },
                        )
                    }
                }

                if (preview.secrets.isNotEmpty()) {
                    Text(
                        stringResource(R.string.install_declared_secrets, preview.secrets.joinToString(", ")),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }

                // Tools list
                Text(
                    stringResource(R.string.section_tools_policies),
                    style = MaterialTheme.typography.titleSmall,
                )
                if (hasWriteTool) {
                    Text(
                        stringResource(R.string.install_write_tool_note),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.secondary,
                    )
                }
                preview.tools.forEach { tool ->
                    Column(modifier = Modifier.fillMaxWidth()) {
                        Text(tool.name, style = MaterialTheme.typography.bodyMedium)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            AssistChip(
                                onClick = {},
                                enabled = false,
                                label = {
                                    Text(
                                        if (tool.readOnlyHint) {
                                            stringResource(R.string.badge_read_only)
                                        } else {
                                            stringResource(R.string.badge_write)
                                        },
                                    )
                                },
                            )
                            if (tool.destructiveHint) {
                                AssistChip(
                                    onClick = {},
                                    enabled = false,
                                    label = { Text(stringResource(R.string.badge_destructive)) },
                                )
                            }
                        }
                    }
                }

                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(
                        checked = assignDefault,
                        onCheckedChange = { assignDefault = it },
                    )
                    Text(
                        stringResource(R.string.install_assign_default),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        },
        confirmButton = {
            Button(
                enabled = installEnabled,
                modifier = Modifier.testTag("install_confirm_button"),
                onClick = {
                    onConfirm(
                        FfiPermissionDecisions(
                            network = hasNetwork && allowNetwork,
                            storage = preview.requestsStorage && allowStorage,
                            notifications = preview.requestsNotifications && allowNotifications,
                        ),
                        assignDefault,
                    )
                },
            ) {
                Text(stringResource(R.string.action_install))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_cancel))
            }
        },
    )
}
