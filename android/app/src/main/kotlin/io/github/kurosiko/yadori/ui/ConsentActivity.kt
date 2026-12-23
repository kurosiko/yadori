package io.github.kurosiko.yadori.ui

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.kurosiko.yadori.R
import io.github.kurosiko.yadori.YadoriApp

/**
 * OAuth consent confirmation screen launched from notification.
 * Security invariant: never shown over the lock screen (`setShowWhenLocked(false)`).
 */
class ConsentActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setShowWhenLocked(false)
        setTurnScreenOn(false)

        val container = (application as YadoriApp).container
        val requestedId = intent.getStringExtra(EXTRA_CONSENT_ID)

        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    val consents by container.platformBridge.pendingConsents.collectAsState()
                    val target = consents.firstOrNull { it.id == requestedId } ?: consents.firstOrNull()

                    Column(
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(24.dp),
                        verticalArrangement = Arrangement.Center,
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Text(
                            text = stringResource(R.string.consent_title),
                            style = MaterialTheme.typography.headlineSmall,
                        )
                        Spacer(modifier = Modifier.height(16.dp))

                        if (target == null) {
                            Text(text = stringResource(R.string.consent_none))
                            Spacer(modifier = Modifier.height(16.dp))
                            OutlinedButton(onClick = { finish() }) {
                                Text(stringResource(R.string.action_close))
                            }
                        } else {
                            Text(
                                text = stringResource(R.string.consent_code_hint),
                                style = MaterialTheme.typography.bodyMedium,
                            )
                            Spacer(modifier = Modifier.height(8.dp))
                            Card(
                                colors = CardDefaults.cardColors(
                                    containerColor = MaterialTheme.colorScheme.primaryContainer,
                                ),
                            ) {
                                Text(
                                    text = target.matchCode,
                                    fontSize = 44.sp,
                                    fontWeight = FontWeight.Bold,
                                    modifier = Modifier.padding(horizontal = 32.dp, vertical = 12.dp),
                                )
                            }
                            Spacer(modifier = Modifier.height(16.dp))
                            Column(
                                modifier = Modifier.fillMaxWidth(),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(
                                    stringResource(
                                        R.string.consent_client,
                                        target.clientName ?: target.clientId,
                                    ),
                                )
                                Text(stringResource(R.string.consent_redirect, target.redirectHost))
                                Text(stringResource(R.string.consent_profile, target.profileSlug))
                                Text(stringResource(R.string.consent_scopes, target.scopes.joinToString(" ")))
                            }
                            Spacer(modifier = Modifier.height(24.dp))
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                OutlinedButton(
                                    modifier = Modifier.weight(1f),
                                    onClick = {
                                        container.coreClient.resolveConsent(target.id, false)
                                        container.platformBridge.clearPendingConsent(target.id)
                                        finish()
                                    },
                                ) {
                                    Text(stringResource(R.string.action_deny))
                                }
                                Button(
                                    modifier = Modifier.weight(1f),
                                    onClick = {
                                        container.coreClient.resolveConsent(target.id, true)
                                        container.platformBridge.clearPendingConsent(target.id)
                                        finish()
                                    },
                                ) {
                                    Text(stringResource(R.string.action_approve))
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    companion object {
        const val EXTRA_CONSENT_ID = "consent_id"
    }
}
