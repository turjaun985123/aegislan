#pragma once

// Platform compatibility seam for the AegisLAN server.
//
// Everything OS-specific that more than one translation unit needs lives
// behind this header, in namespace aegislan::plat:
//
//   * sock_t / SocketHandle — BSD socket descriptors (int) on POSIX,
//     Winsock SOCKETs on Windows, with the correct close call per platform.
//   * sock_errno() — errno on POSIX; the WSA error mapped onto the closest
//     errno constant on Windows, so error-handling code reads the same.
//   * poll_sockets() — poll(2) on POSIX, WSAPoll on Windows.
//   * WakeChannel — a pollable one-byte wakeup channel: a pipe on POSIX, a
//     loopback TCP socket pair on Windows (Win32 pipes cannot be polled
//     together with sockets; loopback sockets can).
//   * send_file() — sendfile(2) on Linux/Android, BSD sendfile on macOS,
//     and a read+send streaming loop on Windows (correctness first; the
//     whole file is never held in memory).
//   * file_read_at() — pread(2) on POSIX, ReadFile with OVERLAPPED on
//     Windows.
//   * gmtime_safe()/localtime_safe(), stdout_is_tty(), net_init()
//     (WSAStartup on Windows, no-op elsewhere).
//
// The macOS shims below (pipe2/accept4/sendfile signature) date from the
// v2.1.0 platform matrix; the Windows surface was added for v2.2.0.

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <ctime>
#include <span>

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <io.h>  // _isatty

#include <sys/types.h>  // MinGW ssize_t / off_t

#else  // POSIX

#include <fcntl.h>
#include <sys/socket.h>
#if !defined(__APPLE__)
#include <sys/sendfile.h>
#endif
#include <poll.h>
#include <sys/types.h>
#include <unistd.h>

#endif

namespace aegislan::plat {

// ---------------------------------------------------------------- sockets

#if defined(_WIN32)

using sock_t = SOCKET;
inline constexpr sock_t kInvalidSocket = INVALID_SOCKET;

// Raw native file handle type behind UniqueFd (see safe_types.hpp).
using file_handle_t = void*;  // HANDLE

#else

using sock_t = int;
inline constexpr sock_t kInvalidSocket = -1;

using file_handle_t = int;

#endif

// RAII owner for a socket descriptor, with the platform's close call.
class SocketHandle {
public:
    SocketHandle() noexcept = default;
    explicit SocketHandle(sock_t s) noexcept : s_(s) {}
    ~SocketHandle() { reset(); }

    SocketHandle(const SocketHandle&) = delete;
    SocketHandle& operator=(const SocketHandle&) = delete;
    SocketHandle(SocketHandle&& other) noexcept : s_(other.release()) {}
    SocketHandle& operator=(SocketHandle&& other) noexcept {
        if (this != &other) reset(other.release());
        return *this;
    }

    [[nodiscard]] sock_t get() const noexcept { return s_; }
    [[nodiscard]] bool valid() const noexcept { return s_ != kInvalidSocket; }
    explicit operator bool() const noexcept { return valid(); }

