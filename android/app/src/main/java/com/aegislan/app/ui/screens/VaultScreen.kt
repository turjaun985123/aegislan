package com.aegislan.app.ui.screens

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items as gridItems
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Clear
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.CreateNewFolder
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Logout
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material.icons.rounded.Sort
import androidx.compose.material.icons.rounded.ViewList
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.Upload
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil.compose.AsyncImage
import coil.request.ImageRequest
import com.aegislan.app.AegisViewModel
import com.aegislan.app.AppUiState
import com.aegislan.app.DownloadItem
import com.aegislan.app.DownloadStatus
import com.aegislan.app.PreviewState
import com.aegislan.app.ThemeMode
import com.aegislan.app.UploadProgress
import com.aegislan.app.data.ConnectionState
import com.aegislan.app.data.LogEntry
import com.aegislan.app.data.VaultEntry
import com.aegislan.app.ui.components.AuroraBackdrop
import com.aegislan.app.ui.components.BrandMark
import com.aegislan.app.ui.components.FileGlyph
import com.aegislan.app.ui.components.GlassCard
import com.aegislan.app.ui.components.KeyValueRow
import com.aegislan.app.ui.components.ModePill
import com.aegislan.app.ui.components.StatTile
import com.aegislan.app.ui.components.formatBytes
import com.aegislan.app.ui.components.formatClock
import com.aegislan.app.ui.components.formatRelative
import com.aegislan.app.ui.components.modeLabel
import com.aegislan.app.ui.components.modeTone
import com.aegislan.app.ui.theme.Amber
import com.aegislan.app.ui.theme.Cyan
import com.aegislan.app.ui.theme.Mint
import com.aegislan.app.ui.theme.Rose
import com.aegislan.app.ui.theme.Teal
import com.aegislan.app.ui.theme.Violet
import kotlinx.coroutines.delay

private sealed interface VaultDialog {
    data class CreateFolder(val parent: String) : VaultDialog
    data class Rename(val entry: VaultEntry) : VaultDialog
    data class Delete(val entry: VaultEntry) : VaultDialog
}

@Composable
fun VaultScreen(state: AppUiState, viewModel: AegisViewModel) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var query by rememberSaveable { mutableStateOf("") }
    var dialog by remember { mutableStateOf<VaultDialog?>(null) }
    var confirmLogout by remember { mutableStateOf(false) }
    val snackbar = remember { SnackbarHostState() }
    val uploadLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenMultipleDocuments(),
    ) { uris ->
        if (uris.isNotEmpty()) viewModel.upload(uris)
    }

    LaunchedEffect(state.notice) {
        val notice = state.notice ?: return@LaunchedEffect
        snackbar.showSnackbar(notice)
        viewModel.consumeNotice()
    }
    LaunchedEffect(tab) {
        if (tab == 2) viewModel.loadLogs()
    }

    fun navigate(path: String) {
        query = ""
        viewModel.open(path)
    }

    BackHandler(enabled = tab != 0 || state.path != "/") {
        when {
            tab != 0 -> tab = 0
            state.path != "/" -> navigate(state.path.substringBeforeLast('/').ifBlank { "/" })
        }
    }

    AuroraBackdrop {
        Scaffold(
            containerColor = Color.Transparent,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            snackbarHost = { SnackbarHost(snackbar) },
            bottomBar = {
                NavigationBar(
                    containerColor = MaterialTheme.colorScheme.surface.copy(alpha = 0.94f),
                    tonalElevation = 0.dp,
                ) {
                    NavigationBarItem(
                        selected = tab == 0,
                        onClick = { tab = 0 },
                        icon = { Icon(Icons.Rounded.Folder, contentDescription = null) },
                        label = { Text("Vault") },
                        colors = navColors(),
                    )
                    NavigationBarItem(
                        selected = tab == 1,
                        onClick = { tab = 1 },
                        icon = {
                            val activeDownloads = state.downloads.count {
                                it.status == DownloadStatus.QUEUED ||
                                    it.status == DownloadStatus.RUNNING
                            }
                            BadgedBox(
                                badge = {
                                    if (activeDownloads > 0) {
                                        Badge { Text(activeDownloads.toString()) }
                                    }
                                },
                            ) {
                                Icon(Icons.Rounded.Download, contentDescription = null)
                            }
                        },
                        label = { Text("Downloads") },
                        colors = navColors(),
                    )
                    NavigationBarItem(
                        selected = tab == 2,
                        onClick = { tab = 2 },
                        icon = { Icon(Icons.Rounded.History, contentDescription = null) },
                        label = { Text("Activity") },
                        colors = navColors(),
                    )
                    NavigationBarItem(
                        selected = tab == 3,
                        onClick = { tab = 3 },
                        icon = { Icon(Icons.Rounded.Settings, contentDescription = null) },
                        label = { Text("Settings") },
                        colors = navColors(),
                    )
                }
            },
            floatingActionButton = {
                if (tab == 0 && state.canWrite) {
                    ExtendedFloatingActionButton(
                        onClick = { uploadLauncher.launch(arrayOf("*/*")) },
                        icon = { Icon(Icons.Rounded.Upload, contentDescription = null) },
                        text = { Text("Upload") },
                        containerColor = Teal,
                        contentColor = Color(0xFF03110F),
                        shape = RoundedCornerShape(18.dp),
                    )
                }
            },
        ) { inner ->
            Column(
                Modifier
                    .fillMaxSize()
                    .padding(inner),
            ) {
                VaultHeader(
                    state = state,
                    onRefresh = viewModel::refresh,
                    onSettings = { tab = 3 },
                )
                ConnectionBanner(
                    connection = state.connection,
                    onRetry = viewModel::reconnectNow,
                )
                when (tab) {
                    0 -> FilesTab(
                        state = state,
                        query = query,
                        onQueryChange = { query = it },
                        onSearch = viewModel::search,
                        onClearSearch = {
                            query = ""
                            viewModel.open(state.path)
                        },
                        onNavigate = ::navigate,
                        onNewFolder = { dialog = VaultDialog.CreateFolder(state.path) },
                        onPreview = viewModel::preview,
                        onRename = { dialog = VaultDialog.Rename(it) },
                        onDelete = { dialog = VaultDialog.Delete(it) },
                        onOpenExternally = viewModel::openExternally,
                        onDownload = viewModel::download,
                        onCancelDownload = viewModel::cancelDownload,
                        onRetryDownload = viewModel::retryDownload,
                        onOpenDownloaded = viewModel::openDownloaded,
                        onShareDownloaded = viewModel::shareDownloaded,
                        onClearFinished = viewModel::clearFinishedUploads,
                        onDeleteConfirmed = viewModel::deleteEntry,
                    )
                    1 -> DownloadsTab(
                        state = state,
                        onCancelDownload = viewModel::cancelDownload,
                        onRetryDownload = viewModel::retryDownload,
                        onOpenDownloaded = viewModel::openDownloaded,
                        onShareDownloaded = viewModel::shareDownloaded,
                    )
                    2 -> ActivityTab(
                        state = state,
                        onRefresh = viewModel::loadLogs,
                    )
                    else -> SettingsTab(
                        state = state,
                        themeMode = state.themeMode,
                        onThemeMode = viewModel::setThemeMode,
                        onRefreshInfo = viewModel::refreshInfo,
                        onLogout = { confirmLogout = true },
                    )
                }
            }
        }
    }

    dialog?.let { current ->
        when (current) {
            is VaultDialog.CreateFolder -> NameDialog(
                title = "New folder",
                label = "Folder name",
                initial = "",
                confirm = "Create",
                onDismiss = { dialog = null },
                onSubmit = { name ->
                    viewModel.createFolder(name)
                    dialog = null
                },
            )
            is VaultDialog.Rename -> NameDialog(
                title = "Rename entry",
                label = "New name",
                initial = current.entry.name,
                confirm = "Save",
                onDismiss = { dialog = null },
                onSubmit = { name ->
                    viewModel.renameEntry(current.entry, name)
                    dialog = null
                },
            )
            is VaultDialog.Delete -> AlertDialog(
                onDismissRequest = { dialog = null },
                title = { Text("Delete ${current.entry.name}?") },
                text = {
                    Text(
                        if (current.entry.isDir) {
                            "The folder and everything inside it will be removed from the vault. This cannot be undone."
                        } else {
                            "This file will be removed from the vault. This cannot be undone."
                        },
                        style = MaterialTheme.typography.bodyMedium,
                    )
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            viewModel.deleteEntry(current.entry)
                            dialog = null
                        },
                    ) {
                        Text("Delete", color = Rose)
                    }
                },
                dismissButton = {
                    TextButton(onClick = { dialog = null }) { Text("Cancel") }
                },
                shape = RoundedCornerShape(22.dp),
            )
        }
    }

    if (confirmLogout) {
        AlertDialog(
            onDismissRequest = { confirmLogout = false },
            title = { Text("Disconnect this phone?") },
            text = {
                Text(
                    "The saved session token will be erased from the Android Keystore. You can pair again with the PIN.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmLogout = false
                        viewModel.logout()
                    },
                ) {
                    Text("Disconnect", color = Rose)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmLogout = false }) { Text("Cancel") }
            },
            shape = RoundedCornerShape(22.dp),
        )
    }

    if (state.preview != null) {
        PreviewDialog(state = state, viewModel = viewModel)
    }
}

