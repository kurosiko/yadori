package io.github.kurosiko.yadori

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import io.github.kurosiko.yadori.ui.ConnectionsScreen
import io.github.kurosiko.yadori.ui.InstallPreviewDialog
import io.github.kurosiko.yadori.ui.ToolPolicyDialog
import io.github.kurosiko.yadori.ui.YadoriUiState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import uniffi.yadori_ffi.FfiGrantInfo
import uniffi.yadori_ffi.FfiInstallPreview
import uniffi.yadori_ffi.FfiPermissionDecisions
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
}