    [[nodiscard]] sock_t release() noexcept {
        const sock_t tmp = s_;
        s_ = kInvalidSocket;
        return tmp;
    }
    void reset(sock_t next = kInvalidSocket) noexcept {
        if (valid()) {
#if defined(_WIN32)
            ::closesocket(s_);
#else
            ::close(s_);
#endif
        }
        s_ = next;
    }

private:
    sock_t s_{kInvalidSocket};
};

inline void close_sock(sock_t s) noexcept {
    if (s == kInvalidSocket) return;
#if defined(_WIN32)
    ::closesocket(s);
#else
    ::close(s);
#endif
}

// Must be called once before any socket use (WSAStartup on Windows).
// Returns false only if Winsock is unusable; POSIX always succeeds.
[[nodiscard]] inline bool net_init() noexcept {
#if defined(_WIN32)
    static const bool ok = [] {
        WSADATA wsa{};
        return ::WSAStartup(MAKEWORD(2, 2), &wsa) == 0;
    }();
    return ok;
#else
    return true;
#endif
}

// errno on POSIX; on Windows the last WSA error mapped to the closest
// errno constant (unmapped errors collapse to EIO). Call immediately after
// the failing Winsock call, like errno.
[[nodiscard]] inline int sock_errno() noexcept {
#if defined(_WIN32)
    switch (::WSAGetLastError()) {
        case WSAEWOULDBLOCK: return EWOULDBLOCK;
        case WSAEINTR: return EINTR;
        case WSAEINVAL: return EINVAL;
        case WSAEMFILE: return EMFILE;
        case WSAEACCES: return EACCES;
        case WSAEADDRINUSE: return EADDRINUSE;
        case WSAEADDRNOTAVAIL: return EADDRNOTAVAIL;
        case WSAECONNRESET: return ECONNRESET;
        case WSAECONNABORTED: return ECONNABORTED;
        case WSAECONNREFUSED: return ECONNREFUSED;
        case WSAETIMEDOUT: return ETIMEDOUT;
        case WSAENOTCONN: return ENOTCONN;
        case WSAEMSGSIZE: return EMSGSIZE;
        case WSAEHOSTUNREACH: return EHOSTUNREACH;
        case WSAENETUNREACH: return ENETUNREACH;
        case WSAEBADF: return EBADF;
        case WSAENOTSOCK: return ENOTSOCK;
        case WSAESHUTDOWN: return EPIPE;
        default: return EIO;
    }
#else
    return errno;
#endif
}

// One pollable slot. want_read is the request; the rest are results.
struct PollFd {
    sock_t fd{kInvalidSocket};
    bool want_read{false};
    bool readable{false};
    bool error{false};
    bool hangup{false};
};

// Returns >0 ready count, 0 on timeout, -1 on error (see sock_errno()).
inline int poll_sockets(std::span<PollFd> items, int timeout_ms) noexcept {
#if defined(_WIN32)
    if (items.empty()) return 0;
    // WSAPoll has no stack-friendly small form; the call sites poll <= 3
    // entries, so a fixed scratch array is enough and allocation-free.
    if (items.size() > 16) return -1;
    WSAPOLLFD raw[16]{};
    for (size_t i = 0; i < items.size(); ++i) {
        raw[i].fd = items[i].fd;
        raw[i].events = items[i].want_read ? POLLRDNORM : 0;
    }
    const int rc = ::WSAPoll(raw, static_cast<ULONG>(items.size()), timeout_ms);
    if (rc > 0) {
        for (size_t i = 0; i < items.size(); ++i) {
            items[i].readable = (raw[i].revents & (POLLRDNORM | POLLRDBAND)) != 0;
            items[i].error = (raw[i].revents & POLLERR) != 0;
            items[i].hangup = (raw[i].revents & POLLHUP) != 0;
        }
    }
    return rc;
#else
    if (items.empty()) return 0;
    if (items.size() > 16) return -1;
    struct pollfd raw[16] {};
    for (size_t i = 0; i < items.size(); ++i) {
        raw[i].fd = items[i].fd;
        raw[i].events = items[i].want_read ? POLLIN : 0;
    }
    const int rc = ::poll(raw, static_cast<nfds_t>(items.size()), timeout_ms);
    if (rc > 0) {
        for (size_t i = 0; i < items.size(); ++i) {
            items[i].readable = (raw[i].revents & POLLIN) != 0;
            items[i].error = (raw[i].revents & POLLERR) != 0;
            items[i].hangup = (raw[i].revents & (POLLHUP | POLLNVAL)) != 0;
        }
    }
    return rc;
#endif
}

// ------------------------------------------------------------ wake channel

// A pollable one-byte wakeup channel used to interrupt the accept loop
// (stop requests, console Ctrl+C). POSIX: a non-blocking pipe. Windows: a
// loopback TCP pair (the only socket-pollable equivalent).
class WakeChannel {
public:
    WakeChannel() noexcept = default;
    ~WakeChannel() { close(); }
    WakeChannel(const WakeChannel&) = delete;
    WakeChannel& operator=(const WakeChannel&) = delete;

