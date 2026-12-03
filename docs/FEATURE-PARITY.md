# AegisLAN Feature Parity — Web vs Android

Built from the current code at W8 (web after the W6 redesign, Android after
the W7 redesign). Every cell names the file/function that proves it; every
"No" / "Partial" below was verified in the source, not assumed.

Legend: **Yes** = fully present · **Partial** = present with a real
limitation · **No** = absent.

| Feature | Web (`server/web/app.js` unless noted) | Android (`android/app/src/main/java/com/aegislan/app/` unless noted) | Notes |
| --- | --- | --- | --- |
| Browse | Yes — `navigate()` / `openEntry()` render list + grid from `GET /api/list` | Yes — `AegisViewModel.open()` / `loadDirectory()`, `FilesTab` in `ui/screens/VaultScreen.kt` | Same API, same folder-first ordering. |
| Search | Yes — `search()` against `GET /api/search`, recursive | Yes — `AegisViewModel.search()` + `ApiClient.search()` | Both search below the current path. |
| Sort | Yes — `sortedEntries()` (name/size/date/type, asc/desc), choice persisted in `localStorage` (`saveSort()`) | Yes — `sortKey`/`sortAsc` comparator in `FilesTab` (`VaultScreen.kt`), kept in `rememberSaveable` only | Android sort choice does not survive an app restart; web's does. Minor, see gaps. |
| Upload | Yes — `uploadFiles()` / `uploadFile()` (XHR with progress, multi-file) | Yes — `AegisViewModel.upload(uris)` with `UploadsCard` progress and `clearFinishedUploads()` | Both stream to the same atomic-upload endpoint. |
| Download (persistent) | Partial — `download()` is a plain anchor to `/api/file?…&download=1`; the browser's download manager owns destination and record, nothing persists in-app | Yes — `AegisViewModel.download()` → `data/Downloads.kt` `DownloadStore`, saved to public `Download/AegisLan` via MediaStore | The headline W4 fix exists only on Android; web relies on the browser by design. |
| Rename | Yes — `openRename()` → `POST /api/rename` (gated on `can_write`) | Yes — `AegisViewModel.renameEntry()` from `EntryActionsMenu` (enabled by `canWrite`) | Both now get `409 ALREADY_EXISTS` on a name clash (W8). |
| Delete | Yes — `openDelete()`, plus bulk delete in the selection bar | Yes — `AegisViewModel.deleteEntry()` from `EntryActionsMenu`, plus bulk delete | Both require the server's `confirm=1` semantics via the API client layer. |
| Mkdir | Yes — `openNewFolder()` → `POST /api/mkdir` | Yes — `AegisViewModel.createFolder()` | — |
| Preview | Yes — `openPreview()` renders image, video, audio, PDF (iframe) and text/code inline | Partial — `PreviewDialog` (`VaultScreen.kt`) renders only image (`ImagePreview`) and text/code (`TextPreview`) inline; every other kind goes to `ExternalPreview` ("opens in another app") | Android delegates video/audio/PDF to external apps; web plays them in-page. |
| Share | No — no share code exists in `app.js` (no `navigator.share`, no share menu item); the only copy action is the server URL in `openQr()` | Partial — `AegisViewModel.shareDownloaded()` (`Intent.ACTION_SEND` chooser) exists only for completed downloads (`DownloadRow`); `EntryActionsMenu` for vault entries has no Share item | Android can share a file only after downloading it; web cannot share files at all. |
| Open-with | No — no OS app chooser; a file opens in the preview modal or is downloaded (`download()`) | Yes — `AegisViewModel.openExternally()` (download-and-open, `Intent.ACTION_VIEW` in `openDownloaded()`) and "Open with app" in `EntryActionsMenu` | Browser sandbox has no equivalent of Android's intent chooser. |
| Multi-select | Yes — checkbox + long-press selection, `setSelected()` / `state.selected` | Yes — `selected` set in `FilesTab`, long-press `toggleSelected()`, Back clears selection | Both added in the W6/W7 redesigns. |
| Bulk actions | Yes — selection bar: `downloadSelected()` (files only, folders skipped) and `openDeleteSelected()` | Yes — selection bar in `FilesTab`: bulk download (files only) and bulk delete with one confirm dialog | Same shape on both clients. |
| QR pairing | Partial — `openQr()` displays a QR (`/api/qr.svg`): a one-time pairing payload when the web session is unlocked (v2.2.2; URL-only before unlock), and the web UI itself pairs by PIN only; it cannot scan a QR or redeem a pairing ticket (no ticket code in `app.js`) | Yes — `ScannerScreen` + `data/Pairing.kt` parse the `aegislan://pair?v=1` payload, `connectWithTicket()` redeems it via `POST /api/pair`, with the legacy URL-only fallback | Display side is web, scan/redeem side is Android — complementary, not duplicated. |
| PIN auth | Yes — `openAuth()` → `POST /api/auth`, token/cookie session | Yes — `AegisViewModel.connect()` / `unlock()`, `ApiClient.authenticate()`, token in `TokenStore` (Keystore) | PIN remains the fallback on both when QR pairing fails. |
| LAN discovery | No — no discovery code in `app.js`; a browser page has no UDP access and is already being served by the server it would discover | Yes — `data/LanDiscovery.kt` `discover()` (UDP broadcast) + the Discover button in `ConnectScreen.kt` | Web reaches the server by URL/QR; Android can also find it blind on the LAN. |
| Activity logs | Yes — Activity view, `loadLogs()` → `GET /api/logs`, auto-refresh while visible (`startLogTimer()`) | Yes — `ActivityTab` (`VaultScreen.kt`), `AegisViewModel.loadLogs()` → `ApiClient.logs()` | Same endpoint and entry shape. |
| Connection state / offline | Yes — `probeHealth()` health monitor with backoff, `setConnection()` states (online/checking/offline), offline banner, stale-content marking (`updateStaleUI()`), auto-reconnect refresh (`onReconnected()`) | Yes — `data/Connectivity.kt` `ConnectionState` + health monitor in `AegisViewModel`, `ConnectionBanner`, `stale` flag in `AppUiState`, `reconnectNow()` | Both keep the last listing on screen, flagged stale, instead of blanking it. |
| Downloads history | No — `download()` is fire-and-forget; there is no downloads list, state or view anywhere in `app.js` / `index.html` | Partial — dedicated Downloads tab (`DownloadsTab`, cancel/retry/open/share per item), but the list is `AppUiState.downloads`, built in memory for this session only; it is not rebuilt from `Download/AegisLan` after an app restart | The downloaded *files* persist on Android; the in-app *history* does not. Web has neither in-app. |
| Settings (theme) | Partial — a theme toggle only: `applyTheme()` flips light/dark, persisted as `localStorage` `aegislan.theme`; there is no settings view | Yes — `SettingsTab` with an Appearance card: `ThemeMode` (system/light/dark) via `AegisViewModel.setThemeMode()`, persisted in UI prefs, alongside server/downloads/security cards | Web's only setting is the theme; Android's settings tab is the superset. |
| Server info | Yes — `openServerInfo()` modal (mode, addresses, uptime, upload limit, version) from `GET /api/info` | Yes — Server card in `SettingsTab` (address, hostname, vault root, version, upload limit, session) + `refreshInfo()`, and `SummaryCard` on the Files tab | Same `/api/info` source. |

