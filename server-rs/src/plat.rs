//! Platform seam — the Rust counterpart of the C++ `plat_compat.hpp`.
//!
//! Everything OS-specific that more than one module needs lives here:
//!   * `RawFd` — an OS handle word: a POSIX fd (`i32`) on Unix; on
//!     Windows the bit pattern of a `HANDLE` or a `SOCKET` in an
//!     `isize`. Both platforms use -1 as the invalid value
//!     (INVALID_HANDLE_VALUE and INVALID_SOCKET are both all-ones), and
//!     the owning module always knows which kind it holds, exactly like
//!     the C++ split between `UniqueFd` (file HANDLE) and
//!     `SocketHandle` (SOCKET).
//!   * `last_socket_error()` — errno on Unix; the WSA error mapped onto
//!     the closest errno constant on Windows (the C++ `sock_errno`
//!     table), so error-handling code reads the same on both.
//!   * `poll_slots()` — poll(2) on Unix, WSAPoll on Windows.
//!   * `WakeChannel` — a pollable one-byte wakeup channel: a
//!     non-blocking pipe on Unix, a loopback TCP socket pair on Windows
//!     (Win32 pipes cannot be polled together with sockets).
//!   * `send_file_range()` — sendfile(2) on Linux/Android, BSD sendfile
//!     on macOS, and the C++ Windows choice: a ReadFile+send streaming
//!     loop (correctness first; never whole-file buffering).
//!   * `file_read_at()` — pread(2) / ReadFile with OVERLAPPED.
//!   * `net_init()`, `stdout_is_tty()`, `local_hms()`, and the Windows
//!     console-control handler that feeds the wake channel.

#[cfg(unix)]
pub type RawFd = std::os::unix::io::RawFd;
#[cfg(windows)]
pub type RawFd = isize;

pub const INVALID_FD: RawFd = -1;

// Errno-shaped codes compared against `last_socket_error()`. On Unix
// these are the real libc constants; on Windows they are the values the
// WSA mapping below produces (POSIX numbering, chosen for familiarity —
// only internal consistency matters).
#[cfg(unix)]
pub const ERR_INTR: i32 = libc::EINTR;
#[cfg(unix)]
pub const ERR_AGAIN: i32 = libc::EAGAIN;
#[cfg(unix)]
pub const ERR_WOULDBLOCK: i32 = libc::EWOULDBLOCK;
#[cfg(unix)]
pub const ERR_EMFILE: i32 = libc::EMFILE;
#[cfg(unix)]
pub const ERR_ENFILE: i32 = libc::ENFILE;
#[cfg(windows)]
pub const ERR_INTR: i32 = 4;
#[cfg(windows)]
pub const ERR_AGAIN: i32 = 11;
#[cfg(windows)]
pub const ERR_WOULDBLOCK: i32 = 11;
#[cfg(windows)]
pub const ERR_EMFILE: i32 = 24;
#[cfg(windows)]
pub const ERR_ENFILE: i32 = 23;
#[cfg(windows)]
pub const ERR_IO: i32 = 5;

#[cfg(unix)]
pub fn last_socket_error() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

#[cfg(windows)]
std::thread_local! {
    static LAST_SOCK_ERR: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

#[cfg(windows)]
fn set_last_socket_error_from_wsa() {
    use windows_sys::Win32::Networking::WinSock::WSAGetLastError;
    let wsa = unsafe { WSAGetLastError() };
    // The C++ sock_errno() mapping, reduced to the codes the shared
    // code compares against (everything else collapses to EIO).
    let mapped = match wsa {
        10035 => ERR_WOULDBLOCK, // WSAEWOULDBLOCK
        10004 => ERR_INTR,       // WSAEINTR
        10024 => ERR_EMFILE,     // WSAEMFILE
        10022 => 22,             // WSAEINVAL
        10013 => 13,             // WSAEACCES
        _ => ERR_IO,
    };
    LAST_SOCK_ERR.with(|c| c.set(mapped));
}

#[cfg(windows)]
fn set_last_socket_error_io() {
    LAST_SOCK_ERR.with(|c| c.set(ERR_IO));
}

#[cfg(windows)]
pub fn last_socket_error() -> i32 {
    LAST_SOCK_ERR.with(|c| c.get())
}

/// Must be called once before any socket use (WSAStartup on Windows;
/// a no-op elsewhere). Returns false only if Winsock is unusable.
pub fn net_init() -> bool {
    #[cfg(unix)]
    {
        true
    }
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        use windows_sys::Win32::Networking::WinSock::{WSAStartup, WSADATA};
        static OK: OnceLock<bool> = OnceLock::new();
        *OK.get_or_init(|| unsafe {
            let mut data: WSADATA = std::mem::zeroed();
            WSAStartup(0x0202, &mut data) == 0
        })
    }
}

