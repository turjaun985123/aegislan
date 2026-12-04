# Migration v2.3.0 — the server becomes Rust

**Status: SHIPPED as v2.3.0.** The Windows blocker described below
was resolved by the Rust Windows backend (see "Windows backend"
below); the full CI matrix is green on the `v2.3.0-prep` branch
(head `b1d07d9`, run **47246221762** — all six jobs), `v2.3.0-prep`
was merged to `main`, and the release was tagged `v2.3.0` with the
same asset set as v2.2.3.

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

## CI evidence (branch `v2.3.0-prep`)

Early rounds — run **47239199953** (head `3ab1828`) and run
**47237904453** (first round): Linux x86_64 ✅ (46 tests ok,
`AegisLAN 2.3.0`, integration probe passed), Linux arm64 ✅
(AArch64 ELF), macOS arm64 ✅ after two spelling fixes (Mach-O
arm64), Android-NDK arm64 ✅ (AArch64 ELF, interpreter
`/system/bin/linker64`, NEEDED only libdl/libc); Windows ❌ 176
compile errors (the blocker below); Android app ❌ Maven Central
HTTP 429 in both rounds (rate limit at Gradle configuration time,
before any project code compiled — not a code failure).

Final round — run **47246221762** (head `b1d07d9`): **all six jobs
✅**, including the Windows job (53 tests in the full suite, the 7
Windows escape tests re-run in a dedicated step, PE32+ header proof,
and the black-box integration probe — 60 checks — passed against
the Windows exe) and the Android app job (the 429 had cleared; APK
manifests read back from the job artifact: 2.3.0 / 1008·2008·3008,
APK Signature Scheme v2 block present in all three).

## Windows backend (the former blocker)

The Rust port was Unix-only: the VFS is built on the dirfd/`openat`
chain, the socket layer on `poll` and raw fds, interface
enumeration on `getifaddrs` — none of which exist for the Windows
target (176 compile errors). The backend that resolved it mirrors
the archived C++ v2.2.0 port's invariants:

- `server-rs/src/plat.rs` — the platform seam (the counterpart of
  `legacy-cpp/src/plat_compat.hpp`): unified handle word, WSAPoll,
  a loopback-socket-pair wake channel, ReadFile+send streaming in
  place of sendfile, ReadFile+OVERLAPPED in place of pread, the
  WSA→errno mapping, and a `SetConsoleCtrlHandler` that signals the
  wake channel (the signalfd counterpart).
- `server-rs/src/vfs/backend_win.rs` — the NT VFS: every component
  opened with NtCreateFile relative to the parent directory HANDLE
  with FILE_OPEN_REPARSE_POINT, the opened handle's reparse tag
  checked before use, enumeration via NtQueryDirectoryFile,
  handle-relative rename/delete. `backend_unix.rs` keeps the POSIX
  implementation byte-identical; shared validation/MIME/census
  stays in `vfs.rs`.
- `netutil.rs` — GetAdaptersAddresses enumeration; CSPRNG is
  BCryptGenRandom via the `getrandom` crate, fail-closed as
  everywhere.
- Confinement evidence, on the Windows runner:
  `tests/vfs_windows_tests.rs` ports the C++ Windows cases — file
  symlink, directory symlink, junction (including as an
  intermediate component), delete-tree-with-junction refused
  atomically, upload onto a symlink target, Bengali/Unicode
  filename round-trip — all created for real (creation
  hard-asserted) and refused. The black-box integration probe also
  runs against the Windows binary in the same job.

## How to build the Rust server

```bash
cd server-rs
cargo build --release   # binary: target/release/aegislan
cargo test --release
AEGISLAN_BIN=$PWD/target/release/aegislan bash ../legacy-cpp/tests/integration.sh
```

To build the archived C++ server, check out the `cpp-final` branch
(or tag `v2.2.3`) and use its `server/` tree as before.
