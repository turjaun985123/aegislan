# Running the AegisLAN server on Android (arm64)

The `aegislan-android-server-arm64.tar.gz` release asset contains the full
AegisLAN server — the same Rust binary as the desktop builds, web UI
embedded — compiled with the Android NDK for 64-bit ARM Android devices
(API 26+, i.e. Android 8.0 and newer). It is a command-line executable,
not an APK: you run it from a shell on the phone.

## Termux

```sh
pkg install tar
tar -xzf aegislan-android-server-arm64.tar.gz
mkdir -p ~/vault && cd ~/vault   # or any folder you want to share
~/aegislan-android-arm64 --root .
```

Then open the printed address (or scan the terminal QR code) from another
device on the same Wi-Fi, exactly like the desktop server.

Notes:

- Termux can only share folders it can read — its home directory and,
  after `termux-setup-storage`, the shared storage folders.
- The binary is a Rust executable linked only against Android's system
  libraries (libc/libdl/libm via `/system/bin/linker64`), so there is
  nothing else to install.
- Keep the phone awake / Termux session alive while serving; Android may
  suspend background apps. A Termux wake-lock (`termux-wake-lock`) helps.

## adb shell

```sh
adb push aegislan-android-arm64 /data/local/tmp/
adb shell chmod +x /data/local/tmp/aegislan-android-arm64
adb shell "cd /data/local/tmp && ./aegislan-android-arm64 --root ."
```

## Verifying the download

Compare the SHA-256 of the tarball with the `SHA256SUMS` file attached to
the same GitHub release.
