package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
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

enum class PolicySelection {
    DEFAULT,
    ALLOW,
    ASK,
    DENY,
    ALLOW_UNTIL,
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ToolPolicyDialog(
    pluginId: String,
    toolName: String,
    scopeLabel: String,
    defaultPolicy: String,
    readOnlyHint: Boolean,
    initialRule: PolicySelection = PolicySelection.DEFAULT,
    onDismiss: () -> Unit,
    onSave: (rule: FfiPolicyRule?) -> Unit,
) {
    var selected by remember { mutableStateOf(initialRule) }
    var durationSecs by remember { mutableLongStateOf(3600L) }
    var fallbackDeny by remember { mutableStateOf(false) }

    val durations = listOf(
        900L to R.string.policy_duration_15m,
        3600L to R.string.policy_duration_1h,
        21600L to R.string.policy_duration_6h,
        86400L to R.string.policy_duration_24h,
    )

    AlertDialog(
        onDismissRequest = onDismiss,
        modifier = Modifier.testTag("tool_policy_dialog"),
        title = { Text(stringResource(R.string.policy_dialog_title, pluginId, toolName)) },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 420.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    stringResource(R.string.policy_scope_label, scopeLabel),
                    style = MaterialTheme.typography.bodySmall,
                )
                if (!readOnlyHint) {
                    Text(
                        stringResource(R.string.policy_write_caution),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }

                PolicyRadioRow(
                    label = stringResource(R.string.policy_default_label, defaultPolicy),
                    selected = selected == PolicySelection.DEFAULT,
                    tag = "policy_option_default",
                    onClick = { selected = PolicySelection.DEFAULT },
                )
                PolicyRadioRow(
                    label = stringResource(R.string.action_allow),
                    selected = selected == PolicySelection.ALLOW,
                    tag = "policy_option_allow",
                    onClick = { selected = PolicySelection.ALLOW },
                )
                PolicyRadioRow(
                    label = stringResource(R.string.action_ask),
                    selected = selected == PolicySelection.ASK,
                    tag = "policy_option_ask",
                    onClick = { selected = PolicySelection.ASK },
                )
                PolicyRadioRow(
                    label = stringResource(R.string.action_deny),
                    selected = selected == PolicySelection.DENY,
                    tag = "policy_option_deny",
                    onClick = { selected = PolicySelection.DENY },
                )
                PolicyRadioRow(
                    label = stringResource(R.string.policy_allow_until_label),
                    selected = selected == PolicySelection.ALLOW_UNTIL,
                    tag = "policy_option_allow_until",
                    onClick = { selected = PolicySelection.ALLOW_UNTIL },
                )

                if (selected == PolicySelection.ALLOW_UNTIL) {
                    Text(
                        stringResource(R.string.policy_duration_label),
                        style = MaterialTheme.typography.labelLarge,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        durations.forEach { (secs, labelRes) ->
                            FilterChip(
                                selected = durationSecs == secs,
                                onClick = { durationSecs = secs },
                                label = { Text(stringResource(labelRes)) },
                            )
                        }
                    }
                    Text(
                        stringResource(R.string.policy_fallback_label),
                        style = MaterialTheme.typography.labelLarge,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FilterChip(
                            selected = !fallbackDeny,
                            onClick = { fallbackDeny = false },
                            label = { Text(stringResource(R.string.action_ask)) },
                        )
                        FilterChip(
                            selected = fallbackDeny,
                            onClick = { fallbackDeny = true },
                            label = { Text(stringResource(R.string.action_deny)) },
                        )
                    }
                }
            }
        },
        confirmButton = {
            Button(
                modifier = Modifier.testTag("policy_save_button"),
                onClick = {
                    val now = System.currentTimeMillis() / 1000L
                    val rule = when (selected) {
                        PolicySelection.DEFAULT -> null
                        PolicySelection.ALLOW -> FfiPolicyRule.Allow
                        PolicySelection.ASK -> FfiPolicyRule.Ask
                        PolicySelection.DENY -> FfiPolicyRule.Deny
                        PolicySelection.ALLOW_UNTIL -> FfiPolicyRule.AllowUntil(
                            expiresAt = now + durationSecs,
                            fallbackDeny = fallbackDeny,
                        )
                    }
                    onSave(rule)
                    onDismiss()
                },
            ) {
                Text(stringResource(R.string.action_save))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.action_cancel))
            }
        },
    )
}

@Composable
private fun PolicyRadioRow(
    label: String,
    selected: Boolean,
    tag: String,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = onClick)
        Text(text = label, style = MaterialTheme.typography.bodyMedium)
    }
}
