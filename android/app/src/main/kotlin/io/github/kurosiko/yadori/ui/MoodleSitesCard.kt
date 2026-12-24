package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.ui.Alignment
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.ui.config.MoodleSites
import io.github.kurosiko.yadori.ui.config.MoodleSlot
import java.net.URI

@Composable
internal fun MoodleSitesCard(
    sites: MoodleSites,
    configured: Set<String>,
    saveConfig: (String) -> Boolean,
    saveSecret: (String, String) -> Boolean,
) {
    var editing by remember { mutableStateOf<MoodleSlot?>(null) }
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.moodle_sites), style = MaterialTheme.typography.titleMedium)
            if (sites.active.isEmpty()) {
                Text(stringResource(R.string.moodle_empty), style = MaterialTheme.typography.bodyMedium)
            } else if (sites.default == null) {
                Text(stringResource(R.string.moodle_missing), color = MaterialTheme.colorScheme.error)
            }
            for (slot in sites.active) {
                val url = sites.values[slot.url].orEmpty()
                val host = runCatching {
                    val uri = URI(url)
                    uri.host?.let { it + if (uri.port >= 0) ":${uri.port}" else "" }
                }.getOrNull().orEmpty()
                val fallback = stringResource(R.string.moodle_site, slot.number)
                val name = sites.values[slot.alias].orEmpty().ifBlank { host.ifBlank { fallback } }
                OutlinedCard(onClick = { editing = slot }, modifier = Modifier.fillMaxWidth()) {
                    ListItem(
                        headlineContent = { Text(name) },
                        overlineContent = {
                            val status = if (slot == sites.default) " · " + stringResource(R.string.moodle_default) else ""
                            Text(fallback + status, color = MaterialTheme.colorScheme.primary)
                        },
                        supportingContent = {
                            Column {
                                if (host.isNotEmpty() && name != host) Text(host)
                                val ready = slot.authenticated(configured)
                                Text(
                                    stringResource(if (ready) R.string.moodle_ready else R.string.moodle_pending),
                                    color = if (ready) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                                )
                            }
                        },
                        trailingContent = { Text(stringResource(R.string.action_edit), color = MaterialTheme.colorScheme.primary) },
                    )
                }
            }
            sites.next?.let { slot ->
                Button(onClick = { editing = slot }, modifier = Modifier.fillMaxWidth()) {
                    Text(stringResource(R.string.moodle_add))
                }
            }
        }
    }
    editing?.let { slot ->
        key(slot) {
            MoodleEditor(sites, slot, configured, saveConfig, saveSecret) { editing = null }
        }
    }
}

