#pragma once

#include <algorithm>
#include <array>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <expected>
#include <iomanip>
#include <memory>
#include <optional>
#include <span>
#include <sstream>
#include <string>
#include <string_view>
#include <vector>

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <bcrypt.h>     // BCryptGenRandom (csprng_bytes)
#include <sys/types.h>  // MinGW ssize_t / off_t

#else  // POSIX

#include <dirent.h>
#include <fcntl.h>
#include <sys/random.h>
#if defined(__ANDROID__)
#include <sys/syscall.h>  // SYS_getrandom for API < 28 (see csprng_bytes)
#endif
#include <unistd.h>

#endif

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

// Move-only RAII file-handle wrapper (Rust OwnedFd equivalent). POSIX:
// an int descriptor closed with close(2). Windows: a Win32 HANDLE closed
// with CloseHandle — on Windows every SafeVfs handle comes from
// NtCreateFile/CreateFileW (see safe_vfs_win.cpp), never from the CRT, so
// HANDLE is the one true representation there.
#if defined(_WIN32)

class UniqueFd {
public:
    UniqueFd() noexcept = default;
    explicit UniqueFd(HANDLE handle) noexcept : handle_(handle) {}

    ~UniqueFd() { reset(); }

    UniqueFd(const UniqueFd&) = delete;
    UniqueFd& operator=(const UniqueFd&) = delete;

    UniqueFd(UniqueFd&& other) noexcept : handle_(other.release()) {}
    UniqueFd& operator=(UniqueFd&& other) noexcept {
        if (this != &other) {
            reset(other.release());
        }
        return *this;
    }

    [[nodiscard]] HANDLE get() const noexcept { return handle_; }
    [[nodiscard]] bool valid() const noexcept {
        return handle_ != nullptr && handle_ != INVALID_HANDLE_VALUE;
    }
    explicit operator bool() const noexcept { return valid(); }

    [[nodiscard]] HANDLE release() noexcept {
        const HANDLE tmp = handle_;
        handle_ = INVALID_HANDLE_VALUE;
        return tmp;
    }

    void reset(HANDLE next = INVALID_HANDLE_VALUE) noexcept {
        if (valid()) {
            ::CloseHandle(handle_);
        }
        handle_ = next;
    }

private:
    HANDLE handle_{INVALID_HANDLE_VALUE};
};

#else  // POSIX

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

#endif  // _WIN32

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

