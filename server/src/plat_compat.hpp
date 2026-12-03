#pragma once

// Minimal POSIX portability shims (v2.1.0 platform matrix).
//
// The server was written for Linux. macOS is POSIX-close but lacks a few
// Linux conveniences used here: signalfd, pipe2, accept4, SOCK_CLOEXEC /
// SOCK_NONBLOCK socket-type flags, MSG_NOSIGNAL and the BSD-incompatible
// sendfile signature. Each shim below is a drop-in used only under
// __APPLE__; Linux and Android (bionic) keep the native calls untouched.
//
// Windows is deliberately NOT shimmed here: safe_vfs is built on the
// dirfd/openat model, which has no Win32 equivalent with the same
// symlink-race guarantees — see RELEASE-v2.1.0-plan.md.

#include <cerrno>
#include <cstdint>
#include <fcntl.h>
#include <sys/socket.h>
#if !defined(__APPLE__)
#include <sys/sendfile.h>
#endif
#include <sys/types.h>
#include <unistd.h>

namespace aegislan::plat {

#if defined(__APPLE__)

inline int set_fd_flags(int fd, int status_to_add) noexcept {
    const int fl = ::fcntl(fd, F_GETFL, 0);
    if (fl >= 0) (void)::fcntl(fd, F_SETFL, fl | status_to_add);
    const int df = ::fcntl(fd, F_GETFD, 0);
    if (df >= 0) (void)::fcntl(fd, F_SETFD, df | FD_CLOEXEC);
    return fd;
}

// pipe2(fds, O_CLOEXEC | O_NONBLOCK) equivalent.
inline int pipe_cloexec_nonblock(int fds[2]) noexcept {
    if (::pipe(fds) != 0) return -1;
    set_fd_flags(fds[0], O_NONBLOCK);
    set_fd_flags(fds[1], O_NONBLOCK);
    return 0;
}

// accept4(listener, addr, len, SOCK_CLOEXEC) equivalent. The listener is
// already O_NONBLOCK (set at creation), and poll() gates readability, so a
// blocking accept() here cannot stall the loop.
inline int accept_cloexec(int listener, struct sockaddr* addr, socklen_t* len) noexcept {
    const int fd = ::accept(listener, addr, len);
    if (fd >= 0) {
        set_fd_flags(fd, 0);
        const int yes = 1;
        (void)::setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, sizeof(yes));
    }
    return fd;
}

// BSD sendfile: in/out length pointer, no header/trailer.
inline ssize_t send_file(int out_fd, int in_fd, off_t* offset, size_t count) noexcept {
    off_t len = static_cast<off_t>(count);
    const int rc = ::sendfile(in_fd, out_fd, *offset, &len, nullptr, 0);
    if (len > 0) *offset += len;
    if (rc != 0) {
        if (len > 0) return static_cast<ssize_t>(len);
        return -1;  // errno preserved from sendfile
    }
    return static_cast<ssize_t>(len);
}

#else  // Linux / Android — native calls.

inline int pipe_cloexec_nonblock(int fds[2]) noexcept {
    return ::pipe2(fds, O_CLOEXEC | O_NONBLOCK);
}

inline int accept_cloexec(int listener, struct sockaddr* addr, socklen_t* len) noexcept {
    return ::accept4(listener, addr, len, SOCK_CLOEXEC);
}

inline ssize_t send_file(int out_fd, int in_fd, off_t* offset, size_t count) noexcept {
    return ::sendfile(out_fd, in_fd, offset, count);
}

#endif

}  // namespace aegislan::plat
