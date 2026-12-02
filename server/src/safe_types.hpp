#pragma once

#include <algorithm>
#include <array>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <dirent.h>
#include <expected>
#include <fcntl.h>
#include <iomanip>
#include <memory>
#include <span>
#include <sstream>
#include <string>
#include <string_view>
#include <sys/random.h>
#include <unistd.h>
#include <vector>

namespace aegislan {

enum class ErrorCode {
    Ok = 0,
    InvalidArgument,
    IoError,
    NotFound,
    PermissionDenied,
    AlreadyExists,
    PathTraversal,
    SymlinkBlocked,
    HiddenBlocked,
    PayloadTooLarge,
    BadRequest,
    Unauthorized,
    Forbidden,
    RateLimited,
    Timeout,
    NotDirectory,
    NotRegularFile,
    InternalError
};

struct Error {
    ErrorCode code{ErrorCode::InternalError};
    std::string message;
};

template <typename T>
using Result = std::expected<T, Error>;

[[nodiscard]] inline std::unexpected<Error> make_error(ErrorCode code, std::string msg) {
    return std::unexpected<Error>(Error{code, std::move(msg)});
}

// Move-only RAII POSIX file descriptor wrapper (Rust OwnedFd equivalent).
class UniqueFd {
public:
    UniqueFd() noexcept = default;
    explicit UniqueFd(int fd) noexcept : fd_(fd) {}

    ~UniqueFd() {
        reset();
    }

    UniqueFd(const UniqueFd&) = delete;
    UniqueFd& operator=(const UniqueFd&) = delete;

    UniqueFd(UniqueFd&& other) noexcept : fd_(other.release()) {}
    UniqueFd& operator=(UniqueFd&& other) noexcept {
        if (this != &other) {
            reset(other.release());
        }
        return *this;
    }

    [[nodiscard]] int get() const noexcept { return fd_; }
    [[nodiscard]] bool valid() const noexcept { return fd_ >= 0; }
    explicit operator bool() const noexcept { return valid(); }

    [[nodiscard]] int release() noexcept {
        const int tmp = fd_;
        fd_ = -1;
        return tmp;
    }

    void reset(int new_fd = -1) noexcept {
        if (fd_ >= 0) {
            // close() on Linux releases the descriptor even if EINTR occurs.
            ::close(fd_);
        }
        fd_ = new_fd;
    }

private:
    int fd_{-1};
};

struct DirDeleter {
    void operator()(DIR* d) const noexcept {
        if (d != nullptr) {
            ::closedir(d);
        }
    }
};
using UniqueDir = std::unique_ptr<DIR, DirDeleter>;

// Constant-time byte comparison to eliminate timing side channels on PINs/tokens.
[[nodiscard]] inline bool ct_equal(std::string_view a, std::string_view b) noexcept {
    const size_t max_len = std::max(a.size(), b.size());
    volatile uint8_t diff = (a.size() == b.size()) ? 0U : 1U;
    for (size_t i = 0; i < max_len; ++i) {
        const uint8_t ca = (i < a.size()) ? static_cast<uint8_t>(a[i]) : 0U;
        const uint8_t cb = (i < b.size()) ? static_cast<uint8_t>(b[i]) : 0U;
        diff = static_cast<uint8_t>(diff | static_cast<uint8_t>(ca ^ cb));
    }
    return diff == 0U;
}

// Cryptographically secure random bytes via kernel getrandom() with /dev/urandom fallback.
[[nodiscard]] inline bool csprng_bytes(std::span<uint8_t> out) noexcept {
    size_t offset = 0;
    while (offset < out.size()) {
        const ssize_t n = ::getrandom(out.data() + offset, out.size() - offset, 0);
        if (n > 0) {
            offset += static_cast<size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) {
            continue;
        }
        break;
    }
    if (offset == out.size()) {
        return true;
    }

    UniqueFd urandom(::open("/dev/urandom", O_RDONLY | O_CLOEXEC));
    if (!urandom.valid()) {
        return false;
    }
    while (offset < out.size()) {
        const ssize_t n = ::read(urandom.get(), out.data() + offset, out.size() - offset);
        if (n > 0) {
            offset += static_cast<size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) {
            continue;
        }
        return false;
    }
    return true;
}

[[nodiscard]] inline std::string bytes_to_hex(std::span<const uint8_t> bytes) {
    static constexpr char kHex[] = "0123456789abcdef";
    std::string out;
    out.reserve(bytes.size() * 2);
    for (const uint8_t b : bytes) {
        out.push_back(kHex[(b >> 4U) & 0x0FU]);
        out.push_back(kHex[b & 0x0FU]);
    }
    return out;
}

// Neutralizes ANSI escape/control character injection in terminal logs.
[[nodiscard]] inline std::string sanitize_log_text(std::string_view input, size_t max_len = 240) {
    std::string out;
    out.reserve(std::min(input.size(), max_len) + 8);
    const size_t limit = std::min(input.size(), max_len);
    for (size_t i = 0; i < limit; ++i) {
        const unsigned char c = static_cast<unsigned char>(input[i]);
        if (c < 0x20U || c == 0x7FU) {
            out.push_back('?');
        } else {
            out.push_back(static_cast<char>(c));
        }
    }
    if (input.size() > max_len) {
        out.append("...");
    }
    return out;
}

[[nodiscard]] inline std::string json_escape(std::string_view input) {
    std::string out;
    out.reserve(input.size() + 8);
    for (const char ch : input) {
        const unsigned char c = static_cast<unsigned char>(ch);
        switch (c) {
            case '"': out.append("\\\""); break;
            case '\\': out.append("\\\\"); break;
            case '\b': out.append("\\b"); break;
            case '\f': out.append("\\f"); break;
            case '\n': out.append("\\n"); break;
            case '\r': out.append("\\r"); break;
            case '\t': out.append("\\t"); break;
            default:
                if (c < 0x20U) {
                    static constexpr char kHex[] = "0123456789abcdef";
                    out.append("\\u00");
                    out.push_back(kHex[(c >> 4U) & 0x0FU]);
                    out.push_back(kHex[c & 0x0FU]);
                } else {
                    out.push_back(static_cast<char>(c));
                }
                break;
        }
    }
    return out;
}

[[nodiscard]] inline std::string format_bytes(uint64_t bytes) {
    static constexpr std::array<const char*, 5> kUnits = {"B", "KiB", "MiB", "GiB", "TiB"};
    double value = static_cast<double>(bytes);
    size_t unit = 0;
    while (value >= 1024.0 && unit + 1 < kUnits.size()) {
        value /= 1024.0;
        ++unit;
    }
    std::ostringstream oss;
    if (unit == 0) {
        oss << bytes << " B";
    } else {
        oss << std::fixed << std::setprecision(value < 10.0 ? 2 : 1) << value << ' ' << kUnits[unit];
    }
    return oss.str();
}

[[nodiscard]] inline std::string to_lower_ascii(std::string_view s) {
    std::string out;
    out.reserve(s.size());
    for (const char ch : s) {
        const unsigned char c = static_cast<unsigned char>(ch);
        if (c >= 'A' && c <= 'Z') {
            out.push_back(static_cast<char>(c + ('a' - 'A')));
        } else {
            out.push_back(static_cast<char>(c));
        }
    }
    return out;
}

}  // namespace aegislan
