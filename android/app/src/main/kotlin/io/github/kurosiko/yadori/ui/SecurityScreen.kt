package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.github.kurosiko.yadori.R
import uniffi.yadori_ffi.FfiApprovalDecision
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiPolicyScope

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SecurityScreen(
    state: YadoriUiState,
    onResolveApproval: (approvalId: String, decision: FfiApprovalDecision) -> Unit,
    onResetToolPolicy: (scope: FfiPolicyScope, pluginId: String, tool: String) -> Unit,
    onApproveAlways: ((FfiApprovalRequest) -> Unit)? = null,
) {
    val nowTs = System.currentTimeMillis() / 1000L
    val allowUntilRules = state.toolPolicies.filter { it.untilTs != null }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Text(
                text = stringResource(R.string.tab_security),
                style = MaterialTheme.typography.titleLarge,
            )
        }

        item {
            Card(
                colors = CardDefaults.cardColors(
                    containerColor = MaterialTheme.colorScheme.surfaceVariant,
                ),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        stringResource(R.string.policy_summary_title),
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(
                        stringResource(R.string.policy_summary_body),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }

        if (state.pendingApprovals.isNotEmpty()) {
            item {
                Text(
                    stringResource(R.string.section_pending_approvals),
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            items(state.pendingApprovals, key = { it.id }) { req ->
                PendingApprovalCard(
                    req = req,
                    onResolve = { decision -> onResolveApproval(req.id, decision) },
                    onApproveAlways = onApproveAlways?.let { cb -> { cb(req) } },
                )
            }
        }

        item {
            Text(
                stringResource(R.string.section_allow_until),
                style = MaterialTheme.typography.titleMedium,
            )
        }
        if (allowUntilRules.isEmpty()) {
            item {
                Text(
                    stringResource(R.string.no_allow_until),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        } else {
            items(allowUntilRules, key = { "${it.scope}:${it.pluginId}:${it.tool}" }) { rule ->
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            "${rule.pluginId}.${rule.tool}",
                            style = MaterialTheme.typography.titleSmall,
                        )
                        Text(
                            "${rule.scope} · ${rule.policy}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        rule.untilTs?.let { untilTs ->
                            Text(
                                stringResource(
                                    R.string.policy_remaining,
                                    YadoriViewModel.formatRemainingSeconds(untilTs, nowTs),
                                ),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary,
                            )
                        }
                        OutlinedButton(
                            onClick = {
                                onResetToolPolicy(parsePolicyScope(rule.scope), rule.pluginId, rule.tool)
                            },
                        ) {
                            Text(stringResource(R.string.action_reset))
                        }
                    }
                }
            }
        }

        item {
            Text(
                stringResource(R.string.section_capability_matrix),
                style = MaterialTheme.typography.titleMedium,
            )
        }
        if (state.pluginDetails.isEmpty()) {
            item {
                Text(
                    stringResource(R.string.no_plugins),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        } else {
            items(state.pluginDetails.values.sortedBy { it.id }, key = { it.id }) { detail ->
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text(
                            "${detail.name} (${detail.id})",
                            style = MaterialTheme.typography.titleSmall,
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
        }

        item {
            Text(
                stringResource(R.string.section_policy_overrides),
                style = MaterialTheme.typography.titleMedium,
            )
        }
        if (state.toolPolicies.isEmpty()) {
            item {
                Text(
                    stringResource(R.string.no_policy_overrides),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        } else {
            items(state.toolPolicies, key = { "ov:${it.scope}:${it.pluginId}:${it.tool}" }) { rule ->
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            "${rule.pluginId}.${rule.tool} -> ${rule.policy}",
                            style = MaterialTheme.typography.titleSmall,
                        )
                        Text(
                            stringResource(R.string.policy_scope_label, rule.scope),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(
                                onClick = {
                                    onResetToolPolicy(parsePolicyScope(rule.scope), rule.pluginId, rule.tool)
                                },
                            ) {
                                Text(stringResource(R.string.action_reset))
                            }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PendingApprovalCard(
    req: FfiApprovalRequest,
    onResolve: (FfiApprovalDecision) -> Unit,
    onApproveAlways: (() -> Unit)? = null,
) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.tertiaryContainer,
        ),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = stringResource(R.string.approval_card_title, req.pluginId, req.tool),
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                text = stringResource(
                    R.string.approval_card_body,
                    req.clientId,
                    req.profileId,
                    req.timeoutSecs.toInt(),
                ),
                style = MaterialTheme.typography.bodySmall,
            )
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Button(onClick = { onResolve(FfiApprovalDecision.ALLOW_ONCE) }) {
                    Text(stringResource(R.string.action_allow_once))
                }
                OutlinedButton(onClick = { onResolve(FfiApprovalDecision.ALLOW_FOR_HOUR) }) {
                    Text(stringResource(R.string.action_allow_hour))
                }
                if (onApproveAlways != null) {
                    OutlinedButton(
                        onClick = onApproveAlways,
                        modifier = Modifier.testTag("approval_allow_always_${req.id}"),
                    ) {
                        Text(stringResource(R.string.action_allow_always_client))
                    }
                }
                OutlinedButton(onClick = { onResolve(FfiApprovalDecision.DENY) }) {
                    Text(stringResource(R.string.action_deny))
                }
            }
        }
    }
}

private fun parsePolicyScope(scope: String): FfiPolicyScope = when {
    scope == "global" -> FfiPolicyScope.Global
    scope.startsWith("profile:") -> FfiPolicyScope.Profile(scope.removePrefix("profile:"))
    scope.startsWith("client:") -> FfiPolicyScope.Client(scope.removePrefix("client:"))
    else -> FfiPolicyScope.Global
}
