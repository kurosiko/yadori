package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.ui.config.ConfigFieldKind
import io.github.kurosiko.yadori.ui.config.ConfigFieldSpec
import io.github.kurosiko.yadori.ui.config.ConfigSchemaParser
import io.github.kurosiko.yadori.ui.config.MoodleSites
import io.github.kurosiko.yadori.ui.config.enumOptionKey
import uniffi.yadori_ffi.FfiPluginDetail
import uniffi.yadori_ffi.FfiPluginInfo
import uniffi.yadori_ffi.FfiPluginToolInfo
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiPolicyScope
import uniffi.yadori_ffi.FfiToolPolicyInfo

@Composable
fun PluginsScreen(
    state: YadoriUiState,
    onPickPackage: () -> Unit,
    onSetEnabled: (id: String, enabled: Boolean) -> Unit,
    onUninstall: (id: String) -> Unit,
    onSetToolPolicy: (scope: FfiPolicyScope, pluginId: String, tool: String, rule: FfiPolicyRule) -> Unit,
    onResetToolPolicy: (scope: FfiPolicyScope, pluginId: String, tool: String) -> Unit,
    onSaveConfig: (id: String, configJson: String) -> Boolean,
    onSaveSecret: (id: String, key: String, value: String) -> Boolean,
    onDismissCatalogNotice: () -> Unit,
    onSetWriteToolsPolicy: (pluginId: String, allowWithoutAsk: Boolean) -> Unit = { _, _ -> },
) {
    var selectedPluginId by remember { mutableStateOf<String?>(null) }
    val selectedDetail = selectedPluginId?.let { state.pluginDetails[it] }

    if (selectedPluginId != null && selectedDetail != null) {
        PluginDetailScreen(
            detail = selectedDetail,
            onBack = { selectedPluginId = null },
            onPickUpdatePackage = onPickPackage,
            onSetEnabled = { enabled -> onSetEnabled(selectedDetail.id, enabled) },
            onUninstall = {
                onUninstall(selectedDetail.id)
                selectedPluginId = null
            },
            onSetToolPolicy = { tool, rule ->
                if (rule == null) {
                    onResetToolPolicy(FfiPolicyScope.Global, selectedDetail.id, tool)
                } else {
                    onSetToolPolicy(FfiPolicyScope.Global, selectedDetail.id, tool, rule)
                }
            },
            onSaveConfig = { json -> onSaveConfig(selectedDetail.id, json) },
            onSaveSecret = { key, value -> onSaveSecret(selectedDetail.id, key, value) },
            toolPolicies = state.toolPolicies,
            onSetWriteToolsPolicy = { allow -> onSetWriteToolsPolicy(selectedDetail.id, allow) },
        )
        return
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp)
            .testTag("plugins_list"),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (state.catalogRefreshNotice != null) {
            item {
                CatalogRefreshBanner(onDismiss = onDismissCatalogNotice)
            }
        }

        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = stringResource(R.string.tab_plugins),
                    style = MaterialTheme.typography.titleLarge,
                )
                Button(
                    onClick = onPickPackage,
                    modifier = Modifier.testTag("install_plugin_button"),
                ) {
                    Text(stringResource(R.string.action_install_plugin))
                }
            }
        }

        if (state.plugins.isEmpty()) {
            item {
                Text(
                    text = stringResource(R.string.no_plugins),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        } else {
            items(state.plugins, key = { it.id }) { plugin ->
                PluginRowCard(
                    plugin = plugin,
                    onClick = { selectedPluginId = plugin.id },
                    onToggle = { enabled -> onSetEnabled(plugin.id, enabled) },
                )
            }
        }
    }
}