@Composable
private fun ConnectionBanner(
    connection: ConnectionState,
    onRetry: () -> Unit,
) {
    val message = when (connection) {
        ConnectionState.CHECKING -> "Connection lost — checking…"
        ConnectionState.RECONNECTING -> "Reconnecting to the server…"
        ConnectionState.SERVER_UNAVAILABLE -> "Server unreachable — showing last known data"
        ConnectionState.NETWORK_UNAVAILABLE -> "No local network — check Wi-Fi"
        else -> return
    }
    val showRetry = connection == ConnectionState.SERVER_UNAVAILABLE ||
        connection == ConnectionState.NETWORK_UNAVAILABLE ||
        connection == ConnectionState.RECONNECTING
    val isError = connection == ConnectionState.SERVER_UNAVAILABLE ||
        connection == ConnectionState.NETWORK_UNAVAILABLE
    Surface(
        // A11y (W9-C): connection changes are announced by TalkBack.
        modifier = Modifier
            .fillMaxWidth()
            .semantics { liveRegion = LiveRegionMode.Polite },
        color = if (isError) {
            MaterialTheme.colorScheme.errorContainer
        } else {
            MaterialTheme.colorScheme.tertiaryContainer
        },
        contentColor = if (isError) {
            MaterialTheme.colorScheme.onErrorContainer
        } else {
            MaterialTheme.colorScheme.onTertiaryContainer
        },
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                message,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.weight(1f),
            )
            if (showRetry) {
                TextButton(onClick = onRetry) {
                    Text("Retry")
                }
            }
        }
    }
}

