package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R

@Composable
fun ConnectionsScreen(
    state: YadoriUiState,
    onCreateProfile: (slug: String, name: String) -> Unit,
    onCopyUrl: (String) -> Unit,
    onShareUrl: (String) -> Unit,
    onRevokeGrant: (String) -> Unit,
    onResolveConsent: (String, Boolean) -> Unit,
) {
    var showCreateDialog by remember { mutableStateOf(false) }
    var qrUrl by remember { mutableStateOf<String?>(null) }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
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
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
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
                    if (endpoint == null) {
                        Text(
                            stringResource(R.string.no_relay_url),
                            style = MaterialTheme.typography.bodySmall,
                        )
                    } else {
                        Text(endpoint, style = MaterialTheme.typography.bodySmall)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
                Card(modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(14.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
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
                        }
                        if (!isRevoked) {
                            OutlinedButton(onClick = { onRevokeGrant(grant.id) }) {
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