// ---------------------------------------------------------------- sockets

#[cfg(unix)]
pub fn close_socket(fd: RawFd) {
    if fd >= 0 {
        unsafe { libc::close(fd) };
    }
}

#[cfg(windows)]
pub fn close_socket(fd: RawFd) {
    if fd != INVALID_FD {
        unsafe {
            windows_sys::Win32::Networking::WinSock::closesocket(fd as windows_sys::Win32::Networking::WinSock::SOCKET);
        }
    }
}

#[cfg(unix)]
pub fn close_file(fd: RawFd) {
    if fd >= 0 {
        unsafe { libc::close(fd) };
    }
}

#[cfg(windows)]
pub fn close_file(fd: RawFd) {
    if fd != INVALID_FD {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(fd as windows_sys::Win32::Foundation::HANDLE);
        }
    }
}

/// One recv(2)/Winsock recv. Returns bytes read (0 = clean EOF) or -1
/// with `last_socket_error()` set.
pub fn socket_recv(fd: RawFd, buf: &mut [u8]) -> isize {
    #[cfg(unix)]
    unsafe {
        libc::recv(
            fd,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len(),
            0,
        ) as isize
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Networking::WinSock::{recv, SOCKET_ERROR};
        let want = buf.len().min(i32::MAX as usize) as i32;
        let n = recv(
            fd as windows_sys::Win32::Networking::WinSock::SOCKET,
            buf.as_mut_ptr(),
            want,
            0,
        );
        if n == SOCKET_ERROR {
            set_last_socket_error_from_wsa();
            -1
        } else {
            n as isize
        }
    }
}

/// One send(2)/Winsock send (MSG_NOSIGNAL on Linux/Android; SIGPIPE
/// does not exist on Windows). Returns bytes sent or -1 with
/// `last_socket_error()` set.
pub fn socket_send(fd: RawFd, buf: &[u8]) -> isize {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::send(
            fd,
            buf.as_ptr() as *const libc::c_void,
            buf.len(),
            libc::MSG_NOSIGNAL,
        ) as isize
    }
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
    unsafe {
        // SIGPIPE is blocked process-wide before any thread spawns (see
        // main), which is the same protection the C++ macOS build used.
        libc::send(fd, buf.as_ptr() as *const libc::c_void, buf.len(), 0) as isize
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Networking::WinSock::{send, SOCKET_ERROR};
        let want = buf.len().min(i32::MAX as usize) as i32;
        let n = send(
            fd as windows_sys::Win32::Networking::WinSock::SOCKET,
            buf.as_ptr(),
            want,
            0,
        );
        if n == SOCKET_ERROR {
            set_last_socket_error_from_wsa();
            -1
        } else {
            n as isize
        }
    }
}

