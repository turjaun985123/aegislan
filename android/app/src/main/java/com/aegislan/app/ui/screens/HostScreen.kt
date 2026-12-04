package com.aegislan.app.ui.screens

import android.Manifest
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.aegislan.app.hosting.HostFolderChoice
import com.aegislan.app.hosting.HostFolderResolver
import com.aegislan.app.hosting.HostingManager
import com.aegislan.app.hosting.HostingState
import com.aegislan.app.ui.components.AuroraBackdrop
import com.aegislan.app.ui.components.GlassCard
import com.aegislan.app.ui.theme.PlexMonoFamily
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.MultiFormatWriter
import kotlinx.coroutines.delay

/**
 * Host a vault from this phone (v2.4.0): the same Rust server that
 * runs on a computer, inside the app. Pick a folder, start hosting,
 * and other devices pair with the PIN or QR code exactly as they
 * would with a desktop server — the hosted server serves the web UI
 * to browsers too.
 *
 * Shelf rules honoured: status is wording (never a coloured dot or
 * word), errors are a plain surface with a hairline and a clay icon,
 * and every text role comes from the theme (nothing renders black
 * in dark mode). The QR code itself sits on a white card — a code
 * is an image, and scanners need the contrast.
 */
@Composable
fun HostScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val state by HostingManager.state.collectAsStateWithLifecycle()
    val folder by HostingManager.folder.collectAsStateWithLifecycle()
    var pickError by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        HostingManager.init(context)
        HostingManager.refreshFromNative(fetchPayload = true)
    }
    // Notice a server that died on its own while this screen is open.
    LaunchedEffect(state) {
        while (true) {
            delay(4_000)
            HostingManager.refreshFromNative()
        }
    }
    // Pairing tickets live 300 s; refresh the QR on the terminal's
    // 240 s cadence while hosting.
    LaunchedEffect(state is HostingState.Hosting) {
        if (state is HostingState.Hosting) {
            while (true) {
                delay(240_000)
                HostingManager.refreshPairPayload()
            }
        }
    }

    val folderPicker = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree(),
    ) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        try {
            context.contentResolver.takePersistableUriPermission(
                uri,
                android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
        } catch (t: Throwable) {
            // Some providers hand out non-persistable grants; the pick
            // can still resolve to a path, which is what hosting uses.
        }
        val documentId = try {
            DocumentsContract.getTreeDocumentId(uri)
        } catch (t: Throwable) {
            null
        }
        val resolved = documentId?.let {
            HostFolderResolver.resolveTreeDocumentId(
                it,
                Environment.getExternalStorageDirectory().absolutePath,
            )
        }
        if (documentId != null && resolved != null) {
            pickError = null
            HostingManager.setFolder(
                context,
                HostFolderChoice(
                    displayName = HostFolderResolver.displayNameFor(documentId),
                    path = resolved,
                    isAppVault = false,
                ),
            )
        } else {
            pickError = "That location has no folder path the server can host. " +
                "The app vault folder always works."
        }
    }

    val notifPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { }
    fun startHosting() {
        pickError = null
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notifPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        HostingManager.start(context)
    }

    val hosting = state is HostingState.Hosting
    val starting = state is HostingState.Starting
    val busy = hosting || starting

    AuroraBackdrop {
        Column(
            Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onBack) {
                    Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back")
                }
                Column(Modifier.weight(1f)) {
                    Text(
                        "Host a vault",
                        style = MaterialTheme.typography.headlineSmall,
                    )
                    Text(
                        "Share a folder from this phone",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            Column(
                Modifier
                    .weight(1f)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp),
            ) {
                Spacer(Modifier.height(8.dp))

                GlassCard {
                    Text(
                        "FOLDER TO HOST",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(Modifier.height(8.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(
                            Icons.Rounded.Folder,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(20.dp),
                        )
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                folder?.displayName ?: "App vault folder",
                                style = MaterialTheme.typography.titleMedium,
                            )
                            Text(
                                folder?.path ?: "",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                fontFamily = PlexMonoFamily,
                            )
                        }
                    }
                    Spacer(Modifier.height(12.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        OutlinedButton(
                            onClick = { folderPicker.launch(null) },
                            enabled = !busy,
                            shape = RoundedCornerShape(12.dp),
                        ) {
                            Text("Change folder")
                        }
                        if (folder?.isAppVault == false) {
                            Spacer(Modifier.width(6.dp))
                            TextButton(
                                onClick = {
                                    pickError = null
                                    HostingManager.setFolder(
                                        context,
                                        HostFolderChoice.appVault(
                                            HostingManager.appVaultPath(context),
                                        ),
                                    )
                                },
                                enabled = !busy,
                            ) {
                                Text("Use app vault folder")
                            }
                        }
                    }
                }

                Spacer(Modifier.height(14.dp))

                val errorText = (state as? HostingState.Error)?.message ?: pickError
                if (errorText != null && !hosting) {
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            Modifier.padding(14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                Icons.Rounded.ErrorOutline,
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.size(19.dp),
                            )
                            Spacer(Modifier.width(10.dp))
                            Text(
                                errorText,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurface,
                            )
                        }
                    }
                    Spacer(Modifier.height(14.dp))
                }

                GlassCard {
                    when (val s = state) {
                        is HostingState.Hosting -> HostingLive(
                            state = s,
                            onStop = { HostingManager.stop(context) },
                        )
                        HostingState.Starting -> {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                CircularProgressIndicator(
                                    color = MaterialTheme.colorScheme.primary,
                                    strokeWidth = 2.5.dp,
                                    modifier = Modifier.size(22.dp),
                                )
                                Spacer(Modifier.width(12.dp))
                                Text(
                                    "Starting the server…",
                                    style = MaterialTheme.typography.bodyLarge,
                                )
                            }
                        }
                        else -> {
                            Text(
                                "This phone becomes the server. Other phones and " +
                                    "computers on the same Wi-Fi connect to it — " +
                                    "nothing leaves your network.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Spacer(Modifier.height(14.dp))
                            Button(
                                onClick = { startHosting() },
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(50.dp),
                                shape = RoundedCornerShape(14.dp),
                            ) {
                                Icon(Icons.Rounded.PlayArrow, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(8.dp))
                                Text("Start hosting")
                            }
                        }
                    }
                }

                Spacer(Modifier.height(14.dp))
                GlassCard {
                    Text("Good to know", style = MaterialTheme.typography.titleMedium)
                    Spacer(Modifier.height(10.dp))
                    HelpLine("Hosting keeps running while you use other apps — a notification shows the address, with a Stop button. Closing that notification's session is the only way it ends; swiping the app away does not stop it.")
                    HelpLine("Anyone on this Wi-Fi can open the address, but uploads and changes need the PIN, and the QR code pairs one device without typing it.")
                    HelpLine("Folder access: Android limits which folders apps may open directly. A picked folder works where Android allows it; if a pick is refused, the app vault folder always works. A computer plugged in by USB can find it under Android/data, in this app's Vault folder.")
                    HelpLine("Traffic is HTTP on your local network. Host only on Wi-Fi you trust.")
                }
                Spacer(Modifier.height(28.dp))
            }
        }
    }
}