@Composable
private fun PluginRowCard(
    plugin: FfiPluginInfo,
    onClick: () -> Unit,
    onToggle: (Boolean) -> Unit,
) {
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .testTag("plugin_card_${plugin.id}"),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(14.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = plugin.name,
                    style = MaterialTheme.typography.titleMedium,
                )
                Text(
                    text = stringResource(
                        R.string.plugin_version_tools,
                        plugin.version,
                        plugin.toolCount.toInt(),
                    ),
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    text = if (plugin.enabled) {
                        stringResource(R.string.plugin_enabled_label)
                    } else {
                        stringResource(R.string.plugin_disabled_label)
                    },
                    style = MaterialTheme.typography.labelSmall,
                )
            }
            val toggleLabel = "${plugin.name}: ${
                if (plugin.enabled) {
                    stringResource(R.string.plugin_enabled_label)
                } else {
                    stringResource(R.string.plugin_disabled_label)
                }
            }"
            Switch(
                checked = plugin.enabled,
                onCheckedChange = onToggle,
                modifier = Modifier
                    .testTag("plugin_switch_${plugin.id}")
                    .semantics { contentDescription = toggleLabel },
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PluginDetailScreen(
    detail: FfiPluginDetail,
    onBack: () -> Unit,
    onPickUpdatePackage: () -> Unit,
    onSetEnabled: (Boolean) -> Unit,
    onUninstall: () -> Unit,
    onSetToolPolicy: (tool: String, rule: FfiPolicyRule?) -> Unit,
    onSaveConfig: (configJson: String) -> Boolean,
    onSaveSecret: (key: String, value: String) -> Boolean,
    toolPolicies: List<FfiToolPolicyInfo> = emptyList(),
    onSetWriteToolsPolicy: (allowWithoutAsk: Boolean) -> Unit = {},
) {
    var editingTool by remember { mutableStateOf<FfiPluginToolInfo?>(null) }
    var showUninstallConfirm by remember { mutableStateOf(false) }
    var showBulkAllowConfirm by remember { mutableStateOf(false) }
    var showWriteOnly by remember(detail.id) { mutableStateOf(false) }
    val writeTools = remember(detail.tools) { detail.tools.filter { !it.readOnlyHint } }
    val sites = remember(detail.id, detail.configSchemaJson, detail.configJson, detail.secrets) {
        MoodleSites.from(detail.id, detail.configSchemaJson, detail.configJson, detail.secrets.map { it.key }.toSet())
    }
    val displayedTools = if (showWriteOnly) writeTools else detail.tools
    val allowedWriteCount = writeTools.count { it.globalPolicy == "allow" }
    val hasAnyWriteOverride = writeTools.any { tool ->
        tool.globalPolicy != null || toolPolicies.any {
            it.scope.startsWith("client:") &&
                it.pluginId == detail.id &&
                it.tool == tool.name &&
                it.policy == "allow_until_ask"
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp)
            .testTag("plugin_detail_${detail.id}"),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            OutlinedButton(onClick = onBack) {
                Text(stringResource(R.string.action_back))
            }
        }

        item {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(detail.name, style = MaterialTheme.typography.titleLarge)
                            Text(
                                "${detail.id} · v${detail.version}",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                        val detailToggleLabel = "${detail.name}: ${
                            if (detail.enabled) {
                                stringResource(R.string.plugin_enabled_label)
                            } else {
                                stringResource(R.string.plugin_disabled_label)
                            }
                        }"
                        Switch(
                            checked = detail.enabled,
                            onCheckedChange = onSetEnabled,
                            modifier = Modifier.semantics { contentDescription = detailToggleLabel },
                        )
                    }
                    if (detail.description.isNotBlank()) {
                        Text(detail.description, style = MaterialTheme.typography.bodyMedium)
                    }
                    Text(
                        stringResource(
                            R.string.plugin_publisher_label,
                            detail.publisherKey.ifBlank { "-" }.take(24),
                        ),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OutlinedButton(onClick = onPickUpdatePackage) {
                            Text(stringResource(R.string.action_update_plugin))
                        }
                        OutlinedButton(
                            onClick = { showUninstallConfirm = true },
                            modifier = Modifier.testTag("uninstall_plugin_button"),
                        ) {
                            Text(stringResource(R.string.action_uninstall))
                        }
                    }
                }
            }
        }

        if (sites != null) {
            item {
                MoodleSitesCard(sites, detail.secrets.filter { it.configured }.map { it.key }.toSet(), onSaveConfig, onSaveSecret)
            }
        }

        // Capabilities
        item {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        stringResource(R.string.section_capabilities),
                        style = MaterialTheme.typography.titleMedium,
                    )
                    val approvedLabel = stringResource(R.string.cap_approved)
                    val deniedLabel = stringResource(R.string.cap_denied)
                    if (detail.declaredNetworkHosts.isNotEmpty()) {
                        Text(
                            "${stringResource(R.string.install_cap_network, detail.declaredNetworkHosts.joinToString(", "))}: " +
                                if (detail.approvedNetwork) approvedLabel else deniedLabel,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    if (detail.requestsStorage) {
                        Text(
                            "${stringResource(R.string.install_cap_storage)}: " +
                                if (detail.approvedStorage) approvedLabel else deniedLabel,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    if (detail.requestsNotifications) {
                        Text(
                            "${stringResource(R.string.install_cap_notifications)}: " +
                                if (detail.approvedNotifications) approvedLabel else deniedLabel,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    if (detail.declaredNetworkHosts.isEmpty() && !detail.requestsStorage && !detail.requestsNotifications) {
                        Text(
                            stringResource(R.string.install_cap_none),
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        }

        // Tools & policies
        item {
            Text(
                stringResource(R.string.section_tools_policies),
                style = MaterialTheme.typography.titleMedium,
            )
        }
        if (writeTools.isNotEmpty()) {
            item {
                Card(
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("write_tools_bulk_card"),
                ) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            stringResource(R.string.policy_write_bulk_title),
                            style = MaterialTheme.typography.titleSmall,
                        )
                        Text(
                            stringResource(
                                R.string.policy_write_bulk_status,
                                allowedWriteCount,
                                writeTools.size,
                            ),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            OutlinedButton(
                                onClick = { showBulkAllowConfirm = true },
                                modifier = Modifier.testTag("bulk_allow_write_tools_button"),
                            ) {
                                Text(stringResource(R.string.action_allow_all_write))
                            }
                            OutlinedButton(
                                onClick = { onSetWriteToolsPolicy(false) },
                                enabled = hasAnyWriteOverride,
                                modifier = Modifier.testTag("bulk_reset_write_tools_button"),
                            ) {
                                Text(stringResource(R.string.action_reset_all_write))
                            }
                        }
                    }
                }
            }
        }
        if (writeTools.isNotEmpty() && writeTools.size < detail.tools.size) {
            item {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = !showWriteOnly,
                        onClick = { showWriteOnly = false },
                        label = { Text(stringResource(R.string.tool_filter_all, detail.tools.size)) },
                        modifier = Modifier.testTag("tool_filter_all"),
                    )
                    FilterChip(
                        selected = showWriteOnly,
                        onClick = { showWriteOnly = true },
                        label = { Text(stringResource(R.string.tool_filter_write, writeTools.size)) },
                        modifier = Modifier.testTag("tool_filter_write"),
                    )
                }
            }
        }
        items(displayedTools, key = { it.name }) { tool ->
            val currentLabel = tool.globalPolicy ?: tool.effectiveDefaultPolicy
            val extraOverrides = toolPolicies.filter {
                it.pluginId == detail.id && it.tool == tool.name && it.scope != "global"
            }
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        text = tool.title ?: tool.name,
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(tool.name, style = MaterialTheme.typography.labelSmall)
                    if (!tool.description.isNullOrBlank()) {
                        Text(tool.description!!, style = MaterialTheme.typography.bodySmall)
                    }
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
                    Text(
                        stringResource(
                            R.string.policy_current_line,
                            tool.effectiveDefaultPolicy,
                            currentLabel,
                        ),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    tool.globalUntilTs?.let { untilTs ->
                        Text(
                            stringResource(
                                R.string.policy_remaining,
                                YadoriViewModel.formatRemainingSeconds(untilTs),
                            ),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                    extraOverrides.forEach { ov ->
                        val ovText = ov.untilTs?.let { untilTs ->
                            "${ov.policy} (${YadoriViewModel.formatRemainingSeconds(untilTs)})"
                        } ?: ov.policy
                        Text(
                            stringResource(R.string.policy_extra_override_line, ov.scope, ovText),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (ov.policy == "deny" || ov.policy == "allow_until_deny") {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.primary
                            },
                        )
                    }
                    OutlinedButton(
                        onClick = { editingTool = tool },
                        modifier = Modifier.testTag("change_policy_${tool.name}"),
                    ) {
                        Text(stringResource(R.string.action_change_policy))
                    }
                }
            }
        }

        if (sites == null) {
            // Dynamic config_schema form
            item {
                ConfigSchemaCard(
                    schemaJson = detail.configSchemaJson,
                    currentConfigJson = detail.configJson,
                    onSaveConfig = onSaveConfig,
                )
            }

            // Write-only masked secrets
            item {
                SecretsCard(
                    detail = detail,
                    onSaveSecret = onSaveSecret,
                )
            }
        }
    }

    editingTool?.let { tool ->
        val initial = when (tool.globalPolicy) {
            "allow" -> PolicySelection.ALLOW
            "ask" -> PolicySelection.ASK
            "deny" -> PolicySelection.DENY
            "allow_until_ask", "allow_until_deny" -> PolicySelection.ALLOW_UNTIL
            else -> PolicySelection.DEFAULT
        }
        ToolPolicyDialog(
            pluginId = detail.id,
            toolName = tool.name,
            scopeLabel = "global",
            defaultPolicy = tool.effectiveDefaultPolicy,
            readOnlyHint = tool.readOnlyHint,
            initialRule = initial,
            onDismiss = { editingTool = null },
            onSave = { rule -> onSetToolPolicy(tool.name, rule) },
        )
    }

    if (showBulkAllowConfirm) {
        AlertDialog(
            onDismissRequest = { showBulkAllowConfirm = false },
            modifier = Modifier.testTag("bulk_allow_write_confirm_dialog"),
            title = { Text(stringResource(R.string.policy_write_bulk_confirm_title)) },
            text = {
                Text(
                    stringResource(
                        R.string.policy_write_bulk_confirm_body,
                        writeTools.joinToString(", ") { it.name },
                    ),
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showBulkAllowConfirm = false
                        onSetWriteToolsPolicy(true)
                    },
                    modifier = Modifier.testTag("bulk_allow_write_confirm_button"),
                ) {
                    Text(stringResource(R.string.action_allow_all_write))
                }
            },
            dismissButton = {
                TextButton(onClick = { showBulkAllowConfirm = false }) {
                    Text(stringResource(R.string.action_cancel))
                }
            },
        )
    }

    if (showUninstallConfirm) {
        AlertDialog(
            onDismissRequest = { showUninstallConfirm = false },
            title = { Text(stringResource(R.string.plugin_uninstall_title, detail.name)) },
            text = { Text(stringResource(R.string.plugin_uninstall_body)) },
            confirmButton = {
                Button(
                    onClick = {
                        showUninstallConfirm = false
                        onUninstall()
                    },
                ) {
                    Text(stringResource(R.string.action_uninstall))
                }
            },
            dismissButton = {
                TextButton(onClick = { showUninstallConfirm = false }) {
                    Text(stringResource(R.string.action_cancel))
                }
            },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ConfigSchemaCard(
    schemaJson: String?,
    currentConfigJson: String,
    onSaveConfig: (String) -> Boolean,
) {
    val parsedResult = remember(schemaJson, currentConfigJson) {
        ConfigSchemaParser.parse(schemaJson, currentConfigJson)
    }
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                stringResource(R.string.section_configuration),
                style = MaterialTheme.typography.titleMedium,
            )
            val model = parsedResult.getOrNull()
            val parseError = parsedResult.exceptionOrNull()
            if (parseError != null) {
                Text(
                    stringResource(R.string.config_parse_error, parseError.message ?: "error"),
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                )
            } else if (model == null || model.isEmpty) {
                Text(
                    stringResource(R.string.no_config_schema),
                    style = MaterialTheme.typography.bodySmall,
                )
            } else {
                val values = remember(schemaJson, currentConfigJson) {
                    mutableStateMapOf<String, String>().apply {
                        putAll(model.initialValues)
                    }
                }
                var validationError by remember(schemaJson, currentConfigJson) {
                    mutableStateOf<String?>(null)
                }
                var lastGroup: String? = null
                model.fields.forEach { field ->
                    if (field.groupKey != null && field.groupKey != lastGroup) {
                        lastGroup = field.groupKey
                        Spacer(modifier = Modifier.height(4.dp))
                        Text(
                            text = field.groupTitle ?: field.groupKey,
                            style = MaterialTheme.typography.titleSmall,
                        )
                    }
                    ConfigFieldInput(
                        field = field,
                        value = values[field.path].orEmpty(),
                        onValueChange = { next ->
                            values[field.path] = next
                            validationError = null
                        },
                    )
                }
                validationError?.let { msg ->
                    Text(
                        text = msg,
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Button(
                    onClick = {
                        model.validateAndSerialize(values)
                            .onSuccess { json ->
                                if (onSaveConfig(json)) {
                                    validationError = null
                                }
                            }
                            .onFailure { err ->
                                validationError = err.message
                            }
                    },
                    modifier = Modifier.testTag("save_config_button"),
                ) {
                    Text(stringResource(R.string.action_save))
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ConfigFieldInput(
    field: ConfigFieldSpec,
    value: String,
    onValueChange: (String) -> Unit,
) {
    val labelText = if (field.required) "${field.title} *" else field.title
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        when (val kind = field.kind) {
            is ConfigFieldKind.Text,
            ConfigFieldKind.Integer,
            ConfigFieldKind.Number,
            -> {
                OutlinedTextField(
                    value = value,
                    onValueChange = onValueChange,
                    label = { Text(labelText) },
                    supportingText = field.description?.let { desc -> { Text(desc) } },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            ConfigFieldKind.BooleanToggle -> {
                Text(labelText, style = MaterialTheme.typography.bodyMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = value == "true",
                        onClick = { onValueChange("true") },
                        label = { Text(stringResource(R.string.config_boolean_true)) },
                    )
                    FilterChip(
                        selected = value == "false",
                        onClick = { onValueChange("false") },
                        label = { Text(stringResource(R.string.config_boolean_false)) },
                    )
                    if (!field.required) {
                        FilterChip(
                            selected = value.isEmpty(),
                            onClick = { onValueChange("") },
                            label = { Text(stringResource(R.string.config_boolean_unset)) },
                        )
                    }
                }
            }
            is ConfigFieldKind.EnumChoice -> {
                Text(labelText, style = MaterialTheme.typography.bodyMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    kind.options.forEach { option ->
                        val optionKey = enumOptionKey(option)
                        FilterChip(
                            selected = value == optionKey,
                            onClick = { onValueChange(optionKey) },
                            label = { Text(optionKey) },
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SecretsCard(
    detail: FfiPluginDetail,
    onSaveSecret: (key: String, value: String) -> Boolean,
) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                stringResource(R.string.section_secrets),
                style = MaterialTheme.typography.titleMedium,
            )
            if (detail.secrets.isEmpty()) {
                Text(
                    stringResource(R.string.no_secrets),
                    style = MaterialTheme.typography.bodySmall,
                )
            } else {
                detail.secrets.forEach { secret ->
                    var input by remember(detail.id, secret.key) { mutableStateOf("") }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(secret.label, style = MaterialTheme.typography.titleSmall)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            AssistChip(
                                onClick = {},
                                enabled = false,
                                label = {
                                    Text(
                                        if (secret.configured) {
                                            stringResource(R.string.badge_configured)
                                        } else {
                                            stringResource(R.string.badge_not_set)
                                        },
                                    )
                                },
                            )
                            if (secret.required) {
                                AssistChip(
                                    onClick = {},
                                    enabled = false,
                                    label = { Text(stringResource(R.string.badge_required)) },
                                )
                            }
                        }
                        OutlinedTextField(
                            value = input,
                            onValueChange = { input = it },
                            label = { Text(stringResource(R.string.secret_replace_hint)) },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedButton(
                            enabled = input.isNotEmpty(),
                            onClick = {
                                if (onSaveSecret(secret.key, input)) {
                                    // Clear plaintext from Compose memory immediately after save.
                                    input = ""
                                }
                            },
                        ) {
                            Text(stringResource(R.string.secret_save_action))
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun CatalogRefreshBanner(onDismiss: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.secondaryContainer,
        ),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = stringResource(R.string.catalog_refresh_notice),
                style = MaterialTheme.typography.bodySmall,
            )
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_close))
            }
        }
    }
}