/// accept(2) with close-on-exec on the new socket (accept4 on
/// Linux/Android, accept + fcntl elsewhere on Unix). On Windows a plain
/// accept(): the listener is non-blocking and the caller polls first,
/// mirroring the C++ `accept_cloexec`.
pub fn accept_socket(listener: RawFd) -> RawFd {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::accept4(
            listener,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            libc::SOCK_CLOEXEC,
        )
    }
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
    unsafe {
        let fd = libc::accept(listener, std::ptr::null_mut(), std::ptr::null_mut());
        if fd >= 0 {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        fd
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Networking::WinSock::{accept, INVALID_SOCKET};
        let s = accept(
            listener as windows_sys::Win32::Networking::WinSock::SOCKET,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if s == INVALID_SOCKET {
            set_last_socket_error_from_wsa();
            INVALID_FD
        } else {
            s as RawFd
        }
    }
}

/// One pollable slot; `readable`/`error`/`hangup` are the results.
#[derive(Clone, Copy, Default)]
pub struct PollSlot {
    pub fd: RawFd,
    pub readable: bool,
    pub error: bool,
    pub hangup: bool,
}

/// Poll every slot for readability. Returns >0 ready count, 0 on
/// timeout, -1 on error (`last_socket_error()` describes it).
pub fn poll_slots(slots: &mut [PollSlot], timeout_ms: i32) -> i32 {
    #[cfg(unix)]
    unsafe {
        let mut pfds: Vec<libc::pollfd> = slots
            .iter()
            .map(|s| libc::pollfd {
                fd: s.fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        let rc = libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms);
        if rc > 0 {
            for (slot, pfd) in slots.iter_mut().zip(pfds.iter()) {
                slot.readable = pfd.revents & libc::POLLIN != 0;
                slot.error = pfd.revents & libc::POLLERR != 0;
                slot.hangup = pfd.revents & (libc::POLLHUP | libc::POLLNVAL) != 0;
            }
        }
        rc
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Networking::WinSock::{
            WSAPoll, POLLERR, POLLHUP, POLLRDBAND, POLLRDNORM, WSAPOLLFD,
        };
        if slots.is_empty() {
            return 0;
        }
        let mut raw: Vec<WSAPOLLFD> = slots
            .iter()
            .map(|s| WSAPOLLFD {
                fd: s.fd as windows_sys::Win32::Networking::WinSock::SOCKET,
                events: POLLRDNORM,
                revents: 0,
            })
            .collect();
        let rc = WSAPoll(raw.as_mut_ptr(), raw.len() as u32, timeout_ms);
        if rc > 0 {
            for (slot, pfd) in slots.iter_mut().zip(raw.iter()) {
                slot.readable = pfd.revents & (POLLRDNORM | POLLRDBAND) != 0;
                slot.error = pfd.revents & POLLERR != 0;
                slot.hangup = pfd.revents & POLLHUP != 0;
            }
        } else if rc < 0 {
            set_last_socket_error_from_wsa();
        }
        rc
    }
}

// ------------------------------------------------------------ wake channel

/// A pollable one-byte wakeup channel used to interrupt the accept
/// loop (stop requests, console Ctrl+C). Unix: a non-blocking pipe.
/// Windows: a loopback TCP pair — the only socket-pollable equivalent
/// (the C++ WakeChannel design).
pub struct WakeChannel {
    read: RawFd,
    write: RawFd,
}

/// A clonable signal-only end of a WakeChannel. Sending never blocks
/// and never allocates, so it is safe to call from a Windows console
/// control handler thread.
#[derive(Clone, Copy)]
pub struct WakeSignal {
    write: RawFd,
}

impl WakeSignal {
    pub fn signal(&self) {
        if self.write == INVALID_FD {
            return;
        }
        let b = [1u8; 1];
        #[cfg(unix)]
        unsafe {
            libc::write(self.write, b.as_ptr() as *const libc::c_void, 1);
        }
        #[cfg(windows)]
        {
            socket_send(self.write, &b);
        }
    }
}

impl WakeChannel {
    pub fn empty() -> WakeChannel {
        WakeChannel {
            read: INVALID_FD,
            write: INVALID_FD,
        }
    }

    pub fn create() -> Option<WakeChannel> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        unsafe {
            let mut fds = [0 as RawFd; 2];
            if libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) != 0 {
                return None;
            }
            return Some(WakeChannel {
                read: fds[0],
                write: fds[1],
            });
        }
        #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
        unsafe {
            let mut fds = [0 as RawFd; 2];
            if libc::pipe(fds.as_mut_ptr()) != 0 {
                return None;
            }
            for &fd in fds.iter() {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                let fl = libc::fcntl(fd, libc::F_GETFL);
                if fl >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
                }
            }
            return Some(WakeChannel {
                read: fds[0],
                write: fds[1],
            });
        }
        #[cfg(windows)]
        {
            return win_wake_create();
        }
        #[allow(unreachable_code)]
        None
    }

    pub fn read_fd(&self) -> RawFd {
        self.read
    }

    pub fn signal_handle(&self) -> WakeSignal {
        WakeSignal { write: self.write }
    }

    pub fn signal(&self) {
        self.signal_handle().signal();
    }

    /// Consume pending wake bytes (non-blocking on both platforms).
    pub fn drain(&self) {
        if self.read == INVALID_FD {
            return;
        }
        let mut buf = [0u8; 64];
        #[cfg(unix)]
        unsafe {
            libc::read(self.read, buf.as_mut_ptr() as *mut libc::c_void, buf.len());
        }
        #[cfg(windows)]
        loop {
            if socket_recv(self.read, &mut buf) <= 0 {
                break;
            }
        }
    }

    pub fn close(&mut self) {
        if self.read != INVALID_FD {
            close_chan_end(self.read);
            self.read = INVALID_FD;
        }
        if self.write != INVALID_FD {
            close_chan_end(self.write);
            self.write = INVALID_FD;
        }
    }
}

