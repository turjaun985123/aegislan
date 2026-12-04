package com.aegislan.app.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowForward
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.aegislan.app.AegisViewModel
import com.aegislan.app.AppUiState
import com.aegislan.app.Phase
import com.aegislan.app.data.ConnectionState
import com.aegislan.app.data.DiscoveredServer
import com.aegislan.app.data.ScanResult
import com.aegislan.app.ui.components.AuroraBackdrop
import com.aegislan.app.ui.components.BrandMark
import com.aegislan.app.ui.components.GlassCard
import com.aegislan.app.ui.components.ModeTag
import com.aegislan.app.ui.components.modeLabel
import com.aegislan.app.ui.theme.PlexMonoFamily
import com.aegislan.app.ui.theme.ShelfText

@Composable
fun ConnectScreen(
    state: AppUiState,
    viewModel: AegisViewModel,
    onScan: () -> Unit,
    scanned: ScanResult?,
    onScannedConsumed: () -> Unit,
    onHost: () -> Unit = {},
) {
    var serverUrl by rememberSaveable { mutableStateOf(state.serverUrl) }
    var pin by rememberSaveable { mutableStateOf("") }
    var pinVisible by rememberSaveable { mutableStateOf(false) }
    val busy = state.phase == Phase.Restoring
    val pinFocusRequester = remember { FocusRequester() }

    LaunchedEffect(scanned) {
        when (val result = scanned) {
            is ScanResult.Pair -> {
                serverUrl = result.url
                onScannedConsumed()
                viewModel.connectWithTicket(result)
            }
            is ScanResult.Legacy -> {
                serverUrl = result.url
                onScannedConsumed()
            }
            is ScanResult.Unsupported -> {
                onScannedConsumed()
                viewModel.notify("This code needs a newer app.")
            }
            ScanResult.Invalid -> {
                onScannedConsumed()
                viewModel.notify("That QR code isn't an AegisLAN code.")
            }
            null -> Unit
        }
    }

    LaunchedEffect(state.focusPin) {
        if (state.focusPin) {
            pinFocusRequester.requestFocus()
            viewModel.consumePinFocus()
        }
    }

    AuroraBackdrop {
        Column(
            Modifier
                .fillMaxSize()
                // Insets BEFORE the scroll modifier (user screenshot,
                // 2026-12-03): the order is load-bearing. Padding applied
                // after verticalScroll becomes part of the scrolling
                // content, so the header could slide up under the status
                // bar and get clipped by it. As a fixed frame outside the
                // scroll area, content always starts below the status bar
                // and never slides under it — the same reason VaultScreen
                // keeps its insets at the non-scrolling Scaffold level.
                .statusBarsPadding()
                .displayCutoutPadding()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .imePadding()
                .padding(horizontal = 20.dp),
        ) {
            Spacer(Modifier.height(16.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                BrandMark(38.dp)
                Spacer(Modifier.width(11.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        "AegisLAN",
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.Bold,
                        color = MaterialTheme.colorScheme.onBackground,
                    )
                    Text(
                        "Private LAN vault",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                ModeTag("HTTP · LAN")
            }

            Spacer(Modifier.height(38.dp))
            Text(
                "Your files.\nYour network.",
                style = MaterialTheme.typography.displaySmall,
                color = MaterialTheme.colorScheme.onBackground,
            )
            Spacer(Modifier.height(10.dp))
            Text(
                "Pair with the AegisLAN server running on this Wi-Fi. Every byte stays inside your local network.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.fillMaxWidth(0.94f),
            )

            Spacer(Modifier.height(26.dp))
            // Server plate. No detached Ledge above the card here (user
            // screenshot, 2026-12-03): floating on the paper ground it
            // read as a stray brown band. In the Shelf Connect design the
            // card sits on clean paper; the ledge belongs to the folder
            // covers in the vault, not above this card.
            GlassCard {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier
                            .size(30.dp)
                            .background(MaterialTheme.colorScheme.primaryContainer, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Lock,
                            null,
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Connect to a vault", style = MaterialTheme.typography.titleMedium)
                        Text(
                            "Enter the address printed by the server",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }

                Spacer(Modifier.height(18.dp))
                OutlinedTextField(
                    value = serverUrl,
                    onValueChange = { serverUrl = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Server address") },
                    placeholder = { Text("192.168.1.20:8080") },
                    textStyle = TextStyle(fontFamily = PlexMonoFamily),
                    singleLine = true,
                    shape = RoundedCornerShape(15.dp),
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Uri,
                        imeAction = ImeAction.Next,
                    ),
                    colors = fieldColors(),
                )
                Spacer(Modifier.height(16.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "Pairing PIN",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    IconButton(onClick = { pinVisible = !pinVisible }) {
                        Icon(
                            if (pinVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                            contentDescription = if (pinVisible) "Hide PIN" else "Show PIN",
                        )
                    }
                }
                Spacer(Modifier.height(8.dp))
                // Shelf PIN boxes (prototype .pinboxes): six mono cells over a
                // hidden BasicTextField that owns the actual input + focus.
                PinBoxes(
                    pin = pin,
                    onPinChange = { value -> pin = value.filter { it.isDigit() }.take(6) },
                    visible = pinVisible,
                    focusRequester = pinFocusRequester,
                    onDone = {
                        if (serverUrl.isNotBlank() && pin.isNotBlank() && !busy) {
                            viewModel.connect(serverUrl, pin)
                        }
                    },
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    "Six digits, shown in the server terminal. A scanned pairing " +
                        "code signs you in on its own and expires after five minutes.",
                    // Body small at the prototype's looser leading: the
                    // default bodySmall line height read cramped against
                    // the PIN boxes (user screenshot, 2026-12-03). The text
                    // lives inside the card's 18dp content padding, aligned
                    // with the now full-width PIN row above it.
                    style = MaterialTheme.typography.bodySmall.copy(lineHeight = 18.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth(),
                )

                state.notice?.let { message ->
                    Spacer(Modifier.height(12.dp))
                    Row(
                        Modifier
                            .fillMaxWidth()
                            // A11y (W9-C): announce informational notices.
                            .semantics { liveRegion = LiveRegionMode.Polite }
                            .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(12.dp))
                            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(12.dp))
                            .padding(horizontal = 12.dp, vertical = 9.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            message,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                    }
                }

                state.error?.let { message ->
                    Spacer(Modifier.height(12.dp))
                    Row(
                        Modifier
                            .fillMaxWidth()
                            // A11y (W9-C): auth/pairing errors interrupt —
                            // the user must hear why pairing failed.
                            .semantics { liveRegion = LiveRegionMode.Assertive }
                            // Shelf error treatment (user screenshot,
                            // 2026-12-03): no candy-pink errorContainer
                            // fill. The error sits on the plain surface
                            // with ink text; the clay accent lives only in
                            // the leading icon, and the wording carries
                            // the state — the typographic-status law, no
                            // traffic-light colours.
                            .background(MaterialTheme.colorScheme.surface, RoundedCornerShape(12.dp))
                            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(12.dp))
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            Icons.Rounded.ErrorOutline,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(Modifier.width(9.dp))
                        Text(
                            message,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                    }
                }

                if (state.connection == ConnectionState.SERVER_UNAVAILABLE ||
                    state.connection == ConnectionState.NETWORK_UNAVAILABLE
                ) {
                    Spacer(Modifier.height(12.dp))
                    OutlinedButton(
                        onClick = viewModel::reconnectNow,
                        modifier = Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(14.dp),
                    ) {
                        Text("Retry connection")
                    }
                }

                Spacer(Modifier.height(16.dp))
                Button(
                    onClick = { viewModel.connect(serverUrl, pin) },
                    enabled = serverUrl.isNotBlank() && pin.isNotBlank() && !busy,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(50.dp),
                    shape = RoundedCornerShape(15.dp),
                ) {
                    if (busy) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(18.dp),
                            strokeWidth = 2.dp,
                            color = MaterialTheme.colorScheme.onPrimary,
                        )
                        Spacer(Modifier.width(10.dp))
                        Text("Pairing…", fontWeight = FontWeight.SemiBold)
                    } else {
                        Text("Pair & unlock", fontWeight = FontWeight.SemiBold)
                        Spacer(Modifier.width(8.dp))
                        Icon(Icons.Rounded.ArrowForward, null, modifier = Modifier.size(18.dp))
                    }
                }

                Spacer(Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedButton(
                        onClick = onScan,
                        modifier = Modifier
                            .weight(1f)
                            .height(48.dp),
                        shape = RoundedCornerShape(14.dp),
                        border = androidx.compose.foundation.BorderStroke(
                            1.dp,
                            MaterialTheme.colorScheme.outline,
                        ),
                    ) {
                        Icon(Icons.Rounded.QrCodeScanner, null, modifier = Modifier.size(17.dp))
                        Spacer(Modifier.width(7.dp))
                        Text("Scan QR", maxLines = 1)
                    }
                    OutlinedButton(
                        onClick = viewModel::discover,
                        enabled = !state.discovering,
                        modifier = Modifier
                            .weight(1f)
                            .height(48.dp),
                        shape = RoundedCornerShape(14.dp),
                        border = androidx.compose.foundation.BorderStroke(
                            1.dp,
                            MaterialTheme.colorScheme.outline,
                        ),
                    ) {
                        Icon(Icons.Rounded.Wifi, null, modifier = Modifier.size(17.dp))
                        Spacer(Modifier.width(7.dp))
                        Text("Discover", maxLines = 1)
                    }
                }

                TextButton(
                    onClick = { viewModel.connectOpen(serverUrl) },
                    enabled = serverUrl.isNotBlank() && !busy,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        "Open without a PIN (open vaults)",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            if (state.discovering) {
                Spacer(Modifier.height(18.dp))
                LinearProgressIndicator(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(3.dp),
                    color = MaterialTheme.colorScheme.primary,
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    "Broadcasting on your LAN…",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            if (state.discovered.isNotEmpty()) {
                Spacer(Modifier.height(20.dp))
                Text(
                    "FOUND ON THIS NETWORK",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(10.dp))
                state.discovered.forEach { server ->
                    DiscoveredCard(
                        server = server,
                        onClick = {
                            serverUrl = server.url
                            if (!server.requiresPin) viewModel.connectOpen(server.url)
                        },
                    )
                    Spacer(Modifier.height(9.dp))
                }
            }

            Spacer(Modifier.height(30.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .background(
                        MaterialTheme.colorScheme.surface,
                        RoundedCornerShape(18.dp),
                    )
                    .border(
                        1.dp,
                        MaterialTheme.colorScheme.outlineVariant,
                        RoundedCornerShape(18.dp),
                    )
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                FooterBadge(Icons.Rounded.Lock, "PIN pairing", MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.width(10.dp))
                FooterBadge(Icons.Rounded.Wifi, "LAN only", MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.width(10.dp))
                FooterBadge(Icons.Rounded.CloudOff, "No cloud", MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Spacer(Modifier.height(14.dp))
            Text(
                "AegisLAN speaks HTTP on your local network. Pair only on Wi-Fi you trust.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            TextButton(
                onClick = onHost,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    "Host a vault from this phone instead",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Spacer(Modifier.height(26.dp))
        }
    }
}

@Composable
private fun DiscoveredCard(server: DiscoveredServer, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surface,
        border = androidx.compose.foundation.BorderStroke(
            1.dp,
            MaterialTheme.colorScheme.outlineVariant,
        ),
    ) {
        Row(
            Modifier.padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier
                    .size(38.dp)
                    .background(MaterialTheme.colorScheme.primaryContainer, RoundedCornerShape(12.dp)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.Wifi,
                    null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.size(19.dp),
                )
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                ShelfText(
                    server.hostname,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    server.url,
                    style = MaterialTheme.typography.bodySmall,
                    fontFamily = PlexMonoFamily,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    "${server.root} · ${modeLabel(server.mode)}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.width(8.dp))
            ModeTag(if (server.requiresPin) "PIN" else "Open")
        }
    }
}

@Composable
private fun FooterBadge(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    tint: Color,
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, tint = tint, modifier = Modifier.size(14.dp))
        Spacer(Modifier.width(5.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/**
 * Six Shelf PIN boxes over one BasicTextField: the field owns input, focus
 * and the keyboard; the boxes are its decoration. Digits render in Plex
 * Mono (or as bullets while hidden); the next empty box carries the clay
 * border while focused. Clay here marks the active input, not a status.
 */
@Composable
private fun PinBoxes(
    pin: String,
    onPinChange: (String) -> Unit,
    visible: Boolean,
    focusRequester: FocusRequester,
    onDone: () -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    BasicTextField(
        value = pin,
        onValueChange = onPinChange,
        modifier = Modifier
            .fillMaxWidth()
            .focusRequester(focusRequester)
            .onFocusChanged { focused = it.isFocused }
            .semantics { contentDescription = "Pairing PIN, 6 digits" },
        singleLine = true,
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.NumberPassword,
            imeAction = ImeAction.Done,
        ),
        keyboardActions = KeyboardActions(onDone = { onDone() }),
        cursorBrush = SolidColor(Color.Transparent),
        textStyle = TextStyle(color = Color.Transparent),
        decorationBox = { innerTextField ->
            Box(Modifier.fillMaxWidth()) {
                // The real editable field, invisible, stretched over the
                // boxes so taps anywhere on the row focus it and type.
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(56.dp)
                        .alpha(0f),
                ) {
                    innerTextField()
                }
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(9.dp),
                ) {
                repeat(6) { index ->
                    val char = pin.getOrNull(index)
                    val active = focused && index == pin.length.coerceAtMost(5)
                    Box(
                        Modifier
                            // Weight-shared width (user screenshot,
                            // 2026-12-03): six fixed 46dp boxes + five
                            // 9dp gaps need 321dp, but the card's content
                            // width is screen − 76dp (20dp screen padding
                            // + 18dp card padding, both sides) — 284dp on
                            // a 360dp phone — so the 6th box was clipped
                            // to a sliver. With weight(1f) the six boxes
                            // always share exactly the available width:
                            // ≈33dp each at 320dp, ≈40dp at 360dp,
                            // ≈48dp at 411dp — all six fully visible in
                            // both themes (the row's single text field
                            // keeps the whole row tappable).
                            .weight(1f)
                            .height(56.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(MaterialTheme.colorScheme.surface)
                            .border(
                                1.dp,
                                if (active) {
                                    MaterialTheme.colorScheme.primary
                                } else {
                                    MaterialTheme.colorScheme.outline
                                },
                                RoundedCornerShape(12.dp),
                            ),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            when {
                                char == null -> ""
                                visible -> char.toString()
                                else -> "•"
                            },
                            style = MaterialTheme.typography.titleLarge,
                            fontFamily = PlexMonoFamily,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                    }
                }
                }
            }
        },
    )
}

@Composable
private fun fieldColors() = OutlinedTextFieldDefaults.colors(
    focusedBorderColor = MaterialTheme.colorScheme.primary,
    unfocusedBorderColor = MaterialTheme.colorScheme.outline,
    focusedContainerColor = MaterialTheme.colorScheme.surface,
    unfocusedContainerColor = MaterialTheme.colorScheme.surface,
    cursorColor = MaterialTheme.colorScheme.primary,
    focusedLabelColor = MaterialTheme.colorScheme.primary,
)