@Composable
private fun VaultHeader(
    state: AppUiState,
    onRefresh: () -> Unit,
    onSettings: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BrandMark(32.dp)
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "AegisLAN",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                )
                Spacer(Modifier.width(8.dp))
                ModePill(
                    modeLabel(state.info?.mode ?: "balanced"),
                    modeTone(state.info?.mode ?: "balanced"),
                )
            }
            Text(
                state.info?.let { "${it.hostname} · ${it.rootName}" } ?: "Private LAN vault",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        IconButton(onClick = onRefresh) {
            Icon(
                Icons.Rounded.Refresh,
                contentDescription = "Refresh",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        IconButton(onClick = onSettings) {
            Icon(
                Icons.Rounded.Settings,
                contentDescription = "Settings",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun FilesTab(
    state: AppUiState,
    query: String,
    onQueryChange: (String) -> Unit,
    onSearch: (String) -> Unit,
    onClearSearch: () -> Unit,
    onNavigate: (String) -> Unit,
    onNewFolder: () -> Unit,
    onPreview: (VaultEntry) -> Unit,
    onRename: (VaultEntry) -> Unit,
    onDelete: (VaultEntry) -> Unit,
    onOpenExternally: (VaultEntry) -> Unit,
    onDownload: (VaultEntry) -> Unit,
    onCancelDownload: (Long) -> Unit,
    onRetryDownload: (Long) -> Unit,
    onOpenDownloaded: (DownloadItem) -> Unit,
    onShareDownloaded: (DownloadItem) -> Unit,
    onClearFinished: () -> Unit,
    onDeleteConfirmed: (VaultEntry) -> Unit,
) {
    var menuFor by remember { mutableStateOf<String?>(null) }
    var sortKey by rememberSaveable { mutableStateOf("Name") }
    var sortAsc by rememberSaveable { mutableStateOf(true) }
    var sortMenuOpen by remember { mutableStateOf(false) }
    var gridMode by rememberSaveable { mutableStateOf(false) }
    var selected by remember { mutableStateOf<Set<String>>(emptySet()) }
    var confirmMultiDelete by remember { mutableStateOf(false) }
    val selectionMode = selected.isNotEmpty()
    val selectedEntries = state.entries.filter { it.path in selected }

    LaunchedEffect(query) {
        if (query.isBlank()) return@LaunchedEffect
        delay(350)
        onSearch(query)
    }
    // Drop selections for entries that are no longer on screen.
    LaunchedEffect(state.path, state.entries) {
        val paths = state.entries.map { it.path }.toSet()
        selected = selected.intersect(paths)
    }
    BackHandler(enabled = selectionMode) { selected = emptySet() }

    val sortedEntries = remember(state.entries, sortKey, sortAsc) {
        val keyComparator: Comparator<VaultEntry> = when (sortKey) {
            "Size" -> compareBy { it.size }
            "Date" -> compareBy { it.modifiedMs }
            "Type" -> compareBy<VaultEntry> { it.kind }
                .thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }
            else -> compareBy(String.CASE_INSENSITIVE_ORDER) { it.name }
        }
        val directed = if (sortAsc) keyComparator else keyComparator.reversed()
        state.entries.sortedWith(
            compareBy<VaultEntry> { if (it.isDir) 0 else 1 }.then(directed),
        )
    }

    fun openEntry(entry: VaultEntry) {
        menuFor = null
        if (entry.isDir) onNavigate(entry.path) else onPreview(entry)
    }
    fun toggleSelected(entry: VaultEntry) {
        selected = if (entry.path in selected) selected - entry.path else selected + entry.path
    }

    if (confirmMultiDelete) {
        AlertDialog(
            onDismissRequest = { confirmMultiDelete = false },
            title = { Text("Delete ${selectedEntries.size} items?") },
            text = {
                Text(
                    "The selected files and folders will be removed from the vault. This cannot be undone.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        selectedEntries.forEach(onDeleteConfirmed)
                        selected = emptySet()
                        confirmMultiDelete = false
                    },
                ) {
                    Text("Delete", color = Rose)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmMultiDelete = false }) { Text("Cancel") }
            },
            shape = RoundedCornerShape(22.dp),
        )
    }

    Column(Modifier.fillMaxSize()) {
        if (selectionMode) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = { selected = emptySet() }) {
                    Icon(Icons.Rounded.Close, contentDescription = "Exit selection")
                }
                Text(
                    "${selected.size} selected",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                IconButton(
                    onClick = {
                        selectedEntries.filter { !it.isDir }.forEach(onDownload)
                        selected = emptySet()
                    },
                    enabled = selectedEntries.any { !it.isDir },
                ) {
                    Icon(Icons.Rounded.Download, contentDescription = "Download selected")
                }
                IconButton(
                    onClick = { confirmMultiDelete = true },
                    enabled = state.canWrite,
                ) {
                    Icon(
                        Icons.Rounded.Delete,
                        contentDescription = "Delete selected",
                        tint = if (state.canWrite) Rose else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }

        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedTextField(
                value = query,
                onValueChange = onQueryChange,
                // A11y (W9-C): the field only had a placeholder, which is not
                // an accessible label; name it without changing the visuals
                // (a `label =` slot would add a floating label).
                modifier = Modifier
                    .weight(1f)
                    .semantics { contentDescription = "Search files" },
                placeholder = { Text("Search this vault") },
                singleLine = true,
                shape = RoundedCornerShape(16.dp),
                leadingIcon = {
                    Icon(
                        Icons.Rounded.Search,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                },
                trailingIcon = {
                    if (query.isNotEmpty()) {
                        IconButton(onClick = onClearSearch) {
                            Icon(Icons.Rounded.Clear, contentDescription = "Clear search")
                        }
                    }
                },
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Text,
                    imeAction = ImeAction.Search,
                ),
                keyboardActions = KeyboardActions(
                    onSearch = { if (query.isNotBlank()) onSearch(query) },
                ),
                colors = searchColors(),
            )
            Spacer(Modifier.width(8.dp))
            FilledTonalIconButton(
                onClick = onNewFolder,
                enabled = state.canWrite,
                modifier = Modifier.size(54.dp),
                shape = RoundedCornerShape(16.dp),
            ) {
                Icon(Icons.Rounded.CreateNewFolder, contentDescription = "New folder")
            }
        }

        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box {
                Surface(
                    onClick = { sortMenuOpen = true },
                    // A11y (W9-C): the sort glyph has no description and the
                    // visible label is just "Name ↑"; give the trigger a
                    // full accessible name.
                    modifier = Modifier.semantics {
                        contentDescription =
                            "Sort files by $sortKey, ${if (sortAsc) "ascending" else "descending"}"
                    },
                    shape = RoundedCornerShape(99.dp),
                    color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.6f),
                ) {
                    Row(
                        Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Rounded.Sort, null, modifier = Modifier.size(14.dp))
                        Spacer(Modifier.width(5.dp))
                        Text(
                            "$sortKey ${if (sortAsc) "↑" else "↓"}",
                            style = MaterialTheme.typography.labelMedium,
                        )
                    }
                }
                DropdownMenu(
                    expanded = sortMenuOpen,
                    onDismissRequest = { sortMenuOpen = false },
                    shape = RoundedCornerShape(16.dp),
                    containerColor = MaterialTheme.colorScheme.surface,
                ) {
                    listOf("Name", "Size", "Date", "Type").forEach { key ->
                        DropdownMenuItem(
                            text = { Text(key) },
                            trailingIcon = {
                                if (key == sortKey) Icon(Icons.Rounded.Check, null)
                            },
                            onClick = {
                                sortKey = key
                                sortMenuOpen = false
                            },
                        )
                    }
                }
            }
            IconButton(onClick = { sortAsc = !sortAsc }) {
                Icon(
                    if (sortAsc) Icons.Rounded.ArrowUpward else Icons.Rounded.ArrowDownward,
                    contentDescription = if (sortAsc) "Ascending" else "Descending",
                    modifier = Modifier.size(18.dp),
                )
            }
            Spacer(Modifier.weight(1f))
            IconButton(onClick = { gridMode = !gridMode }) {
                Icon(
                    if (gridMode) Icons.Rounded.ViewList else Icons.Rounded.GridView,
                    contentDescription = if (gridMode) "List view" else "Grid view",
                )
            }
        }

        Column(Modifier.padding(horizontal = 16.dp)) {
            Breadcrumbs(path = state.path, onNavigate = onNavigate)
            if (state.stale) {
                Text(
                    "Last known data — may be out of date",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (state.searching) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .background(Teal.copy(alpha = 0.08f), RoundedCornerShape(12.dp))
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        Icons.Rounded.Search,
                        null,
                        tint = Teal,
                        modifier = Modifier.size(14.dp),
                    )
                    Spacer(Modifier.width(7.dp))
                    Text(
                        "Results for \"${state.searchQuery}\" · ${state.entries.size}",
                        style = MaterialTheme.typography.bodySmall,
                        color = Teal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Spacer(Modifier.height(9.dp))
            }
        }

        if (gridMode) {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 150.dp),
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 2.dp, bottom = 112.dp),
                horizontalArrangement = Arrangement.spacedBy(9.dp),
                verticalArrangement = Arrangement.spacedBy(9.dp),
            ) {
                item(span = { GridItemSpan(maxLineSpan) }) { SummaryCard(state) }
                if (state.uploads.isNotEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        UploadsCard(uploads = state.uploads, onClearFinished = onClearFinished)
                    }
                }
                if (state.downloads.isNotEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        DownloadsCard(
                            downloads = state.downloads,
                            onCancelDownload = onCancelDownload,
                            onRetryDownload = onRetryDownload,
                            onOpenDownloaded = onOpenDownloaded,
                            onShareDownloaded = onShareDownloaded,
                        )
                    }
                }
                when {
                    state.loading && state.entries.isEmpty() ->
                        item(span = { GridItemSpan(maxLineSpan) }) { LoadingBlock() }
                    state.entries.isEmpty() ->
                        item(span = { GridItemSpan(maxLineSpan) }) {
                            EmptyState(searching = state.searching, canWrite = state.canWrite)
                        }
                    else -> gridItems(sortedEntries, key = { it.path }) { entry ->
                        FileCard(
                            entry = entry,
                            canWrite = state.canWrite,
                            menuOpen = menuFor == entry.path,
                            selected = entry.path in selected,
                            selectionMode = selectionMode,
                            onMenuClick = {
                                menuFor = if (menuFor == entry.path) null else entry.path
                            },
                            onDismissMenu = { menuFor = null },
                            onOpen = { openEntry(entry) },
                            onToggleSelect = { toggleSelected(entry) },
                            onLongPress = { toggleSelected(entry) },
                            onOpenExternally = {
                                menuFor = null
                                onOpenExternally(entry)
                            },
                            onDownload = {
                                menuFor = null
                                onDownload(entry)
                            },
                            onRename = {
                                menuFor = null
                                onRename(entry)
                            },
                            onDelete = {
                                menuFor = null
                                onDelete(entry)
                            },
                        )
                    }
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 2.dp, bottom = 112.dp),
                verticalArrangement = Arrangement.spacedBy(9.dp),
            ) {
                item { SummaryCard(state) }
                if (state.uploads.isNotEmpty()) {
                    item {
                        UploadsCard(uploads = state.uploads, onClearFinished = onClearFinished)
                    }
                }
                if (state.downloads.isNotEmpty()) {
                    item {
                        DownloadsCard(
                            downloads = state.downloads,
                            onCancelDownload = onCancelDownload,
                            onRetryDownload = onRetryDownload,
                            onOpenDownloaded = onOpenDownloaded,
                            onShareDownloaded = onShareDownloaded,
                        )
                    }
                }
                when {
                    state.loading && state.entries.isEmpty() -> item { LoadingBlock() }
                    state.entries.isEmpty() -> item {
                        EmptyState(searching = state.searching, canWrite = state.canWrite)
                    }
                    else -> items(sortedEntries, key = { it.path }) { entry ->
                        FileRow(
                            entry = entry,
                            canWrite = state.canWrite,
                            menuOpen = menuFor == entry.path,
                            selected = entry.path in selected,
                            selectionMode = selectionMode,
                            onMenuClick = {
                                menuFor = if (menuFor == entry.path) null else entry.path
                            },
                            onDismissMenu = { menuFor = null },
                            onOpen = { openEntry(entry) },
                            onToggleSelect = { toggleSelected(entry) },
                            onLongPress = { toggleSelected(entry) },
                            onOpenExternally = {
                                menuFor = null
                                onOpenExternally(entry)
                            },
                            onDownload = {
                                menuFor = null
                                onDownload(entry)
                            },
                            onRename = {
                                menuFor = null
                                onRename(entry)
                            },
                            onDelete = {
                                menuFor = null
                                onDelete(entry)
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Breadcrumbs(path: String, onNavigate: (String) -> Unit) {
    val segments = path.trim('/').split('/').filter { it.isNotBlank() }
    Row(
        Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            Modifier
                .clip(RoundedCornerShape(9.dp))
                .clickable { onNavigate("/") }
                .heightIn(min = 48.dp)
                .padding(horizontal = 10.dp, vertical = 5.dp)
                // A11y (W9-C): read the crumb as one named button.
                .semantics(mergeDescendants = true) {
                    contentDescription = "Folder Vault"
                    role = Role.Button
                },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                Icons.Rounded.Home,
                contentDescription = null,
                tint = if (segments.isEmpty()) Teal else MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(14.dp),
            )
            Spacer(Modifier.width(5.dp))
            Text(
                "Vault",
                style = MaterialTheme.typography.bodySmall,
                fontWeight = if (segments.isEmpty()) FontWeight.SemiBold else FontWeight.Normal,
                color = if (segments.isEmpty()) Teal else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        var accumulated = ""
        segments.forEachIndexed { index, segment ->
            accumulated += "/$segment"
            val target = accumulated
            Icon(
                Icons.Rounded.ChevronRight,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.5f),
                modifier = Modifier.size(14.dp),
            )
            Row(
                Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .clickable { onNavigate(target) }
                    .heightIn(min = 48.dp)
                    .padding(horizontal = 10.dp, vertical = 5.dp)
                    // A11y (W9-C): read the crumb as one named button.
                    .semantics(mergeDescendants = true) {
                        contentDescription = "Folder $segment"
                        role = Role.Button
                    },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    segment,
                    style = MaterialTheme.typography.bodySmall,
                    fontWeight = if (index == segments.lastIndex) FontWeight.SemiBold else FontWeight.Normal,
                    color = if (index == segments.lastIndex) {
                        MaterialTheme.colorScheme.onSurface
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
private fun SummaryCard(state: AppUiState) {
    val info = state.info
    GlassCard(padding = 16.dp) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            StatTile(
                label = "FILES",
                value = info?.files?.toString() ?: "—",
                tint = Teal,
                modifier = Modifier.weight(1f),
            )
            StatTile(
                label = "FOLDERS",
                value = info?.dirs?.toString() ?: "—",
                tint = Cyan,
                modifier = Modifier.weight(1f),
            )
            StatTile(
                label = "VAULT SIZE",
                value = info?.bytes?.let(::formatBytes) ?: "—",
                tint = Violet,
                modifier = Modifier.weight(1f),
            )
        }
        Spacer(Modifier.height(13.dp))
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.7f))
        Spacer(Modifier.height(11.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(
                Icons.Rounded.Wifi,
                contentDescription = null,
                tint = Mint,
                modifier = Modifier.size(13.dp),
            )
            Spacer(Modifier.width(6.dp))
            Text(
                "${info?.rootName ?: "Vault"} · v${info?.version ?: "1.0.0"}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                if (state.canWrite) "Write access" else "Read only",
                style = MaterialTheme.typography.labelSmall,
                color = if (state.canWrite) Mint else Amber,
            )
        }
    }
}

@Composable
private fun UploadsCard(uploads: List<UploadProgress>, onClearFinished: () -> Unit) {
    GlassCard(padding = 14.dp) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Transfers", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.weight(1f))
            if (uploads.any { it.done }) {
                TextButton(onClick = onClearFinished) {
                    Text("Clear", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        uploads.takeLast(4).forEach { upload ->
            // A11y (W9-C): one spoken summary per transfer instead of a
            // bare name + percent + progress bar (the bar has no label).
            Column(
                Modifier
                    .padding(top = 6.dp)
                    .semantics(mergeDescendants = true) {
                        contentDescription = when {
                            upload.error != null ->
                                "Uploading ${upload.name}, failed"
                            upload.done -> "Uploading ${upload.name}, complete"
                            else ->
                                "Uploading ${upload.name}, " +
                                    "${(upload.progress * 100).toInt()} percent"
                        }
                    },
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        upload.name,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(10.dp))
                    Text(
                        when {
                            upload.error != null -> "Failed"
                            upload.done -> "Done"
                            else -> "${(upload.progress * 100).toInt()}%"
                        },
                        style = MaterialTheme.typography.labelSmall,
                        color = when {
                            upload.error != null -> Rose
                            upload.done -> Mint
                            else -> Teal
                        },
                    )
                }
                Spacer(Modifier.height(6.dp))
                LinearProgressIndicator(
                    progress = { if (upload.done) 1f else upload.progress },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .clip(RoundedCornerShape(99.dp)),
                    color = when {
                        upload.error != null -> Rose
                        upload.done -> Mint
                        else -> Teal
                    },
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                )
                upload.error?.let { message ->
                    Spacer(Modifier.height(4.dp))
                    Text(
                        message,
                        style = MaterialTheme.typography.bodySmall,
                        color = Rose,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

@Composable
private fun DownloadRow(
    item: DownloadItem,
    onCancelDownload: (Long) -> Unit,
    onRetryDownload: (Long) -> Unit,
    onOpenDownloaded: (DownloadItem) -> Unit,
    onShareDownloaded: (DownloadItem) -> Unit,
) {
    val statusText = when (item.status) {
        DownloadStatus.QUEUED -> "Queued"
        DownloadStatus.RUNNING -> item.progress?.let {
            "Downloading ${(it * 100).toInt()}%"
        } ?: "Downloading…"
        DownloadStatus.DONE -> "Saved"
        DownloadStatus.FAILED -> item.error?.let { "Failed: $it" } ?: "Failed"
        DownloadStatus.CANCELLED -> "Cancelled"
    }
    val statusColor = when (item.status) {
        DownloadStatus.FAILED -> Rose
        DownloadStatus.DONE -> Mint
        DownloadStatus.RUNNING -> Teal
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    // A11y (W9-C): spoken summary for the name/status/progress part of the
    // row. Only that part is merged — merging the whole row would swallow
    // the Cancel/Retry/Open/Share buttons below into a single node.
    val progressDescription = when (item.status) {
        DownloadStatus.QUEUED -> "Downloading ${item.name}, queued"
        DownloadStatus.RUNNING -> item.progress?.let {
            "Downloading ${item.name}, ${(it * 100).toInt()} percent"
        } ?: "Downloading ${item.name}, in progress"
        DownloadStatus.DONE -> "Downloaded ${item.name}, saved"
        DownloadStatus.FAILED -> "Downloading ${item.name}, failed"
        DownloadStatus.CANCELLED -> "Downloading ${item.name}, cancelled"
    }
    Column {
        Column(
            Modifier.semantics(mergeDescendants = true) {
                contentDescription = progressDescription
            },
        ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                item.name,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (item.size > 0) {
                Spacer(Modifier.width(10.dp))
                Text(
                    formatBytes(item.size),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Spacer(Modifier.height(2.dp))
        Text(
            statusText,
            style = MaterialTheme.typography.labelSmall,
            color = statusColor,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (item.status == DownloadStatus.RUNNING) {
            Spacer(Modifier.height(6.dp))
            val progress = item.progress
            if (progress != null) {
                LinearProgressIndicator(
                    progress = { progress.coerceIn(0f, 1f) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .clip(RoundedCornerShape(99.dp)),
                    color = Teal,
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                )
            } else {
                LinearProgressIndicator(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .clip(RoundedCornerShape(99.dp)),
                    color = Teal,
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                )
            }
        }
        }
        when (item.status) {
            DownloadStatus.QUEUED, DownloadStatus.RUNNING -> Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = { onCancelDownload(item.id) }) {
                    Text("Cancel", style = MaterialTheme.typography.bodySmall)
                }
            }
            DownloadStatus.FAILED, DownloadStatus.CANCELLED -> Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = { onRetryDownload(item.id) }) {
                    Text("Retry", style = MaterialTheme.typography.bodySmall)
                }
            }
            DownloadStatus.DONE -> Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = { onOpenDownloaded(item) }) {
                    Icon(
                        Icons.Rounded.OpenInNew,
                        null,
                        modifier = Modifier.size(14.dp),
                    )
                    Spacer(Modifier.width(5.dp))
                    Text("Open", style = MaterialTheme.typography.bodySmall)
                }
                TextButton(onClick = { onShareDownloaded(item) }) {
                    Icon(
                        Icons.Rounded.Share,
                        null,
                        modifier = Modifier.size(14.dp),
                    )
                    Spacer(Modifier.width(5.dp))
                    Text("Share", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun DownloadsCard(
    downloads: List<DownloadItem>,
    onCancelDownload: (Long) -> Unit,
    onRetryDownload: (Long) -> Unit,
    onOpenDownloaded: (DownloadItem) -> Unit,
    onShareDownloaded: (DownloadItem) -> Unit,
) {
    GlassCard(padding = 14.dp) {
        Text(
            if (downloads.size > 6) "Downloads (${downloads.size})" else "Downloads",
            style = MaterialTheme.typography.titleMedium,
        )
        Text(
            "Saved to Download/AegisLan on this phone",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        // AppUiState.downloads is newest first, so the head is most recent.
        downloads.take(6).forEach { item ->
            Spacer(Modifier.height(8.dp))
            DownloadRow(
                item = item,
                onCancelDownload = onCancelDownload,
                onRetryDownload = onRetryDownload,
                onOpenDownloaded = onOpenDownloaded,
                onShareDownloaded = onShareDownloaded,
            )
        }
    }
}

@Composable
private fun DownloadsTab(
    state: AppUiState,
    onCancelDownload: (Long) -> Unit,
    onRetryDownload: (Long) -> Unit,
    onOpenDownloaded: (DownloadItem) -> Unit,
    onShareDownloaded: (DownloadItem) -> Unit,
) {
    Column(
        Modifier
            .fillMaxSize()
            .padding(horizontal = 16.dp),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(top = 4.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text("Downloads", style = MaterialTheme.typography.headlineSmall)
                Text(
                    "Saved to Download/AegisLan on this phone",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (state.downloads.isEmpty()) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(vertical = 60.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(
                    Icons.Rounded.Download,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(34.dp),
                )
                Spacer(Modifier.height(12.dp))
                Text("No downloads yet", style = MaterialTheme.typography.titleMedium)
                Text(
                    "No downloads yet — files you download are saved to Download/AegisLan",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f),
                contentPadding = PaddingValues(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(state.downloads, key = { it.id }) { item ->
                    GlassCard(padding = 14.dp) {
                        DownloadRow(
                            item = item,
                            onCancelDownload = onCancelDownload,
                            onRetryDownload = onRetryDownload,
                            onOpenDownloaded = onOpenDownloaded,
                            onShareDownloaded = onShareDownloaded,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun EntryActionsMenu(
    entry: VaultEntry,
    canWrite: Boolean,
    expanded: Boolean,
    onDismissMenu: () -> Unit,
    onOpen: () -> Unit,
    onOpenExternally: () -> Unit,
    onDownload: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = onDismissMenu,
        shape = RoundedCornerShape(16.dp),
        containerColor = MaterialTheme.colorScheme.surface,
    ) {
        DropdownMenuItem(
            text = { Text(if (entry.isDir) "Open" else "Preview") },
            leadingIcon = {
                Icon(
                    if (entry.isDir) Icons.Rounded.Folder else Icons.Rounded.Search,
                    null,
                )
            },
            onClick = onOpen,
        )
        if (!entry.isDir) {
            DropdownMenuItem(
                text = { Text("Open with app") },
                leadingIcon = { Icon(Icons.Rounded.OpenInNew, null) },
                onClick = onOpenExternally,
            )
            DropdownMenuItem(
                text = { Text("Download") },
                leadingIcon = { Icon(Icons.Rounded.Download, null) },
                onClick = onDownload,
            )
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        DropdownMenuItem(
            text = { Text("Rename") },
            leadingIcon = { Icon(Icons.Rounded.Edit, null) },
            onClick = onRename,
            enabled = canWrite,
        )
        DropdownMenuItem(
            text = { Text("Delete", color = Rose) },
            leadingIcon = { Icon(Icons.Rounded.Delete, null, tint = Rose) },
            onClick = onDelete,
            enabled = canWrite,
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun FileRow(
    entry: VaultEntry,
    canWrite: Boolean,
    menuOpen: Boolean,
    selected: Boolean,
    selectionMode: Boolean,
    onMenuClick: () -> Unit,
    onDismissMenu: () -> Unit,
    onOpen: () -> Unit,
    onToggleSelect: () -> Unit,
    onLongPress: () -> Unit,
    onOpenExternally: () -> Unit,
    onDownload: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = if (selected) {
            MaterialTheme.colorScheme.surfaceVariant
        } else {
            MaterialTheme.colorScheme.surface.copy(alpha = 0.55f)
        },
        border = BorderStroke(
            1.dp,
            MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.75f),
        ),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .combinedClickable(
                    onClick = { if (selectionMode) onToggleSelect() else onOpen() },
                    onLongClick = onLongPress,
                )
                .padding(start = 11.dp, end = 2.dp, top = 9.dp, bottom = 9.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (selectionMode) {
                Checkbox(checked = selected, onCheckedChange = { onToggleSelect() })
                Spacer(Modifier.width(4.dp))
            }
            FileGlyph(entry.kind, 40.dp)
            Spacer(Modifier.width(11.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    entry.name,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(2.dp))
                Text(
                    if (entry.isDir) {
                        "Folder · ${formatRelative(entry.modifiedMs)}"
                    } else {
                        "${formatBytes(entry.size)} · ${formatRelative(entry.modifiedMs)}"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (entry.isDir) {
                Icon(
                    Icons.Rounded.ChevronRight,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f),
                    modifier = Modifier.size(18.dp),
                )
            }
            Box {
                IconButton(onClick = onMenuClick) {
                    Icon(
                        Icons.Rounded.MoreVert,
                        contentDescription = "Actions for ${entry.name}",
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                EntryActionsMenu(
                    entry = entry,
                    canWrite = canWrite,
                    expanded = menuOpen,
                    onDismissMenu = onDismissMenu,
                    onOpen = onOpen,
                    onOpenExternally = onOpenExternally,
                    onDownload = onDownload,
                    onRename = onRename,
                    onDelete = onDelete,
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun FileCard(
    entry: VaultEntry,
    canWrite: Boolean,
    menuOpen: Boolean,
    selected: Boolean,
    selectionMode: Boolean,
    onMenuClick: () -> Unit,
    onDismissMenu: () -> Unit,
    onOpen: () -> Unit,
    onToggleSelect: () -> Unit,
    onLongPress: () -> Unit,
    onOpenExternally: () -> Unit,
    onDownload: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = if (selected) {
            MaterialTheme.colorScheme.surfaceVariant
        } else {
            MaterialTheme.colorScheme.surface.copy(alpha = 0.55f)
        },
        border = BorderStroke(
            1.dp,
            MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.75f),
        ),
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .combinedClickable(
                    onClick = { if (selectionMode) onToggleSelect() else onOpen() },
                    onLongClick = onLongPress,
                )
                .padding(12.dp),
        ) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.Top,
            ) {
                FileGlyph(entry.kind, 48.dp)
                Spacer(Modifier.weight(1f))
                if (selectionMode) {
                    Checkbox(checked = selected, onCheckedChange = { onToggleSelect() })
                } else {
                    Box {
                        IconButton(onClick = onMenuClick) {
                            Icon(
                                Icons.Rounded.MoreVert,
                                contentDescription = "Actions for ${entry.name}",
                                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        EntryActionsMenu(
                            entry = entry,
                            canWrite = canWrite,
                            expanded = menuOpen,
                            onDismissMenu = onDismissMenu,
                            onOpen = onOpen,
                            onOpenExternally = onOpenExternally,
                            onDownload = onDownload,
                            onRename = onRename,
                            onDelete = onDelete,
                        )
                    }
                }
            }
            Spacer(Modifier.height(10.dp))
            Text(
                entry.name,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(2.dp))
            Text(
                if (entry.isDir) {
                    "Folder · ${formatRelative(entry.modifiedMs)}"
                } else {
                    "${formatBytes(entry.size)} · ${formatRelative(entry.modifiedMs)}"
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun LoadingBlock() {
    Column(
        Modifier
            .fillMaxWidth()
            .padding(vertical = 54.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        CircularProgressIndicator(
            color = Teal,
            strokeWidth = 2.5.dp,
            modifier = Modifier.size(26.dp),
        )
        Spacer(Modifier.height(12.dp))
        Text(
            "Reading the vault…",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun EmptyState(searching: Boolean, canWrite: Boolean) {
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 24.dp, vertical = 46.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            Modifier
                .size(64.dp)
                .background(
                    MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.55f),
                    RoundedCornerShape(20.dp),
                ),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                if (searching) Icons.Rounded.Search else Icons.Rounded.Folder,
                contentDescription = null,
                tint = if (searching) Teal else MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(28.dp),
            )
        }
        Spacer(Modifier.height(16.dp))
        Text(
            if (searching) "No matches" else "This folder is empty",
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
        )
        Spacer(Modifier.height(6.dp))
        Text(
            if (searching) {
                "Try a different search term or navigate back to the vault root."
            } else if (canWrite) {
                "Use the Upload button to add files from this phone, or drag files onto the web interface."
            } else {
                "Nothing has been stored here yet."
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun ActivityTab(state: AppUiState, onRefresh: () -> Unit) {
    Column(
        Modifier
            .fillMaxSize()
            .padding(horizontal = 16.dp),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(top = 4.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text("Activity", style = MaterialTheme.typography.headlineSmall)
                Text(
                    "Live audit trail from the server",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            IconButton(onClick = onRefresh) {
                Icon(
                    Icons.Rounded.Refresh,
                    contentDescription = "Refresh activity",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (state.logsLoading && state.logs.isEmpty()) {
            LoadingBlock()
        } else if (state.logs.isEmpty()) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(vertical = 60.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(
                    Icons.Rounded.History,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(34.dp),
                )
                Spacer(Modifier.height(12.dp))
                Text(
                    "No activity recorded yet",
                    style = MaterialTheme.typography.titleMedium,
                )
                Text(
                    "Requests will appear here as you browse.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f),
                contentPadding = PaddingValues(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(state.logs, key = { it.id }) { entry -> LogRow(entry) }
            }
        }
    }
}

@Composable
private fun LogRow(entry: LogEntry) {
    val tone = when (entry.level) {
        "warn" -> Amber
        "error" -> Rose
        "security" -> Violet
        else -> Teal
    }
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.50f))
            .border(
                1.dp,
                MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.65f),
                RoundedCornerShape(14.dp),
            )
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Box(
            Modifier
                .padding(top = 5.dp)
                .size(7.dp)
                .clip(CircleShape)
                .background(tone),
        )
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    entry.method.ifBlank { "EVENT" },
                    // A11y (W9-C): was hard-coded 10.5sp; use the 11sp token.
                    style = MaterialTheme.typography.labelSmall,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    color = tone,
                )
                Spacer(Modifier.width(7.dp))
                Text(
                    entry.path.ifBlank { entry.category },
                    style = MaterialTheme.typography.bodySmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
            Spacer(Modifier.height(2.dp))
            Text(
                listOf(
                    entry.category,
                    entry.ip,
                    if (entry.status > 0) "${entry.status}" else "",
                    if (entry.latencyMs > 0) "${entry.latencyMs.toInt()} ms" else "",
                ).filter { it.isNotBlank() }.joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (entry.detail.isNotBlank()) {
                Spacer(Modifier.height(2.dp))
                Text(
                    entry.detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.8f),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            formatClock(entry.timestamp),
            // A11y (W9-C): was hard-coded 10sp; use the 11sp token. The
            // detail line below it (category · IP · status · latency) was
            // already bodySmall, so no change was needed there.
            style = MaterialTheme.typography.labelSmall,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun SettingsTab(
    state: AppUiState,
    themeMode: ThemeMode,
    onThemeMode: (ThemeMode) -> Unit,
    onRefreshInfo: () -> Unit,
    onLogout: () -> Unit,
) {
    val info = state.info
    Column(
        Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp),
    ) {
        Spacer(Modifier.height(4.dp))
        Text("Settings", style = MaterialTheme.typography.headlineSmall)
        Text(
            "Connection, security and this device",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(16.dp))

        GlassCard(padding = 16.dp) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Server", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.weight(1f))
                ModePill(
                    modeLabel(info?.mode ?: "balanced"),
                    modeTone(info?.mode ?: "balanced"),
                )
            }
            Spacer(Modifier.height(14.dp))
            KeyValueRow("Address", state.serverUrl)
            Spacer(Modifier.height(9.dp))
            KeyValueRow("Hostname", info?.hostname ?: "—")
            Spacer(Modifier.height(9.dp))
            KeyValueRow("Vault root", info?.rootName ?: "—")
            Spacer(Modifier.height(9.dp))
            KeyValueRow("Version", "AegisLAN ${info?.version ?: "1.0.0"}")
            Spacer(Modifier.height(9.dp))
            KeyValueRow(
                "Upload limit",
                info?.uploadLimit?.let(::formatBytes) ?: "—",
            )
            Spacer(Modifier.height(9.dp))
            KeyValueRow(
                "Session",
                if (state.token != null) "Encrypted in Android Keystore" else "Open vault (no token)",
            )
            if (!info?.urls.isNullOrEmpty()) {
                Spacer(Modifier.height(13.dp))
                Text(
                    "LAN ADDRESSES",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(6.dp))
                SelectionContainer {
                    Text(
                        info?.urls.orEmpty().joinToString("\n"),
                        style = MaterialTheme.typography.bodySmall,
                        color = Cyan,
                        fontFamily = FontFamily.Monospace,
                    )
                }
            }
            Spacer(Modifier.height(13.dp))
            OutlinedButton(
                onClick = onRefreshInfo,
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(14.dp),
            ) {
                Icon(Icons.Rounded.Refresh, null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(7.dp))
                Text("Refresh server info")
            }
        }

        Spacer(Modifier.height(14.dp))
        GlassCard(padding = 16.dp) {
            Text("Appearance", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(12.dp))
            Text(
                "Theme",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(8.dp))
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                ThemeMode.values().forEach { mode ->
                    val isSelected = mode == themeMode
                    Surface(
                        onClick = { onThemeMode(mode) },
                        modifier = Modifier.weight(1f),
                        shape = RoundedCornerShape(12.dp),
                        color = if (isSelected) {
                            Teal.copy(alpha = 0.15f)
                        } else {
                            MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f)
                        },
                        border = BorderStroke(
                            1.dp,
                            if (isSelected) Teal else MaterialTheme.colorScheme.outlineVariant,
                        ),
                    ) {
                        Text(
                            mode.name.lowercase().replaceFirstChar { it.uppercase() },
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                            color = if (isSelected) Teal else MaterialTheme.colorScheme.onSurface,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 10.dp),
                            textAlign = TextAlign.Center,
                        )
                    }
                }
            }
        }

        Spacer(Modifier.height(14.dp))
        GlassCard(padding = 16.dp) {
            Text("Downloads", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(12.dp))
            KeyValueRow("Folder", "Download/AegisLan")
            Spacer(Modifier.height(9.dp))
            KeyValueRow(
                "Completed",
                state.downloads.count { it.status == DownloadStatus.DONE }.toString(),
            )
        }

        Spacer(Modifier.height(14.dp))
        GlassCard(padding = 16.dp) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Rounded.Shield, null, tint = Teal, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("Security model", style = MaterialTheme.typography.titleMedium)
            }
            Spacer(Modifier.height(12.dp))
            SecurityNote("The vault root is fixed at launch. Paths cannot escape it.")
            SecurityNote("Symlinks, dotfiles and traversal sequences are refused at the filesystem layer.")
            SecurityNote("PIN attempts are rate-limited per client address.")
            SecurityNote("Writes require a session token, a CSRF header and a same-origin check.")
            SecurityNote("Traffic is HTTP on your LAN. Pair only on Wi-Fi you trust.")
        }

        Spacer(Modifier.height(14.dp))
        OutlinedButton(
            onClick = onLogout,
            modifier = Modifier
                .fillMaxWidth()
                .height(50.dp),
            shape = RoundedCornerShape(15.dp),
            border = BorderStroke(1.dp, Rose.copy(alpha = 0.45f)),
            colors = ButtonDefaults.outlinedButtonColors(contentColor = Rose),
        ) {
            Icon(Icons.Rounded.Logout, null, modifier = Modifier.size(17.dp))
            Spacer(Modifier.width(8.dp))
            Text("Disconnect & forget token")
        }
        Spacer(Modifier.height(16.dp))
        Text(
            "AegisLAN 1.0.0 · C++23 server · Jetpack Compose client",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.height(90.dp))
    }
}

@Composable
private fun SecurityNote(text: String) {
    Row(Modifier.padding(vertical = 4.dp), verticalAlignment = Alignment.Top) {
        Box(
            Modifier
                .padding(top = 5.dp)
                .size(5.dp)
                .clip(CircleShape)
                .background(Teal),
        )
        Spacer(Modifier.width(9.dp))
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun PreviewDialog(state: AppUiState, viewModel: AegisViewModel) {
    val preview = state.preview ?: return
    val entry = preview.entry

    Dialog(
        onDismissRequest = viewModel::closePreview,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            modifier = Modifier
                .fillMaxWidth()
                .padding(18.dp),
            shape = RoundedCornerShape(26.dp),
            color = MaterialTheme.colorScheme.surface,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        ) {
            Column(Modifier.padding(18.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    FileGlyph(entry.kind, 38.dp)
                    Spacer(Modifier.width(11.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            entry.name,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            "${formatBytes(entry.size)} · ${formatRelative(entry.modifiedMs)}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    IconButton(onClick = viewModel::closePreview) {
                        Icon(Icons.Rounded.Close, contentDescription = "Close preview")
                    }
                }

                Spacer(Modifier.height(14.dp))
                when (entry.kind) {
                    "image" -> ImagePreview(entry, state.token, viewModel)
                    "text", "code" -> TextPreview(preview)
                    else -> ExternalPreview(entry, viewModel)
                }

                Spacer(Modifier.height(14.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedButton(
                        onClick = { viewModel.openExternally(entry) },
                        modifier = Modifier
                            .weight(1f)
                            .height(46.dp),
                        shape = RoundedCornerShape(14.dp),
                    ) {
                        Icon(Icons.Rounded.OpenInNew, null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(7.dp))
                        Text("Open with app", maxLines = 1)
                    }
                    Button(
                        onClick = viewModel::closePreview,
                        modifier = Modifier
                            .weight(1f)
                            .height(46.dp),
                        shape = RoundedCornerShape(14.dp),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = Teal,
                            contentColor = Color(0xFF03110F),
                        ),
                    ) {
                        Text("Done")
                    }
                }
            }
        }
    }
}

@Composable
private fun ImagePreview(entry: VaultEntry, token: String?, viewModel: AegisViewModel) {
    val url = viewModel.fileUrl(entry.path)
    if (url == null) {
        ExternalPreview(entry, viewModel)
        return
    }
    val builder = ImageRequest.Builder(LocalContext.current)
        .data(url)
        .crossfade(true)
    token?.takeIf { it.isNotBlank() }?.let { builder.addHeader("Authorization", "Bearer $it") }
    AsyncImage(
        model = builder.build(),
        contentDescription = entry.name,
        contentScale = ContentScale.Fit,
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(max = 380.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(Color.Black.copy(alpha = 0.22f)),
    )
}

@Composable
private fun TextPreview(preview: PreviewState) {
    if (preview.loading) {
        Box(
            Modifier
                .fillMaxWidth()
                .height(140.dp),
            contentAlignment = Alignment.Center,
        ) {
            CircularProgressIndicator(color = Teal, strokeWidth = 2.dp, modifier = Modifier.size(24.dp))
        }
        return
    }
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(max = 360.dp),
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.45f),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(12.dp),
        ) {
            Text(
                preview.text ?: "No preview available.",
                fontFamily = FontFamily.Monospace,
                fontSize = 12.sp,
                lineHeight = 18.sp,
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}

@Composable
private fun ExternalPreview(entry: VaultEntry, viewModel: AegisViewModel) {
    Column(
        Modifier
            .fillMaxWidth()
            .background(
                MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.35f),
                RoundedCornerShape(16.dp),
            )
            .padding(vertical = 26.dp, horizontal = 18.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        FileGlyph(entry.kind, 54.dp)
        Spacer(Modifier.height(12.dp))
        Text(
            if (entry.kind == "pdf") "PDF preview opens in your PDF viewer" else "This file opens in another app",
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Spacer(Modifier.height(4.dp))
        Text(
            "AegisLAN saves it to Download/AegisLan on this phone, then hands it to Android.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(12.dp))
        OutlinedButton(
            onClick = { viewModel.openExternally(entry) },
            shape = RoundedCornerShape(13.dp),
        ) {
            Icon(Icons.Rounded.Download, null, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(7.dp))
            Text("Download & open")
        }
    }
}

@Composable
private fun NameDialog(
    title: String,
    label: String,
    initial: String,
    confirm: String,
    onDismiss: () -> Unit,
    onSubmit: (String) -> Unit,
) {
    var value by remember(initial) { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = { value = it },
                label = { Text(label) },
                singleLine = true,
                shape = RoundedCornerShape(14.dp),
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = {
            TextButton(
                onClick = { onSubmit(value.trim()) },
                enabled = value.isNotBlank(),
            ) {
                Text(confirm)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
        shape = RoundedCornerShape(22.dp),
    )
}

@Composable
private fun navColors() = NavigationBarItemDefaults.colors(
    selectedIconColor = Teal,
    selectedTextColor = Teal,
    indicatorColor = Teal.copy(alpha = 0.12f),
    unselectedIconColor = MaterialTheme.colorScheme.onSurfaceVariant,
    unselectedTextColor = MaterialTheme.colorScheme.onSurfaceVariant,
)

@Composable
private fun searchColors() = OutlinedTextFieldDefaults.colors(
    focusedBorderColor = Teal,
    unfocusedBorderColor = MaterialTheme.colorScheme.outlineVariant,
    focusedContainerColor = MaterialTheme.colorScheme.surface.copy(alpha = 0.45f),
    unfocusedContainerColor = MaterialTheme.colorScheme.surface.copy(alpha = 0.35f),
    cursorColor = Teal,
)