fn close_chan_end(fd: RawFd) {
    #[cfg(unix)]
    close_file(fd);
    #[cfg(windows)]
    close_socket(fd);
}

#[cfg(windows)]
fn win_wake_create() -> Option<WakeChannel> {
    use std::os::windows::io::IntoRawSocket;
    if !net_init() {
        return None;
    }
    // The C++ WakeChannel design (listener on an ephemeral loopback
    // port, one connection, then the listener goes away), built on
    // std::net so the pair comes up without hand-rolled Winsock
    // calls; the raw SOCKETs are extracted and owned by the channel.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let addr = listener.local_addr().ok()?;
    let client = std::net::TcpStream::connect(addr).ok()?;
    let (accepted, _) = listener.accept().ok()?;
    // Both ends are only ever used for single bytes; make them
    // non-blocking so signal()/drain() can never stall a caller
    // (including the console control handler thread).
    client.set_nonblocking(true).ok()?;
    accepted.set_nonblocking(true).ok()?;
    Some(WakeChannel {
        read: accepted.into_raw_socket() as RawFd,
        write: client.into_raw_socket() as RawFd,
    })
}

// ------------------------------------------------------- file streaming IO

/// pread(2) / ReadFile-at-offset. Ok(bytes read) with 0 = EOF.
pub fn file_read_at(fd: RawFd, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    #[cfg(unix)]
    loop {
        let n = unsafe {
            libc::pread(
                fd,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
                offset as libc::off_t,
            )
        };
        if n >= 0 {
            return Ok(n as usize);
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return Err(e);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_HANDLE_EOF, HANDLE};
        use windows_sys::Win32::Storage::FileSystem::ReadFile;
        use windows_sys::Win32::System::IO::OVERLAPPED;
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.Anonymous.Anonymous.Offset = (offset & 0xFFFF_FFFF) as u32;
        ov.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
        let want = buf.len().min(u32::MAX as usize) as u32;
        let mut got: u32 = 0;
        let ok = ReadFile(
            fd as HANDLE,
            buf.as_mut_ptr(),
            want,
            &mut got,
            &mut ov,
        );
        if ok == 0 {
            if GetLastError() == ERROR_HANDLE_EOF {
                return Ok(0);
            }
            return Err(std::io::Error::from_raw_os_error(ERR_IO));
        }
        Ok(got as usize)
    }
}