@Composable
private fun androidx.compose.foundation.layout.ColumnScope.HostingLive(
    state: HostingState.Hosting,
    onStop: () -> Unit,
) {
    Text(
        "HOSTING NOW",
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(10.dp))
    Text(
        "Address",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    SelectionContainer {
        Text(
            state.address,
            style = MaterialTheme.typography.titleMedium,
            fontFamily = PlexMonoFamily,
            color = MaterialTheme.colorScheme.onSurface,
        )
    }
    Spacer(Modifier.height(14.dp))
    Text(
        "Pairing PIN",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Text(
        prettyPin(state.pin),
        style = MaterialTheme.typography.headlineMedium,
        fontFamily = PlexMonoFamily,
        fontWeight = FontWeight.SemiBold,
        color = MaterialTheme.colorScheme.onSurface,
    )

    val payload = state.pairPayload
    if (payload != null) {
        Spacer(Modifier.height(16.dp))
        val qrBitmap = rememberQrBitmap(payload)
        if (qrBitmap != null) {
            Surface(
                shape = RoundedCornerShape(16.dp),
                color = Color.White,
                modifier = Modifier.align(Alignment.CenterHorizontally),
            ) {
                Image(
                    bitmap = qrBitmap,
                    contentDescription = "Pairing QR code",
                    modifier = Modifier
                        .padding(14.dp)
                        .size(216.dp),
                )
            }
            Spacer(Modifier.height(10.dp))
            Text(
                "Scan with another phone's AegisLAN to pair instantly. " +
                    "The code refreshes itself every few minutes.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }

    Spacer(Modifier.height(16.dp))
    OutlinedButton(
        onClick = onStop,
        modifier = Modifier
            .fillMaxWidth()
            .height(50.dp),
        shape = RoundedCornerShape(14.dp),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.error.copy(alpha = 0.45f)),
        colors = androidx.compose.material3.ButtonDefaults.outlinedButtonColors(
            contentColor = MaterialTheme.colorScheme.error,
        ),
    ) {
        Icon(Icons.Rounded.Stop, contentDescription = null, modifier = Modifier.size(17.dp))
        Spacer(Modifier.width(8.dp))
        Text("Stop hosting")
    }
}

@Composable
private fun HelpLine(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(8.dp))
}

/** Desktop-style PIN grouping: a 6-digit PIN reads as two blocks of three. */
private fun prettyPin(pin: String): String =
    if (pin.length == 6 && pin.all { it.isDigit() }) {
        "${pin.substring(0, 3)} ${pin.substring(3)}"
    } else {
        pin
    }

/**
 * Render a pairing payload as a QR bitmap (ZXing, already a dependency
 * for the scanner). Black modules on white — a code is an image, and
 * scanners need the contrast in both themes.
 */
@Composable
private fun rememberQrBitmap(payload: String): androidx.compose.ui.graphics.ImageBitmap? {
    var bitmap by remember(payload) { mutableStateOf<android.graphics.Bitmap?>(null) }
    LaunchedEffect(payload) {
        bitmap = try {
            val size = 512
            val matrix = MultiFormatWriter().encode(
                payload,
                BarcodeFormat.QR_CODE,
                size,
                size,
                mapOf(EncodeHintType.MARGIN to 1),
            )
            val bmp = android.graphics.Bitmap.createBitmap(
                size,
                size,
                android.graphics.Bitmap.Config.ARGB_8888,
            )
            for (x in 0 until size) {
                for (y in 0 until size) {
                    bmp.setPixel(
                        x,
                        y,
                        if (matrix[x, y]) android.graphics.Color.BLACK else android.graphics.Color.WHITE,
                    )
                }
            }
            bmp
        } catch (t: Throwable) {
            null
        }
    }
    return bitmap?.asImageBitmap()
}