// Cryptographically secure random bytes via the kernel CSPRNG (getrandom()
// on Linux/Android, getentropy() on macOS) with /dev/urandom fallback.
// Fail-closed: any path that cannot produce full-strength bytes returns
// false; there is no weak fallback anywhere.
[[nodiscard]] inline bool csprng_bytes(std::span<uint8_t> out) noexcept {
#if defined(_WIN32)
    // Windows: BCryptGenRandom over the system-preferred CNG RNG — the
    // same fail-closed contract as POSIX: any failure returns false, and
    // there is no weaker fallback (no rand(), no time/PID mixing).
    size_t offset = 0;
    while (offset < out.size()) {
        const size_t remaining = out.size() - offset;
        const ULONG chunk = static_cast<ULONG>(
            remaining > (1UL << 20) ? (1UL << 20) : remaining);
        const NTSTATUS status = ::BCryptGenRandom(
            nullptr, out.data() + offset, chunk, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
        if (status < 0) {  // NTSTATUS: negative values are errors
            return false;
        }
        offset += chunk;
    }
    return true;
#else
    size_t offset = 0;
#if defined(__APPLE__)
    // macOS has no getrandom(); getentropy(2) is the kernel CSPRNG entry
    // point (max 256 bytes per call).
    while (offset < out.size()) {
        const size_t chunk = std::min<size_t>(out.size() - offset, 256);
        if (::getentropy(out.data() + offset, chunk) != 0) break;
        offset += chunk;
    }
    if (offset == out.size()) {
        return true;
    }
    offset = 0;  // discard partial entropy; the fallback refills from scratch
#else
    while (offset < out.size()) {
#if defined(__ANDROID__) && defined(__ANDROID_API__) && __ANDROID_API__ < 28
        // bionic only declares getrandom() from API 28; below that the raw
        // syscall is the same kernel CSPRNG entry point.
        const ssize_t n = static_cast<ssize_t>(
            ::syscall(SYS_getrandom, out.data() + offset, out.size() - offset, 0u));
#else
        const ssize_t n = ::getrandom(out.data() + offset, out.size() - offset, 0);
#endif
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
#endif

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
#endif  // _WIN32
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

// Minimal self-contained SHA-256 (FIPS 180-4); no external dependencies.
// Used for hash-keyed sessions and pairing-ticket storage so raw secrets
// are never kept in server memory maps.
[[nodiscard]] inline std::array<uint8_t, 32> sha256_digest(std::span<const uint8_t> data) {
    static constexpr std::array<uint32_t, 64> kK = {
        0x428a2f98U, 0x71374491U, 0xb5c0fbcfU, 0xe9b5dba5U, 0x3956c25bU, 0x59f111f1U, 0x923f82a4U, 0xab1c5ed5U,
        0xd807aa98U, 0x12835b01U, 0x243185beU, 0x550c7dc3U, 0x72be5d74U, 0x80deb1feU, 0x9bdc06a7U, 0xc19bf174U,
        0xe49b69c1U, 0xefbe4786U, 0x0fc19dc6U, 0x240ca1ccU, 0x2de92c6fU, 0x4a7484aaU, 0x5cb0a9dcU, 0x76f988daU,
        0x983e5152U, 0xa831c66dU, 0xb00327c8U, 0xbf597fc7U, 0xc6e00bf3U, 0xd5a79147U, 0x06ca6351U, 0x14292967U,
        0x27b70a85U, 0x2e1b2138U, 0x4d2c6dfcU, 0x53380d13U, 0x650a7354U, 0x766a0abbU, 0x81c2c92eU, 0x92722c85U,
        0xa2bfe8a1U, 0xa81a664bU, 0xc24b8b70U, 0xc76c51a3U, 0xd192e819U, 0xd6990624U, 0xf40e3585U, 0x106aa070U,
        0x19a4c116U, 0x1e376c08U, 0x2748774cU, 0x34b0bcb5U, 0x391c0cb3U, 0x4ed8aa4aU, 0x5b9cca4fU, 0x682e6ff3U,
        0x748f82eeU, 0x78a5636fU, 0x84c87814U, 0x8cc70208U, 0x90befffaU, 0xa4506cebU, 0xbef9a3f7U, 0xc67178f2U};
    std::array<uint32_t, 8> h = {0x6a09e667U, 0xbb67ae85U, 0x3c6ef372U, 0xa54ff53aU,
                                 0x510e527fU, 0x9b05688cU, 0x1f83d9abU, 0x5be0cd19U};
    const auto rotr = [](uint32_t x, uint32_t n) { return (x >> n) | (x << (32U - n)); };

    // Build the padded message: data || 0x80 || zeros || 64-bit BE bit length.
    const uint64_t bit_len = static_cast<uint64_t>(data.size()) * 8U;
    const size_t padded_size = ((data.size() + 9U + 63U) / 64U) * 64U;
    std::vector<uint8_t> msg(padded_size, 0U);
    if (!data.empty()) {
        std::memcpy(msg.data(), data.data(), data.size());
    }
    msg[data.size()] = 0x80U;
    for (size_t i = 0; i < 8; ++i) {
        msg[padded_size - 1 - i] = static_cast<uint8_t>((bit_len >> (i * 8U)) & 0xFFU);
    }

    std::array<uint32_t, 64> w{};
    for (size_t block = 0; block < padded_size; block += 64) {
        for (size_t i = 0; i < 16; ++i) {
            const size_t o = block + i * 4;
            w[i] = (static_cast<uint32_t>(msg[o]) << 24U) | (static_cast<uint32_t>(msg[o + 1]) << 16U) |
                   (static_cast<uint32_t>(msg[o + 2]) << 8U) | static_cast<uint32_t>(msg[o + 3]);
        }
        for (size_t i = 16; i < 64; ++i) {
            const uint32_t s0 = rotr(w[i - 15], 7U) ^ rotr(w[i - 15], 18U) ^ (w[i - 15] >> 3U);
            const uint32_t s1 = rotr(w[i - 2], 17U) ^ rotr(w[i - 2], 19U) ^ (w[i - 2] >> 10U);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        uint32_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
        for (size_t i = 0; i < 64; ++i) {
            const uint32_t s1 = rotr(e, 6U) ^ rotr(e, 11U) ^ rotr(e, 25U);
            const uint32_t ch = (e & f) ^ (~e & g);
            const uint32_t t1 = hh + s1 + ch + kK[i] + w[i];
            const uint32_t s0 = rotr(a, 2U) ^ rotr(a, 13U) ^ rotr(a, 22U);
            const uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
            const uint32_t t2 = s0 + maj;
            hh = g; g = f; f = e; e = d + t1; d = c; c = b; b = a; a = t1 + t2;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
    }

    std::array<uint8_t, 32> out{};
    for (size_t i = 0; i < 8; ++i) {
        out[i * 4] = static_cast<uint8_t>((h[i] >> 24U) & 0xFFU);
        out[i * 4 + 1] = static_cast<uint8_t>((h[i] >> 16U) & 0xFFU);
        out[i * 4 + 2] = static_cast<uint8_t>((h[i] >> 8U) & 0xFFU);
        out[i * 4 + 3] = static_cast<uint8_t>(h[i] & 0xFFU);
    }
    return out;
}

[[nodiscard]] inline std::string sha256_hex(std::string_view input) {
    const auto* bytes = reinterpret_cast<const uint8_t*>(input.data());
    return bytes_to_hex(sha256_digest(std::span<const uint8_t>(bytes, input.size())));
}

// Base64url (RFC 4648 §5) without padding.
[[nodiscard]] inline std::string base64url_encode(std::span<const uint8_t> data) {
    static constexpr char kAlphabet[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    std::string out;
    out.reserve(((data.size() + 2) / 3) * 4);
    size_t i = 0;
    for (; i + 3 <= data.size(); i += 3) {
        const uint32_t n = (static_cast<uint32_t>(data[i]) << 16U) |
                           (static_cast<uint32_t>(data[i + 1]) << 8U) | static_cast<uint32_t>(data[i + 2]);
        out.push_back(kAlphabet[(n >> 18U) & 0x3FU]);
        out.push_back(kAlphabet[(n >> 12U) & 0x3FU]);
        out.push_back(kAlphabet[(n >> 6U) & 0x3FU]);
        out.push_back(kAlphabet[n & 0x3FU]);
    }
    const size_t rem = data.size() - i;
    if (rem == 1) {
        const uint32_t n = static_cast<uint32_t>(data[i]) << 16U;
        out.push_back(kAlphabet[(n >> 18U) & 0x3FU]);
        out.push_back(kAlphabet[(n >> 12U) & 0x3FU]);
    } else if (rem == 2) {
        const uint32_t n = (static_cast<uint32_t>(data[i]) << 16U) |
                           (static_cast<uint32_t>(data[i + 1]) << 8U);
        out.push_back(kAlphabet[(n >> 18U) & 0x3FU]);
        out.push_back(kAlphabet[(n >> 12U) & 0x3FU]);
        out.push_back(kAlphabet[(n >> 6U) & 0x3FU]);
    }
    return out;
}

[[nodiscard]] inline std::optional<std::vector<uint8_t>> base64url_decode(std::string_view input) {
    if (input.size() % 4 == 1) {
        return std::nullopt;
    }
    const auto value_of = [](char ch) -> int {
        const unsigned char c = static_cast<unsigned char>(ch);
        if (c >= 'A' && c <= 'Z') return static_cast<int>(c - 'A');
        if (c >= 'a' && c <= 'z') return static_cast<int>(c - 'a') + 26;
        if (c >= '0' && c <= '9') return static_cast<int>(c - '0') + 52;
        if (c == '-') return 62;
        if (c == '_') return 63;
        return -1;
    };
    std::vector<uint8_t> out;
    out.reserve((input.size() / 4) * 3 + 3);
    uint32_t acc = 0;
    int acc_bits = 0;
    for (const char ch : input) {
        const int v = value_of(ch);
        if (v < 0) {
            return std::nullopt;
        }
        acc = (acc << 6U) | static_cast<uint32_t>(v);
        acc_bits += 6;
        if (acc_bits >= 8) {
            acc_bits -= 8;
            out.push_back(static_cast<uint8_t>((acc >> static_cast<uint32_t>(acc_bits)) & 0xFFU));
        }
    }
    // Reject non-canonical encodings with non-zero trailing pad bits.
    if (acc_bits > 0 && (acc & ((1U << static_cast<uint32_t>(acc_bits)) - 1U)) != 0U) {
        return std::nullopt;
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
