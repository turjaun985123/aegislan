package com.aegislan.app.ui.screens

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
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
import androidx.compose.material.icons.rounded.Info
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
import androidx.compose.runtime.DisposableEffect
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
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.aegislan.app.hosting.HostFolderChoice
import com.aegislan.app.hosting.HostFolderResolver
import com.aegislan.app.hosting.HostingAccessAction
import com.aegislan.app.hosting.HostingAccessFlow
import com.aegislan.app.hosting.HostingAccessReturn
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
 *
 * v2.4.1 adds the all-files-access gate: on Android 11+ a picked
 * shared folder can only be served after the user grants all-files
 * access in system settings. The ask happens here, in context, at
 * most once per visit ([HostingAccessFlow] holds the rules);
 * declining falls back to the app vault folder, and a persistent
 * "Hosting storage access" row offers the grant later.
 */
@Composable
fun HostScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val state by HostingManager.state.collectAsStateWithLifecycle()
    val folder by HostingManager.folder.collectAsStateWithLifecycle()
    var pickError by remember { mutableStateOf<String?>(null) }

    // All-files-access gate (v2.4.1): HostingAccessFlow holds the
    // rules; this screen holds the per-visit state. "Per visit" is
    // literal — leaving and re-entering the screen resets the ask.
    var accessGranted by remember { mutableStateOf(hasAllFilesAccess()) }
    var accessAsked by remember { mutableStateOf(false) }
    var showAccessCard by remember { mutableStateOf(false) }
    var pendingStart by remember { mutableStateOf(false) }
    var accessAskInFlight by remember { mutableStateOf(false) }
    var accessNote by remember { mutableStateOf<String?>(null) }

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
    // Keep the displayed grant state honest when returning to this
    // screen (e.g. access granted from the Settings tab's hosting
    // card, or revoked in system settings while away).
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                accessGranted = hasAllFilesAccess()
                if (accessGranted) {
                    showAccessCard = false
                    pendingStart = false
                    accessAskInFlight = false
                }
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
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
            accessNote = null
            HostingManager.setFolder(
                context,
                HostFolderChoice(
                    displayName = HostFolderResolver.displayNameFor(documentId),
                    path = resolved,
                    isAppVault = false,
                ),
            )
            // Picking a shared folder is one of the two moments the
            // access gate is allowed to speak (v2.4.1).
            accessGranted = hasAllFilesAccess()
            if (HostingAccessFlow.shouldPromptOnPick(
                    Build.VERSION.SDK_INT,
                    accessGranted,
                    isAppVault = false,
                )
            ) {
                accessAsked = true
                showAccessCard = true
            }
        } else {
            pickError = "That location has no folder path the server can host. " +
                "The app vault folder always works."
        }
    }

    val notifPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { }

    /** The v2.4.0 start path: notification permission in context, then the service. */
    fun doStartHosting() {
        pickError = null
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notifPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        HostingManager.start(context)
    }

    /** Declined (or never granted): host the app vault folder instead, and say so. */
    fun applyAccessFallback(startAfter: Boolean) {
        showAccessCard = false
        pendingStart = false
        accessAskInFlight = false
        HostingManager.setFolder(
            context,
            HostFolderChoice.appVault(HostingManager.appVaultPath(context)),
        )
        accessNote = "Storage access wasn't granted, so hosting uses the app vault " +
            "folder instead. You can grant it any time from “Hosting storage " +
            "access” below."
        if (startAfter) doStartHosting()
    }

    val accessSettingsLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) {
        val granted = hasAllFilesAccess()
        accessGranted = granted
        when (HostingAccessFlow.onReturnedFromSettings(granted, accessAskInFlight, pendingStart)) {
            HostingAccessReturn.START_NOW -> {
                showAccessCard = false
                pendingStart = false
                accessAskInFlight = false
                doStartHosting()
            }
            HostingAccessReturn.DISMISS_CARD -> {
                showAccessCard = false
                pendingStart = false
                accessAskInFlight = false
            }
            HostingAccessReturn.FALL_BACK_AND_START -> applyAccessFallback(startAfter = true)
            HostingAccessReturn.FALL_BACK_ONLY -> applyAccessFallback(startAfter = false)
            HostingAccessReturn.NONE -> accessAskInFlight = false
        }
    }

    /** Open the system all-files-access page for this app (generic page as fallback). */
    fun launchAccessSettings(fromCard: Boolean) {
        accessAskInFlight = fromCard
        try {
            accessSettingsLauncher.launch(
                Intent(
                    Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:${context.packageName}"),
                ),
            )
        } catch (t: Throwable) {
            try {
                accessSettingsLauncher.launch(
                    Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION),
                )
            } catch (t2: Throwable) {
                // No settings page on this device — the explanation
                // card's other button (app vault folder) is the way on.
            }
        }
    }

    /** Start button: the all-files-access gate decides first (v2.4.1). */
    fun startHosting() {
        pickError = null
        accessNote = null
        accessGranted = hasAllFilesAccess()
        when (
            HostingAccessFlow.onStartTapped(
                Build.VERSION.SDK_INT,
                accessGranted,
                folder?.isAppVault ?: true,
                accessAsked,
            )
        ) {
            HostingAccessAction.PROCEED -> doStartHosting()
            HostingAccessAction.SHOW_EXPLANATION -> {
                accessAsked = true
                showAccessCard = true
                pendingStart = true
            }
            HostingAccessAction.USE_APP_VAULT -> applyAccessFallback(startAfter = true)
        }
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
                                    accessNote = null
                                    showAccessCard = false
                                    pendingStart = false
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

                if (showAccessCard && !busy) {
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(14.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Icon(
                                    Icons.Rounded.Info,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.primary,
                                    modifier = Modifier.size(19.dp),
                                )
                                Spacer(Modifier.width(10.dp))
                                Text(
                                    "Storage access needed",
                                    style = MaterialTheme.typography.titleMedium,
                                    color = MaterialTheme.colorScheme.onSurface,
                                )
                            }
                            Spacer(Modifier.height(8.dp))
                            Text(
                                "Android 11 and later lets AegisLAN serve a folder from " +
                                    "shared storage — the one you picked — only after you " +
                                    "switch on “All files access” for the app in system " +
                                    "settings. It is used only to host the folder you " +
                                    "choose here; the server still cannot reach anything " +
                                    "outside that folder, and nothing leaves your network.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurface,
                            )
                            Spacer(Modifier.height(12.dp))
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Button(
                                    onClick = { launchAccessSettings(fromCard = true) },
                                    shape = RoundedCornerShape(12.dp),
                                ) {
                                    Text("Grant storage access")
                                }
                                Spacer(Modifier.width(6.dp))
                                TextButton(
                                    onClick = { applyAccessFallback(startAfter = false) },
                                ) {
                                    Text("Use app vault folder")
                                }
                            }
                        }
                    }
                    Spacer(Modifier.height(14.dp))
                }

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

                if (errorText == null && accessNote != null && !hosting) {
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
                                Icons.Rounded.Info,
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.size(19.dp),
                            )
                            Spacer(Modifier.width(10.dp))
                            Text(
                                accessNote ?: "",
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

                if (Build.VERSION.SDK_INT >= HostingAccessFlow.MIN_SDK) {
                    Spacer(Modifier.height(14.dp))
                    GlassCard {
                        Text(
                            "HOSTING STORAGE ACCESS",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Spacer(Modifier.height(8.dp))
                        Text(
                            if (accessGranted) {
                                "Granted — folders you pick from shared storage can be " +
                                    "hosted. You can revoke this in system settings at " +
                                    "any time."
                            } else {
                                "Not granted — on Android 11 and later, hosting a picked " +
                                    "folder (like Download) needs all-files access. The " +
                                    "app vault folder works without it."
                            },
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        if (!accessGranted) {
                            Spacer(Modifier.height(12.dp))
                            OutlinedButton(
                                onClick = { launchAccessSettings(fromCard = false) },
                                enabled = !busy,
                                shape = RoundedCornerShape(12.dp),
                            ) {
                                Text("Grant storage access")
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
                    HelpLine("Folder access: on Android 11 and later, hosting a folder from shared storage (such as Download) needs “All files access” for AegisLAN — Android asks you to switch it on in system settings, and this screen is the only place the app ever asks for it. It is used only for the folder you pick here.")
                    HelpLine("The permission never widens the server: it still serves only the one folder you chose, and paths cannot escape it. You can revoke access any time under Apps → AegisLAN in system settings. Without the grant, the app vault folder always works — a computer plugged in by USB can find it under Android/data, in this app's Vault folder.")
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

/** All-files access state; below API 30 there is no gate, so it counts as granted. */
private fun hasAllFilesAccess(): Boolean =
    Build.VERSION.SDK_INT < HostingAccessFlow.MIN_SDK || Environment.isExternalStorageManager()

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
