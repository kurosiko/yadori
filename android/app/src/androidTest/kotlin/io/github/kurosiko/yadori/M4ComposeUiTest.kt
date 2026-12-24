package io.github.kurosiko.yadori

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import io.github.kurosiko.yadori.ui.ConnectionsScreen
import io.github.kurosiko.yadori.ui.InstallPreviewDialog
import io.github.kurosiko.yadori.ui.PendingApprovalCard
import io.github.kurosiko.yadori.ui.PluginDetailScreen
import io.github.kurosiko.yadori.ui.RelaySettingsDialog
import io.github.kurosiko.yadori.ui.ToolPolicyDialog
import io.github.kurosiko.yadori.ui.YadoriUiState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import uniffi.yadori_ffi.FfiApprovalRequest
import uniffi.yadori_ffi.FfiGrantInfo
import uniffi.yadori_ffi.FfiInstallPreview
import uniffi.yadori_ffi.FfiPermissionDecisions
import uniffi.yadori_ffi.FfiPluginDetail
import uniffi.yadori_ffi.FfiPluginToolInfo
import uniffi.yadori_ffi.FfiPolicyRule
import uniffi.yadori_ffi.FfiTofuStatus
import uniffi.yadori_ffi.FfiToolPreview

class M4ComposeUiTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    @Test
    fun installPreviewBlocksPublisherChangeUntilConfirmed() {
        var confirmedDecisions: FfiPermissionDecisions? = null
        val preview = FfiInstallPreview(
            previewId = "p1",
            pluginId = "echo_http",
            name = "Echo HTTP",
            version = "0.2.0",
            description = "Sample",
            publisherKey = "new_key",
            publisherFingerprint = "fp:new",
            tofuStatus = FfiTofuStatus.PublisherChanged("old_key", "new_key"),
            requiredNetworkHosts = listOf("api.example.com"),
            requestsStorage = false,
            requestsNotifications = false,
            secrets = emptyList(),
            tools = listOf(FfiToolPreview("fetch", true, false, true, true)),
            warnings = listOf("key changed"),
        )
        composeTestRule.setContent {
            MaterialTheme {
                InstallPreviewDialog(
                    preview = preview,
                    onDismiss = {},
                    onConfirm = { decisions, _ -> confirmedDecisions = decisions },
                )
            }
        }
        composeTestRule.onNodeWithTag("install_confirm_button").assertIsNotEnabled()
        composeTestRule.onNodeWithTag("confirm_key_change_checkbox").performClick()
        composeTestRule.onNodeWithTag("install_confirm_button").assertIsEnabled()
        composeTestRule.onNodeWithTag("install_confirm_button").performClick()
        assertEquals(true, confirmedDecisions?.network)
    }

    @Test
    fun toolPolicyDialogReturnsSelectedDenyRule() {
        var savedRule: FfiPolicyRule? = null
        var saveCalled = false
        composeTestRule.setContent {
            MaterialTheme {
                ToolPolicyDialog(
                    pluginId = "echo_http",
                    toolName = "fetch",
                    scopeLabel = "global",
                    defaultPolicy = "allow",
                    readOnlyHint = true,
                    onDismiss = {},
                    onSave = { rule ->
                        saveCalled = true
                        savedRule = rule
                    },
                )
            }
        }
        composeTestRule.onNodeWithTag("policy_option_deny").performClick()
        composeTestRule.onNodeWithTag("policy_save_button").performClick()
        assertTrue(saveCalled)
        assertEquals(FfiPolicyRule.Deny, savedRule)
    }

    @Test
    fun connectionsScreenTriggersGrantRevocation() {
        var revokedId: String? = null
        val state = YadoriUiState(
            grants = listOf(
                FfiGrantInfo("g1", "client-a", "Client A", "default", listOf("tools:read"), 1L, 999L, null),
            ),
        )
        composeTestRule.setContent {
            MaterialTheme {
                ConnectionsScreen(
                    state = state,
                    onCreateProfile = { _, _ -> },
                    onUpdateProfile = { _, _, _, _ -> },
                    onDeleteProfile = {},
                    onResendCatalog = {},
                    onSetProfileToolPolicy = { _, _, _, _ -> },
                    onCopyUrl = {},
                    onShareUrl = {},
                    onRevokeGrant = { revokedId = it },
                    onResolveConsent = { _, _ -> },
                    onDismissCatalogNotice = {},
                )
            }
        }
        composeTestRule.onNodeWithTag("revoke_grant_g1").performClick()
        assertEquals("g1", revokedId)
    }

    @Test
    fun pluginDetailBulkAllowWriteToolsRequiresConfirmationAndFiltersWriteTools() {
        val bulkCalls = mutableListOf<Boolean>()
        val detail = FfiPluginDetail(
            id = "modile",
            version = "0.2.0",
            name = "Modile",
            description = "Moodle",
            enabled = true,
            publisherKey = "pub_m",
            wasmSha256 = "sha_m",
            configSchemaJson = null,
            configJson = "{}",
            declaredNetworkHosts = listOf("moodle.example.edu"),
            approvedNetwork = true,
            requestsStorage = false,
            approvedStorage = false,
            requestsNotifications = false,
            approvedNotifications = false,
            secrets = emptyList(),
            tools = listOf(
                FfiPluginToolInfo("list_courses", "List courses", null, true, false, true, true, "allow", "allow", null, null),
                FfiPluginToolInfo("save_assignment_draft", "Save draft", null, false, false, false, true, "ask", "ask", null, null),
                FfiPluginToolInfo("submit_assignment", "Submit", null, false, true, false, true, "ask", "ask", null, null),
            ),
        )
        composeTestRule.setContent {
            MaterialTheme {
                PluginDetailScreen(
                    detail = detail,
                    onBack = {},
                    onPickUpdatePackage = {},
                    onSetEnabled = {},
                    onUninstall = {},
                    onSetToolPolicy = { _, _ -> },
                    onSaveConfig = { true },
                    onSaveSecret = { _, _ -> true },
                    onSetWriteToolsPolicy = { allow -> bulkCalls.add(allow) },
                )
            }
        }
        composeTestRule.onNodeWithTag("plugin_detail_modile")
            .performScrollToNode(hasTestTag("tool_filter_write"))
        composeTestRule.onNodeWithTag("tool_filter_write").performClick()
        composeTestRule.onNodeWithTag("change_policy_list_courses").assertDoesNotExist()
        composeTestRule.onNodeWithTag("plugin_detail_modile")
            .performScrollToNode(hasTestTag("bulk_allow_write_tools_button"))
        composeTestRule.onNodeWithTag("bulk_allow_write_tools_button").performClick()
        assertEquals(emptyList<Boolean>(), bulkCalls)
        composeTestRule.onNodeWithTag("bulk_allow_write_confirm_dialog").assertExists()
        composeTestRule.onNodeWithTag("bulk_allow_write_confirm_button").performClick()
        assertEquals(listOf(true), bulkCalls)
    }

    @Test
    fun pendingApprovalCardTriggersApproveAlways() {
        var alwaysApproved = false
        val req = FfiApprovalRequest(
            id = "apr-9",
            requestId = "req-9",
            clientId = "client-a",
            profileId = "default",
            pluginId = "modile",
            tool = "submit_assignment",
            reason = "WriteRequiresAsk",
            timeoutSecs = 45u,
        )
        composeTestRule.setContent {
            MaterialTheme {
                PendingApprovalCard(
                    req = req,
                    onResolve = {},
                    onApproveAlways = { alwaysApproved = true },
                )
            }
        }
        composeTestRule.onNodeWithTag("approval_allow_always_apr-9").performClick()
        assertTrue(alwaysApproved)
    }

    @Test
    fun relaySettingsDialogValidatesResetsAndSavesNormalizedUrl() {
        var saved: String? = null
        composeTestRule.setContent {
            MaterialTheme {
                RelaySettingsDialog(
                    initialRelayUrl = "https://staging.example.com",
                    defaultRelayUrl = "https://yadori.kurosiko.com",
                    onDismiss = {},
                    onSave = { saved = it },
                )
            }
        }
        composeTestRule.onNodeWithTag("relay_url_input").performTextClearance()
        composeTestRule.onNodeWithTag("relay_url_input").performTextInput("http://example.com")
        composeTestRule.onNodeWithTag("relay_settings_save_button").assertIsNotEnabled()
        composeTestRule.onNodeWithTag("relay_url_error").assertExists()

        composeTestRule.onNodeWithTag("relay_reset_default_button").performClick()
        composeTestRule.onNodeWithTag("relay_settings_save_button").assertIsEnabled()
        composeTestRule.onNodeWithTag("relay_settings_save_button").performClick()
        assertEquals("https://yadori.kurosiko.com", saved)
    }
}
