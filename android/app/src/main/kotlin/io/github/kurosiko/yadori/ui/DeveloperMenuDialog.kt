package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R

/**
 * Debug-only developer menu (§7.11).
 */
@Composable
fun DeveloperMenuDialog(
    initialRelayUrl: String,
    initialUsePulley: Boolean,
    initialRecordFrames: Boolean,
    onDismiss: () -> Unit,
    onSave: (relayUrl: String, usePulley: Boolean, recordFrames: Boolean) -> Unit,
    onSimulateWake: () -> Unit,
    onDisconnect: () -> Unit,
    onDumpStatus: () -> Unit,
) {
    var relayUrl by remember { mutableStateOf(initialRelayUrl) }
    var usePulley by remember { mutableStateOf(initialUsePulley) }
    var recordFrames by remember { mutableStateOf(initialRecordFrames) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.dev_menu_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = relayUrl,
                    onValueChange = { relayUrl = it },
                    label = { Text(stringResource(R.string.dev_relay_url_label)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val pulleyLabel = stringResource(R.string.dev_pulley_label)
                    Text(pulleyLabel, modifier = Modifier.weight(1f))
                    Switch(
                        checked = usePulley,
                        onCheckedChange = { usePulley = it },
                        modifier = Modifier.semantics { contentDescription = pulleyLabel },
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val recordFramesLabel = stringResource(R.string.dev_record_frames_label)
                    Text(recordFramesLabel, modifier = Modifier.weight(1f))
                    Switch(
                        checked = recordFrames,
                        onCheckedChange = { recordFrames = it },
                        modifier = Modifier.semantics { contentDescription = recordFramesLabel },
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = onSimulateWake) {
                        Text(stringResource(R.string.action_simulate_wake))
                    }
                    OutlinedButton(onClick = onDisconnect) {
                        Text(stringResource(R.string.action_disconnect))
                    }
                }
                OutlinedButton(onClick = onDumpStatus) {
                    Text(stringResource(R.string.action_dump_status))
                }
            }
        },
        confirmButton = {
            Button(onClick = {
                onSave(relayUrl, usePulley, recordFrames)
                onDismiss()
            }) {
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
