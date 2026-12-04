# Migration v2.3.0 — the server becomes Rust

**Status: PREPARED, NOT SHIPPED.** Everything below is implemented and
CI-verified on the `v2.3.0-prep` branch — except the Windows target,
which is a hard blocker (see "Blocker" below). `main` still ships the
C++ server at v2.2.3 until the blocker is resolved; nothing was merged
or tagged.

## What changes

- The server implementation is now the Rust one in `server-rs/`
  (developed on the `rust-server` branch; full parity 43/43 against the
  C++ server, proven with the C++ project's own black-box harness;
  benchmarked even with the C++ server — `server-rs/BENCHMARK.md`).
- The C++ tree moved to `legacy-cpp/` (git history preserved). It is
  no longer built by CI. The last buildable C++ state is kept on the
  **`cpp-final`** branch and the **`v2.2.3`** tag.
- The web UI moved from `server/web/` to top-level `web/` — it is the
  live asset source the Rust server embeds (`include_bytes!`).
- Behaviour is unchanged: same API, same pairing/PIN semantics, same
  startup behaviour (census off the boot path), same web UI bytes.
  PIN/login/startup semantics frozen at v2.2.2/v2.2.3 were not touched.
- Versions: server `AegisLAN 2.3.0`; Android versionName 2.3.0, base
  versionCode 8 (ABI codes 1008/2008/3008).
- CI (`.github/workflows/ci.yml`) is Rust-first: Linux x86_64 (build +
  `cargo test` + web-asset registry guard + the black-box harness as
  the server gate), Linux arm64, macOS arm64, Android-NDK arm64
  (cargo + NDK r27 clang), Windows x86_64, and the unchanged Android
  app job. Release asset names and in-archive binary names are
  identical to v2.2.3, so `install.sh` needs no change.
- The Rust sources were Linux-only as ported; v2.3.0 adds small
  cfg-gated macOS/Android equivalents for the Linux spellings (errno
  cell, `renameatx_np`, `F_FULLFSYNC`, accept/pipe/socket flag shims,
  BSD `sendfile`, sigwait self-pipe, `S_IF*`/`ifa_dstaddr` spellings).
  Linux behaviour is byte-identical.

## CI evidence (branch `v2.3.0-prep`, head `3ab1828`)

Run **47239199953** (final head) and run **47237904453** (first round):

| Job | 47237904453 | 47239199953 |
| --- | --- | --- |
| Server (Rust, Linux x86_64) | ✅ | ✅ — 46 tests ok, `AegisLAN 2.3.0`, integration probe passed |
| Server (Rust, Linux arm64) | ✅ | ✅ — AArch64 ELF, version 2.3.0 |
| Server (Rust, macOS arm64) | ❌ two spelling classes (fixed in `3ab1828`) | ✅ — Mach-O 64-bit arm64, tests ok, version 2.3.0 |
| Server (Rust, Android NDK arm64) | ✅ | ✅ — AArch64 ELF, interpreter `/system/bin/linker64`, NEEDED only libdl/libc |
| Server (Rust, Windows x86_64) | ❌ 176 compile errors | ❌ (blocker — see below) |
| Android (Kotlin/Compose) | ❌ Maven Central 429 | ❌ Maven Central 429 (see below) |

## Blocker — no Rust Windows backend

The Rust server cannot compile for Windows at all today: the CI job
fails with **176 errors** (`could not compile aegislan-rs (lib) due to
176 previous errors`). This is structural, not a handful of call
sites: every module starts at `std::os::unix` (absent on Windows),
and the VFS is built on the dirfd/`openat` chain (`openat`, `fstatat`,
`unlinkat`, `renameat`, `readdir`/`fdopendir`), the socket layer on
`poll` and raw fds, interface enumeration on `getifaddrs` — none of
which exist in `libc` for the Windows target.

Shipping v2.3.0 therefore needs a real Rust Windows backend first,
mirroring what the C++ required in v2.2.0: a handle-relative VFS
(NtCreateFile with `RootDirectory`, reparse-point refusal — the
symlink **and junction** escape cases must be created-and-refused on
the Windows runner, as the C++ suite proves), a Winsock socket seam,
`GetAdaptersAddresses` enumeration, BCrypt CSPRNG (the `getrandom`
crate covers this), and console-ctrl shutdown. That is a dedicated
port effort, scoped like the C++ one was — it is not folded into this
migration, and no C++ binary will be substituted for the Windows
asset in the meantime.

## Open verification item — Android app job

The Android job failed in both rounds at Gradle *configuration* time:
Maven Central returned **HTTP 429 (Too Many Requests)** for the
Kotlin plugin POMs from the CI runner, before any project code
compiled. The job's inputs changed only in version strings
(versionName 2.3.0, versionCode 8, the Settings footer now reads
"Rust server"). It needs one clean re-run once the rate limit clears;
nothing in the failure implicates the migration changes.

## How to build the Rust server

```bash
cd server-rs
cargo build --release   # binary: target/release/aegislan
cargo test --release
AEGISLAN_BIN=$PWD/target/release/aegislan bash ../legacy-cpp/tests/integration.sh
```

To build the archived C++ server, check out the `cpp-final` branch
(or tag `v2.2.3`) and use its `server/` tree as before.
