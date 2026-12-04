package com.aegislan.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.aegislan.app.data.ScanResult
import com.aegislan.app.ui.components.AuroraBackdrop
import com.aegislan.app.ui.components.BrandMark
import com.aegislan.app.ui.screens.ConnectScreen
import com.aegislan.app.ui.screens.HostScreen
import com.aegislan.app.ui.screens.ScannerScreen
import com.aegislan.app.ui.screens.VaultScreen
import com.aegislan.app.ui.theme.AegisLanTheme

/**
 * One-shot "open the Vault at this tab" requests, set from notification
 * PendingIntents (transfer notifications, v2.2.3). VaultScreen consumes
 * and clears. Tabs: 0 Vault, 1 Downloads, 2 Activity, 3 Settings.
 */
object OpenTabRequest {
    const val EXTRA_TAB = "com.aegislan.app.OPEN_TAB"

    val requested = kotlinx.coroutines.flow.MutableStateFlow<Int?>(null)

    fun request(tab: Int) {
        requested.value = tab
    }

    fun consume(): Int? {
        val tab = requested.value
        requested.value = null
        return tab
    }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        intent?.getIntExtra(OpenTabRequest.EXTRA_TAB, -1)?.takeIf { it >= 0 }
            ?.let { OpenTabRequest.request(it) }
        setContent {
            AegisApp()
        }
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        intent.getIntExtra(OpenTabRequest.EXTRA_TAB, -1).takeIf { it >= 0 }
            ?.let { OpenTabRequest.request(it) }
    }
}

@Composable
private fun AegisApp(viewModel: AegisViewModel = viewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    var scanning by rememberSaveable { mutableStateOf(false) }
    var scanned by remember { mutableStateOf<ScanResult?>(null) }
    // Hosting (v2.4.0) is an independent destination: reachable from
    // the Connect screen and from Settings whether or not this phone
    // is itself connected to a server.
    var showHost by rememberSaveable { mutableStateOf(false) }

    // Theme override plumbing (W7): the user's ThemeMode wins over the
    // system setting; SYSTEM defers to isSystemInDarkTheme().
    AegisLanTheme(
        darkTheme = when (state.themeMode) {
            ThemeMode.SYSTEM -> isSystemInDarkTheme()
            ThemeMode.LIGHT -> false
            ThemeMode.DARK -> true
        },
    ) {
        if (showHost) {
            HostScreen(onBack = { showHost = false })
        } else if (scanning) {
            ScannerScreen(
                onResult = { result ->
                    scanning = false
                    scanned = result
                },
                onClose = { scanning = false },
            )
        } else {
            when (state.phase) {
                Phase.Connected -> VaultScreen(
                    state = state,
                    viewModel = viewModel,
                    onOpenHost = { showHost = true },
                )
                Phase.Restoring -> {
                    if (state.serverUrl.isBlank()) {
                        SplashScreen()
                    } else {
                        ConnectScreen(
                            state = state,
                            viewModel = viewModel,
                            onScan = { scanning = true },
                            scanned = scanned,
                            onScannedConsumed = { scanned = null },
                            onHost = { showHost = true },
                        )
                    }
                }
                Phase.Disconnected -> ConnectScreen(
                    state = state,
                    viewModel = viewModel,
                    onScan = { scanning = true },
                    scanned = scanned,
                    onScannedConsumed = { scanned = null },
                    onHost = { showHost = true },
                )
            }
        }
    }
}

@Composable
private fun SplashScreen() {
    AuroraBackdrop {
        Column(
            Modifier
                .fillMaxSize()
                .padding(32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            BrandMark(84.dp)
            Spacer(Modifier.height(22.dp))
            Text(
                "AegisLAN",
                style = MaterialTheme.typography.displaySmall,
                fontWeight = FontWeight.Bold,
                color = MaterialTheme.colorScheme.onBackground,
            )
            Spacer(Modifier.height(8.dp))
            Text(
                "Private vault for your local network",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(30.dp))
            CircularProgressIndicator(
                color = MaterialTheme.colorScheme.primary,
                strokeWidth = 2.5.dp,
                modifier = Modifier.size(26.dp),
            )
            Spacer(Modifier.height(14.dp))
            Text(
                "Restoring secure session",
                fontSize = 11.sp,
                letterSpacing = 1.2.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(28.dp))
            Box(
                Modifier
                    .fillMaxWidth(0.5f)
                    .height(1.dp)
                    .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.25f)),
            )
        }
    }
}
