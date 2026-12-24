package io.github.kurosiko.yadori

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import io.github.kurosiko.yadori.ui.MainScreen
import io.github.kurosiko.yadori.ui.YadoriViewModel

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val container = (application as YadoriApp).container
        val viewModel = YadoriViewModel(
            client = container.coreClient,
            bridge = container.platformBridge,
            quotaTracker = container.quotaTracker,
            debugLog = container.debugLogBuffer,
        )
        setContent {
            MaterialTheme {
                MainScreen(container = container, viewModel = viewModel)
            }
        }
    }
}
