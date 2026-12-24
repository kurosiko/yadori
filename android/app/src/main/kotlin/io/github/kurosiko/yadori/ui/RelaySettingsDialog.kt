package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.BuildConfig
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.data.AppPreferences

@Composable
fun RelaySettingsDialog(
    initialRelayUrl: String,
    defaultRelayUrl: String = BuildConfig.DEFAULT_RELAY_URL,
    onDismiss: () -> Unit,
    onSave: (normalizedUrl: String) -> Unit,
) {
    var relayUrl by remember(initialRelayUrl) { mutableStateOf(initialRelayUrl) }
    val isValid = AppPreferences.isValidRelayUrl(relayUrl)

    AlertDialog(
        onDismissRequest = onDismiss,
        modifier = Modifier.testTag("relay_settings_dialog"),
        title = { Text(stringResource(R.string.relay_settings_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = relayUrl,
                    onValueChange = { relayUrl = it },
                    label = { Text(stringResource(R.string.relay_url_label)) },
                    isError = !isValid,
                    singleLine = true,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("relay_url_input"),
                )
                if (!isValid) {
                    Text(
                        text = stringResource(R.string.relay_url_invalid),
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.testTag("relay_url_error"),
                    )
                }
                Text(
                    text = stringResource(R.string.relay_url_default_hint, defaultRelayUrl),
                    style = MaterialTheme.typography.bodySmall,
                )
                TextButton(
                    onClick = { relayUrl = defaultRelayUrl },
                    modifier = Modifier.testTag("relay_reset_default_button"),
                ) {
                    Text(stringResource(R.string.action_reset_default))
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    onSave(AppPreferences.normalizeRelayUrl(relayUrl))
                    onDismiss()
                },
                enabled = isValid,
                modifier = Modifier.testTag("relay_settings_save_button"),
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