/// Streams `count` bytes from file `file` (starting at `*offset`) to
/// socket `sock`, advancing `*offset` by the bytes actually sent.
/// Returns bytes sent (>0), or -1 on error (`last_socket_error()`
/// describes socket failures). Unix: sendfile(2)/BSD sendfile. Windows:
/// the C++ read+send loop with a 64 KiB staging buffer — not zero-copy
/// like TransmitFile, but exactly the sendfile contract (partial
/// progress, offset bookkeeping, no whole-file buffering).
pub fn send_file_range(sock: RawFd, file: RawFd, offset: &mut u64, count: usize) -> i64 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::sendfile(sock, file, offset as *mut u64 as *mut libc::off_t, count) as i64
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let mut len = count as libc::off_t;
        let rc = libc::sendfile(file, sock, *offset as libc::off_t, &mut len, std::ptr::null_mut(), 0);
        if len > 0 {
            *offset += len as u64;
            len as i64
        } else if rc != 0 {
            -1
        } else {
            0
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (sock, file, offset, count);
        -1
    }
    #[cfg(windows)]
    {
        if count == 0 {
            return 0;
        }
        let mut staging = [0u8; 64 * 1024];
        let want = count.min(staging.len());
        let got = match file_read_at(file, &mut staging[..want], *offset) {
            Ok(0) => {
                // EOF before count bytes: an error, like a sendfile
                // shortfall (the C++ contract).
                set_last_socket_error_io();
                return -1;
            }
            Ok(n) => n,
            Err(_) => {
                set_last_socket_error_io();
                return -1;
            }
        };
        let mut sent = 0usize;
        while sent < got {
            let n = socket_send(sock, &staging[sent..got]);
            if n > 0 {
                sent += n as usize;
                continue;
            }
            if n < 0 && last_socket_error() == ERR_INTR {
                continue;
            }
            if sent > 0 {
                break;
            }
            return -1;
        }
        *offset += sent as u64;
        sent as i64
    }
}

// ------------------------------------------------------------------- misc

pub fn stdout_is_tty() -> bool {
    #[cfg(unix)]
    unsafe {
        libc::isatty(libc::STDOUT_FILENO) != 0
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{
            GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        };
        let mut mode: u32 = 0;
        GetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), &mut mode) != 0
    }
}

/// Local (hour, minute, second) for an epoch-seconds instant — the one
/// piece of `localtime_r` the logger needs.
pub fn local_hms(epoch_secs: i64) -> (i32, i32, i32) {
    #[cfg(unix)]
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = epoch_secs as libc::time_t;
        libc::localtime_r(&t, &mut tm);
        (tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime,
        };
        // FILETIME counts 100-ns ticks since 1601-01-01.
        let ticks = (epoch_secs as i64 + 11_644_473_600) * 10_000_000;
        let ft = FILETIME {
            dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
            dwHighDateTime: ((ticks >> 32) & 0xFFFF_FFFF) as u32,
        };
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0 {
            return (0, 0, 0);
        }
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return (
                utc.wHour as i32,
                utc.wMinute as i32,
                utc.wSecond as i32,
            );
        }
        (
            local.wHour as i32,
            local.wMinute as i32,
            local.wSecond as i32,
        )
    }
}

// ------------------------------------------------- Windows console control

/// Install a console control handler that signals the server's wake
/// channel on Ctrl+C / Ctrl+Break / console close — the Windows
/// counterpart of the Unix signalfd path: the accept loop wakes on the
/// channel and shuts down through the same code path as `stop()`.
#[cfg(windows)]
pub fn install_console_wake(signal: WakeSignal) -> bool {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    static WAKE: OnceLock<WakeSignal> = OnceLock::new();
    if WAKE.set(signal).is_err() {
        return false;
    }
    unsafe extern "system" fn handler(event: u32) -> i32 {
        use windows_sys::Win32::System::Console::{
            CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT,
        };
        match event {
            CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT => {
                if let Some(w) = WAKE.get() {
                    w.signal();
                }
                1
            }
            _ => 0,
        }
    }
    unsafe { SetConsoleCtrlHandler(Some(handler), 1) != 0 }
}