private enum class Credentials { Token, Login, Both }

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MoodleEditor(
    sites: MoodleSites,
    slot: MoodleSlot,
    configured: Set<String>,
    saveConfig: (String) -> Boolean,
    saveSecret: (String, String) -> Boolean,
    close: () -> Unit,
) {
    var url by remember { mutableStateOf(sites.values[slot.url].orEmpty()) }
    var alias by remember { mutableStateOf(sites.values[slot.alias].orEmpty()) }
    var service by remember { mutableStateOf(sites.values[slot.service].orEmpty()) }
    var advanced by remember { mutableStateOf(service.isNotBlank()) }
    var makeDefault by remember { mutableStateOf(sites.default == null || sites.default == slot) }
    var mode by remember {
        val hasLogin = slot.username in configured || slot.password in configured
        mutableStateOf(when {
            hasLogin && slot.token in configured -> Credentials.Both
            hasLogin -> Credentials.Login
            else -> Credentials.Token
        })
    }
    var confirmRemoval by remember { mutableStateOf(false) }
    var confirmReuse by remember { mutableStateOf(false) }
    // Credentials must never enter saved instance state, the config JSON or the view model.
    val drafts = remember { mutableStateMapOf<String, String>() }
    var failed by remember { mutableStateOf(false) }
    val normalized = url.trim()
    val valid = remember(normalized) {
        runCatching {
            val uri = URI(normalized)
            uri.scheme == "https" && uri.host != null && uri.rawQuery == null &&
                uri.rawFragment == null && '@' !in normalized
        }.getOrDefault(false)
    }
    val duplicate = sites.aliasTaken(slot, alias.trim())
    val keys = when (mode) {
        Credentials.Login -> listOf(slot.username, slot.password)
        Credentials.Token -> listOf(slot.token)
        Credentials.Both -> slot.secrets
    }
    // Only the displayed method is submitted. Blank replacements keep the sealed value.
    val editingLogin = slot.username in keys &&
        (!drafts[slot.username].isNullOrEmpty() || !drafts[slot.password].isNullOrEmpty())
    val missingLogin = editingLogin && (
        (slot.username !in configured && drafts[slot.username].isNullOrBlank()) ||
            (slot.password !in configured && drafts[slot.password].isNullOrEmpty())
        )
    val blankCredential = listOf(slot.token, slot.username).any { key ->
        key in keys && drafts[key]?.let { it.isNotEmpty() && it.isBlank() } == true
    }
    val reuse = slot.secrets.any { it in configured } &&
        normalized.trimEnd('/') != sites.values[slot.url].orEmpty().trimEnd('/')

    fun save() {
        val config = sites.update(slot, normalized, alias.trim(), service.trim(), makeDefault).getOrNull()
        failed = config == null || !saveConfig(config) || !keys.all { key ->
            val value = drafts[key].orEmpty()
            if (value.isEmpty()) true else saveSecret(key, value).also { if (it) drafts.remove(key) }
        }
        if (!failed) close()
    }

    if (confirmRemoval || confirmReuse) {
        val cancel = { confirmRemoval = false; confirmReuse = false }
        AlertDialog(
            onDismissRequest = cancel,
            title = { Text(stringResource(if (confirmRemoval) R.string.moodle_remove else R.string.moodle_url)) },
            text = {
                if (confirmRemoval) Text(stringResource(R.string.moodle_remove_confirm))
                else Text(stringResource(R.string.moodle_reuse) + "\n\n" + normalized)
            },
            confirmButton = {
                TextButton(onClick = {
                    if (confirmRemoval) {
                        failed = sites.remove(slot).getOrNull()?.let(saveConfig) != true
                        if (!failed) close()
                    } else save()
                    cancel()
                }) {
                    Text(stringResource(if (confirmRemoval) R.string.moodle_remove else R.string.moodle_continue))
                }
            },
            dismissButton = { TextButton(onClick = cancel) { Text(stringResource(R.string.action_cancel)) } },
        )
        return
    }
    AlertDialog(
        onDismissRequest = close,
        title = {
            val title = sites.values[slot.alias].orEmpty().ifBlank { stringResource(R.string.moodle_site, slot.number) }
            Text(if (slot in sites.active) title else stringResource(R.string.moodle_add))
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    url, { url = it }, Modifier.fillMaxWidth(), singleLine = true,
                    label = { Text(stringResource(R.string.moodle_url)) },
                    placeholder = { Text("https://moodle.example.edu") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    isError = url.isNotBlank() && !valid,
                )
                if (url.isNotBlank() && !valid) Text(stringResource(R.string.moodle_invalid_url), color = MaterialTheme.colorScheme.error)
                if (reuse) {
                    Text(stringResource(R.string.moodle_reuse), color = MaterialTheme.colorScheme.error)
                }
                OutlinedTextField(
                    alias, { alias = it }, Modifier.fillMaxWidth(), singleLine = true,
                    label = { Text(stringResource(R.string.moodle_alias)) }, isError = duplicate,
                )
                if (duplicate) Text(stringResource(R.string.moodle_duplicate), color = MaterialTheme.colorScheme.error)
                if (sites.active.any { it != slot } && sites.default != slot) {
                    Row(
                        Modifier.fillMaxWidth().toggleable(
                            value = makeDefault, role = Role.Checkbox, onValueChange = { makeDefault = it },
                        ),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Checkbox(checked = makeDefault, onCheckedChange = null)
                        Text(stringResource(R.string.moodle_make_default), Modifier.padding(vertical = 14.dp))
                    }
                }
                Text(stringResource(R.string.moodle_auth), style = MaterialTheme.typography.titleSmall)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for ((option, title) in listOf(
                        Credentials.Token to R.string.moodle_token,
                        Credentials.Login to R.string.moodle_login,
                        Credentials.Both to R.string.moodle_both,
                    )) {
                        FilterChip(
                            selected = mode == option,
                            onClick = { mode = option },
                            label = { Text(stringResource(title), style = MaterialTheme.typography.labelMedium) },
                            leadingIcon = if (mode == option) {
                                { SegmentedButtonDefaults.Icon(active = true) }
                            } else null,
                        )
                    }
                }
                if (mode == Credentials.Both) Text(stringResource(R.string.moodle_recovery))
                if (slot.secrets.any { it in configured }) Text(stringResource(R.string.moodle_keep))
                for (secret in keys) {
                    val label = when (secret) {
                        slot.token -> R.string.moodle_token
                        slot.username -> R.string.moodle_username
                        else -> R.string.moodle_password
                    }
                    OutlinedTextField(
                        drafts[secret].orEmpty(), { drafts[secret] = it }, Modifier.fillMaxWidth(),
                        label = {
                            val status = if (secret in configured) " · " + stringResource(R.string.badge_configured) else ""
                            Text(stringResource(label) + status)
                        },
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        singleLine = true,
                    )
                }
                if (blankCredential || missingLogin) {
                    Text(
                        stringResource(if (blankCredential) R.string.moodle_blank else R.string.moodle_pair),
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                TextButton(onClick = { advanced = !advanced }) {
                    Text(stringResource(R.string.moodle_advanced))
                }
                if (advanced) {
                    OutlinedTextField(
                        service, { service = it }, Modifier.fillMaxWidth(), singleLine = true,
                        label = { Text(stringResource(R.string.moodle_service)) },
                        placeholder = { Text("moodle_mobile_app") },
                    )
                    if (slot in sites.active) {
                        TextButton(onClick = { confirmRemoval = true }) {
                            Text(stringResource(R.string.moodle_remove), color = MaterialTheme.colorScheme.error)
                        }
                    }
                }
            }
        },
        confirmButton = {
            Column {
                if (failed) Text(stringResource(R.string.moodle_failed), color = MaterialTheme.colorScheme.error)
                Button(
                    enabled = valid && !duplicate && !missingLogin && !blankCredential,
                    onClick = { if (reuse) confirmReuse = true else save() },
                ) { Text(stringResource(R.string.action_save)) }
            }
        },
        dismissButton = { TextButton(onClick = close) { Text(stringResource(R.string.action_cancel)) } },
    )
}
