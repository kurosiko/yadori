package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiPolicyScope
import uniffi.yadori_ffi.FfiProfileInfo

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ConnectionsScreen(
    state: YadoriUiState,
    onCreateProfile: (slug: String, name: String) -> Unit,
    onUpdateProfile: (id: String, slug: String, name: String, pluginIds: List<String>) -> Unit,
    onDeleteProfile: (id: String) -> Unit,
    onResendCatalog: (FfiProfileInfo) -> Unit,
    onSetProfileToolPolicy: (profileId: String, pluginId: String, tool: String, rule: FfiPolicyRule?) -> Unit,
    onCopyUrl: (String) -> Unit,
    onShareUrl: (String) -> Unit,
    onRevokeGrant: (String) -> Unit,
    onResolveConsent: (String, Boolean) -> Unit,
    onDismissCatalogNotice: () -> Unit,
) {
    var showCreateDialog by remember { mutableStateOf(false) }
    var editingProfile by remember { mutableStateOf<FfiProfileInfo?>(null) }
    var qrUrl by remember { mutableStateOf<String?>(null) }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (state.catalogRefreshNotice != null) {
            item {
                CatalogRefreshBanner(onDismiss = onDismissCatalogNotice)
            }
        }

        if (state.pendingConsents.isNotEmpty()) {
            item {
                Text(
                    text = stringResource(R.string.section_pending_consents),
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            items(state.pendingConsents, key = { it.id }) { consent ->
                Card(
                    colors = CardDefaults.cardColors(
                        containerColor = MaterialTheme.colorScheme.primaryContainer,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = "${consent.clientName ?: consent.clientId} · code ${consent.matchCode}",
                            style = MaterialTheme.typography.titleSmall,
                        )
                        Text(stringResource(R.string.consent_profile, consent.profileSlug))
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = { onResolveConsent(consent.id, true) }) {
                                Text(stringResource(R.string.action_approve))
                            }
                            OutlinedButton(onClick = { onResolveConsent(consent.id, false) }) {
                                Text(stringResource(R.string.action_deny))
                            }
                        }
                    }
                }
            }
        }

        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = stringResource(R.string.section_profiles),
                    style = MaterialTheme.typography.titleMedium,
                )
                Button(onClick = { showCreateDialog = true }) {
                    Text(stringResource(R.string.action_create_profile))
                }
            }
        }

        items(state.profiles, key = { it.id }) { profile ->
            val endpoint = state.endpointUrls[profile.slug]
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("${profile.name} (${profile.slug})", style = MaterialTheme.typography.titleSmall)
                    Text(
                        stringResource(R.string.profile_plugins_count, profile.pluginIds.size),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OutlinedButton(
                            onClick = { editingProfile = profile },
                            modifier = Modifier.testTag("edit_profile_${profile.slug}"),
                        ) {
                            Text(stringResource(R.string.action_edit))
                        }
                        OutlinedButton(onClick = { onResendCatalog(profile) }) {
                            Text(stringResource(R.string.action_resend_catalog))
                        }
                    }
                    if (endpoint == null) {
                        Text(
                            stringResource(R.string.no_relay_url),
                            style = MaterialTheme.typography.bodySmall,
                        )
                    } else {
                        Text(endpoint, style = MaterialTheme.typography.bodySmall)
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            OutlinedButton(onClick = { onCopyUrl(endpoint) }) {
                                Text(stringResource(R.string.action_copy_url))
                            }
                            OutlinedButton(onClick = { onShareUrl(endpoint) }) {
                                Text(stringResource(R.string.action_share_url))
                            }
                            OutlinedButton(onClick = { qrUrl = endpoint }) {
                                Text(stringResource(R.string.action_show_qr))
                            }
                        }
                    }
                }
            }
        }

        item {
            Spacer(modifier = Modifier.height(6.dp))
            Text(
                text = stringResource(R.string.section_grants),
                style = MaterialTheme.typography.titleMedium,
            )
        }

        if (state.grants.isEmpty()) {
            item { Text(stringResource(R.string.no_grants)) }
        } else {
            items(state.grants, key = { it.id }) { grant ->
                val isRevoked = grant.revokedAt != null
                Card(
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("grant_card_${grant.id}"),
                ) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = grant.clientName ?: grant.clientId,
                            style = MaterialTheme.typography.titleSmall,
                        )
                        Text(
                            text = "profile=${grant.profileId} · ${
                                if (isRevoked) stringResource(R.string.grant_revoked_label)
                                else stringResource(R.string.grant_active_label)
                            }",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        if (!isRevoked) {
                            OutlinedButton(
                                onClick = { onRevokeGrant(grant.id) },
                                modifier = Modifier.testTag("revoke_grant_${grant.id}"),
                            ) {
                                Text(stringResource(R.string.action_revoke))
                            }
                        }
                    }
                }
            }
        }
    }

    if (showCreateDialog) {
        var slug by remember { mutableStateOf("") }
        var name by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showCreateDialog = false },
            title = { Text(stringResource(R.string.action_create_profile)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = slug,
                        onValueChange = { slug = it },
                        label = { Text(stringResource(R.string.profile_slug_label)) },
                        singleLine = true,
                    )
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it },
                        label = { Text(stringResource(R.string.profile_name_label)) },
                        singleLine = true,
                    )
                }
            },
            confirmButton = {
                Button(onClick = {
                    onCreateProfile(slug, name)
                    showCreateDialog = false
                }) {
                    Text(stringResource(R.string.action_save))
                }
            },
            dismissButton = {
                TextButton(onClick = { showCreateDialog = false }) {
                    Text(stringResource(R.string.action_cancel))
                }
            },
        )
    }

    editingProfile?.let { profile ->
        ProfileEditorDialog(
            profile = profile,
            state = state,
            onDismiss = { editingProfile = null },
            onSave = { name, selectedPlugins ->
                onUpdateProfile(profile.id, profile.slug, name, selectedPlugins)
                editingProfile = null
            },
            onDelete = {
                onDeleteProfile(profile.id)
                editingProfile = null
            },
            onSetProfileToolPolicy = { pluginId, tool, rule ->
                onSetProfileToolPolicy(profile.id, pluginId, tool, rule)
            },
        )
    }

    qrUrl?.let { url ->
        AlertDialog(
            onDismissRequest = { qrUrl = null },
            title = { Text(stringResource(R.string.action_show_qr)) },
            text = {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    QrCodeCanvas(content = url)
                    Text(url, style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = {
                TextButton(onClick = { qrUrl = null }) {
                    Text(stringResource(R.string.action_close))
                }
            },
        )
    }
}

@Composable
private fun ProfileEditorDialog(
    profile: FfiProfileInfo,
    state: YadoriUiState,
    onDismiss: () -> Unit,
    onSave: (name: String, pluginIds: List<String>) -> Unit,
    onDelete: () -> Unit,
    onSetProfileToolPolicy: (pluginId: String, tool: String, rule: FfiPolicyRule?) -> Unit,
) {
    var displayName by remember(profile.id) { mutableStateOf(profile.name) }
    val selectedPlugins = remember(profile.id) {
        mutableStateListOf<String>().apply { addAll(profile.pluginIds) }
    }
    var showDeleteConfirm by remember { mutableStateOf(false) }
    var editingToolOverride by remember { mutableStateOf<Pair<String, String>?>(null) }

    val profilePolicies = state.toolPolicies.filter { it.scope == "profile:${profile.id}" }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.profile_edit_title, profile.slug)) },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 440.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedTextField(
                    value = displayName,
                    onValueChange = { displayName = it },
                    label = { Text(stringResource(R.string.profile_name_label)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(
                    stringResource(R.string.profile_included_plugins),
                    style = MaterialTheme.typography.titleSmall,
                )
                if (state.plugins.isEmpty()) {
                    Text(stringResource(R.string.no_plugins), style = MaterialTheme.typography.bodySmall)
                } else {
                    state.plugins.forEach { plugin ->
                        val checked = selectedPlugins.contains(plugin.id)
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Checkbox(
                                checked = checked,
                                onCheckedChange = { isChecked ->
                                    if (isChecked) {
                                        if (!selectedPlugins.contains(plugin.id)) selectedPlugins.add(plugin.id)
                                    } else {
                                        selectedPlugins.remove(plugin.id)
                                    }
                                },
                            )
                            Text("${plugin.name} (${plugin.id})", style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }

                Text(
                    stringResource(R.string.profile_tool_overrides),
                    style = MaterialTheme.typography.titleSmall,
                )
                selectedPlugins.forEach { pluginId ->
                    val detail = state.pluginDetails[pluginId] ?: return@forEach
                    detail.tools.forEach { tool ->
                        val override = profilePolicies.firstOrNull {
                            it.pluginId == pluginId && it.tool == tool.name
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text("$pluginId.${tool.name}", style = MaterialTheme.typography.bodySmall)
                                Text(
                                    override?.policy ?: tool.effectiveDefaultPolicy,
                                    style = MaterialTheme.typography.labelSmall,
                                )
                            }
                            TextButton(onClick = { editingToolOverride = pluginId to tool.name }) {
                                Text(stringResource(R.string.action_change_policy))
                            }
                        }
                    }
                }

                if (profile.slug != "default") {
                    OutlinedButton(onClick = { showDeleteConfirm = true }) {
                        Text(stringResource(R.string.action_delete))
                    }
                }
            }
        },
        confirmButton = {
            Button(onClick = { onSave(displayName, selectedPlugins.toList()) }) {
                Text(stringResource(R.string.action_save))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_cancel))
            }
        },
    )

    editingToolOverride?.let { (pluginId, toolName) ->
        val tool = state.pluginDetails[pluginId]?.tools?.firstOrNull { it.name == toolName }
        val existingOverride = profilePolicies.firstOrNull {
            it.pluginId == pluginId && it.tool == toolName
        }
        val initial = when (existingOverride?.policy) {
            "allow" -> PolicySelection.ALLOW
            "ask" -> PolicySelection.ASK
            "deny" -> PolicySelection.DENY
            "allow_until_ask", "allow_until_deny" -> PolicySelection.ALLOW_UNTIL
            else -> PolicySelection.DEFAULT
        }
        ToolPolicyDialog(
            pluginId = pluginId,
            toolName = toolName,
            scopeLabel = FfiPolicyScope.Profile(profile.id).let { "profile:${it.slug}" },
            defaultPolicy = tool?.effectiveDefaultPolicy ?: "ask",
            readOnlyHint = tool?.readOnlyHint ?: false,
            initialRule = initial,
            onDismiss = { editingToolOverride = null },
            onSave = { rule -> onSetProfileToolPolicy(pluginId, toolName, rule) },
        )
    }

    if (showDeleteConfirm) {
        AlertDialog(
            onDismissRequest = { showDeleteConfirm = false },
            title = { Text(stringResource(R.string.action_delete)) },
            text = { Text(stringResource(R.string.profile_delete_confirm, profile.slug)) },
            confirmButton = {
                Button(onClick = {
                    showDeleteConfirm = false
                    onDelete()
                }) {
                    Text(stringResource(R.string.action_delete))
                }
            },
            dismissButton = {
                TextButton(onClick = { showDeleteConfirm = false }) {
                    Text(stringResource(R.string.action_cancel))
                }
            },
        )
    }
}