## Remaining gaps (accepted)

- **Web has no persistent downloads or download history.** Accepted:
  a browser app cannot write to a managed folder or keep a download
  ledger the way the Android `DownloadStore` does; the browser's own
  download manager is the history. Nothing is queued to change this.
- **Web has no LAN discovery, share, or open-with.** Accepted: all three
  are platform capabilities the browser sandbox does not expose (no UDP,
  no intent chooser); the web client's substitutes are the displayed QR /
  copyable URL (`openQr()`) and download-as-handoff (`download()`).
- **Web QR support is display-only.** Accepted: the desktop browser has
  no in-app scanning flow, and PIN entry (`openAuth()`) covers pairing
  into the web UI itself; scanning and ticket redemption live on Android,
  which is the device that gets carried to the server.
- **Android preview is narrower than web preview.** Accepted for now:
  video, audio and PDF hand off to the user's installed apps via
  `ExternalPreview` / `openExternally()` after a persistent download,
  which also leaves them a local copy. Inline playback on Android is
  queued behind that working path, not blocking parity of access.
- **Android share works only on completed downloads.** Accepted: a vault
  file is not a local file, and Android share intents need a local
  `content://` URI — the persistent download is what creates one
  (`shareDownloaded()`), so share-after-download is the correct order,
  not a missing step.
- **Android downloads history and sort choice are session-scoped.**
  Accepted: the downloaded files themselves persist in the public
  `Download/AegisLan` folder, visible to any file manager, so losing the
  in-app list (or the sort order) on restart loses no data. Persisting
  either is a small future polish item, not a correctness gap.