    [[nodiscard]] bool create() noexcept {
        close();
#if defined(_WIN32)
        if (!net_init()) return false;
        // Listener on an ephemeral loopback port, one connection, then the
        // listener goes away: read_ is the accepted end, write_ the client.
        const sock_t listener = ::socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
        if (listener == kInvalidSocket) return false;
        sockaddr_in addr{};
        addr.sin_family = AF_INET;
        addr.sin_addr.s_addr = ::htonl(INADDR_LOOPBACK);
        addr.sin_port = 0;
        bool ok = ::bind(listener, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0 &&
                  ::listen(listener, 1) == 0;
        int len = sizeof(addr);
        if (ok) {
            ok = ::getsockname(listener, reinterpret_cast<sockaddr*>(&addr), &len) == 0;
        }
        sock_t client = kInvalidSocket;
        sock_t accepted = kInvalidSocket;
        if (ok) {
            client = ::socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
            ok = client != kInvalidSocket &&
                 ::connect(client, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0;
        }
        if (ok) {
            accepted = ::accept(listener, nullptr, nullptr);
            ok = accepted != kInvalidSocket;
        }
        ::closesocket(listener);
        if (!ok) {
            if (client != kInvalidSocket) ::closesocket(client);
            if (accepted != kInvalidSocket) ::closesocket(accepted);
            return false;
        }
        // Both ends are only ever used for single bytes; make them
        // non-blocking so signal()/drain() can never stall a caller
        // (including the console control handler thread).
        u_long nb = 1;
        (void)::ioctlsocket(client, FIONBIO, &nb);
        (void)::ioctlsocket(accepted, FIONBIO, &nb);
        read_ = accepted;
        write_ = client;
        return true;
#else
        int fds[2] = {-1, -1};
#if defined(__APPLE__)
        if (::pipe(fds) != 0) return false;
        for (int i = 0; i < 2; ++i) {
            const int fl = ::fcntl(fds[i], F_GETFL, 0);
            if (fl >= 0) (void)::fcntl(fds[i], F_SETFL, fl | O_NONBLOCK);
            const int df = ::fcntl(fds[i], F_GETFD, 0);
            if (df >= 0) (void)::fcntl(fds[i], F_SETFD, df | FD_CLOEXEC);
        }
#else
        if (::pipe2(fds, O_CLOEXEC | O_NONBLOCK) != 0) return false;
#endif
        read_ = fds[0];
        write_ = fds[1];
        return true;
#endif
    }

    // Wake the poller. Never blocks, never allocates; safe to call from a
    // console control handler thread on Windows and from stop() anywhere.
    void signal() noexcept {
        if (write_ == kInvalidSocket) return;
        const char token = 'x';
#if defined(_WIN32)
        (void)::send(write_, &token, 1, 0);
#else
        [[maybe_unused]] const ssize_t n = ::write(write_, &token, 1);
#endif
    }

    // Consume pending wake bytes (non-blocking on both platforms).
    void drain() noexcept {
        if (read_ == kInvalidSocket) return;
        char buf[32];
#if defined(_WIN32)
        while (::recv(read_, buf, sizeof(buf), 0) > 0) {
        }
#else
        while (::read(read_, buf, sizeof(buf)) > 0) {
        }
#endif
    }

    void close() noexcept {
        if (read_ != kInvalidSocket) close_sock(read_);
        if (write_ != kInvalidSocket) close_sock(write_);
        read_ = kInvalidSocket;
        write_ = kInvalidSocket;
    }

    [[nodiscard]] bool valid() const noexcept { return read_ != kInvalidSocket; }
    // The pollable end; on both platforms this is a plat::sock_t, so it can
    // sit in the same PollFd array as real sockets.
    [[nodiscard]] sock_t read_handle() const noexcept { return read_; }

private:
    sock_t read_{kInvalidSocket};
    sock_t write_{kInvalidSocket};
};

// ------------------------------------------------------- file streaming IO

// pread(2) / ReadFile-at-offset. Returns bytes read (0 = EOF) or -1.
inline ssize_t file_read_at(file_handle_t h, void* buf, size_t count, uint64_t offset) noexcept {
#if defined(_WIN32)
    OVERLAPPED ov{};
    ov.Offset = static_cast<DWORD>(offset & 0xFFFFFFFFULL);
    ov.OffsetHigh = static_cast<DWORD>(offset >> 32U);
    DWORD got = 0;
    const HANDLE handle = static_cast<HANDLE>(h);
    if (!::ReadFile(handle, buf, static_cast<DWORD>(count), &got, &ov)) {
        if (::GetLastError() == ERROR_HANDLE_EOF) return 0;
        return -1;
    }
    return static_cast<ssize_t>(got);
#else
    return ::pread(h, buf, count, static_cast<off_t>(offset));
#endif
}

// Streams `count` bytes from file `in` (starting at *offset) to socket
// `out`, advancing *offset by the number of bytes actually sent. Returns
// bytes sent (>0), 0 only if count==0, or -1 on error (sock_errno() /
// errno describes socket failures).
inline ssize_t send_file(sock_t out, file_handle_t in, uint64_t* offset, size_t count) noexcept {
#if defined(_WIN32)
    // Read+send loop (64 KiB staging): not zero-copy like TransmitFile,
    // but exactly the sendfile contract — partial progress, offset
    // bookkeeping, no whole-file buffering. See ARCHITECTURE.md.
    if (count == 0) return 0;
    char staging[64 * 1024];
    const size_t want = count < sizeof(staging) ? count : sizeof(staging);
    const ssize_t got = file_read_at(in, staging, want, *offset);
    if (got < 0) return -1;
    if (got == 0) return -1;  // EOF before count bytes: treat as error like sendfile shortfall
    size_t sent = 0;
    while (sent < static_cast<size_t>(got)) {
        const int n = ::send(out, staging + sent,
                             static_cast<int>(static_cast<size_t>(got) - sent), 0);
        if (n > 0) {
            sent += static_cast<size_t>(n);
            continue;
        }
        if (n == SOCKET_ERROR && ::WSAGetLastError() == WSAEINTR) continue;
        if (sent > 0) break;
        return -1;
    }
    *offset += static_cast<uint64_t>(sent);
    return static_cast<ssize_t>(sent);
#elif defined(__APPLE__)
    // BSD sendfile: in/out length pointer, no header/trailer.
    off_t len = static_cast<off_t>(count);
    const int rc = ::sendfile(static_cast<int>(in), static_cast<int>(out),
                              static_cast<off_t>(*offset), &len, nullptr, 0);
    if (len > 0) *offset += static_cast<uint64_t>(len);
    if (rc != 0) {
        if (len > 0) return static_cast<ssize_t>(len);
        return -1;  // errno preserved from sendfile
    }
    return static_cast<ssize_t>(len);
#else
    off_t off = static_cast<off_t>(*offset);
    const ssize_t n = ::sendfile(out, in, &off, count);
    if (n > 0) *offset = static_cast<uint64_t>(off);
    return n;
#endif
}

// ------------------------------------------------------------------- misc

[[nodiscard]] inline bool gmtime_safe(std::time_t t, std::tm& out) noexcept {
#if defined(_WIN32)
    return ::gmtime_s(&out, &t) == 0;
#else
    return ::gmtime_r(&t, &out) != nullptr;
#endif
}

// timegm(3): broken-down UTC -> time_t. MinGW/MSVCRT call it _mkgmtime.
[[nodiscard]] inline std::time_t timegm_safe(std::tm& tm) noexcept {
#if defined(_WIN32)
    return ::_mkgmtime(&tm);
#else
    return ::timegm(&tm);
#endif
}

[[nodiscard]] inline bool localtime_safe(std::time_t t, std::tm& out) noexcept {
#if defined(_WIN32)
    return ::localtime_s(&out, &t) == 0;
#else
    return ::localtime_r(&t, &out) != nullptr;
#endif
}

[[nodiscard]] inline bool stdout_is_tty() noexcept {
#if defined(_WIN32)
    return ::_isatty(1) != 0;  // _fileno(stdout) is 1 on the CRT as well
#else
    return ::isatty(STDOUT_FILENO) != 0;
#endif
}

#if !defined(_WIN32)

// POSIX-only helpers kept from the original macOS shim set (Linux/Android
// use the native calls). The Windows build never references these.

inline int pipe_cloexec_nonblock(int fds[2]) noexcept {
#if defined(__APPLE__)
    if (::pipe(fds) != 0) return -1;
    for (int i = 0; i < 2; ++i) {
        const int fl = ::fcntl(fds[i], F_GETFL, 0);
        if (fl >= 0) (void)::fcntl(fds[i], F_SETFL, fl | O_NONBLOCK);
        const int df = ::fcntl(fds[i], F_GETFD, 0);
        if (df >= 0) (void)::fcntl(fds[i], F_SETFD, df | FD_CLOEXEC);
    }
    return 0;
#else
    return ::pipe2(fds, O_CLOEXEC | O_NONBLOCK);
#endif
}

inline sock_t accept_cloexec(sock_t listener, struct sockaddr* addr, socklen_t* len) noexcept {
#if defined(__APPLE__)
    const sock_t fd = ::accept(listener, addr, len);
    if (fd >= 0) {
        const int fl = ::fcntl(fd, F_GETFL, 0);
        if (fl >= 0) (void)::fcntl(fd, F_SETFL, fl | O_NONBLOCK);
        const int df = ::fcntl(fd, F_GETFD, 0);
        if (df >= 0) (void)::fcntl(fd, F_SETFD, df | FD_CLOEXEC);
        const int yes = 1;
        (void)::setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, sizeof(yes));
    }
    return fd;
#else
    return ::accept4(listener, addr, len, SOCK_CLOEXEC);
#endif
}

#else  // _WIN32

// Windows accept: the listener is non-blocking (set at creation) and the
// accept loop polls first, so a plain accept() cannot stall it.
inline sock_t accept_cloexec(sock_t listener, struct sockaddr* addr, int* len) noexcept {
    return ::accept(listener, addr, len);
}

#endif

}  // namespace aegislan::plat
