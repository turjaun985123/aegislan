#pragma once

// Shared internals for the two SafeVfs backends (safe_vfs.cpp for POSIX,
// safe_vfs_win.cpp for Windows) and safe_vfs_common.cpp. Keeping the
// constants and the staging-name predicate in exactly one place means the
// backends cannot drift apart on the security-relevant details.

#include <cstddef>
#include <string_view>

namespace aegislan::vfs_detail {

inline constexpr std::string_view kTmpPrefix = ".aegislan_tmp_";
inline constexpr size_t kMaxPathDepth = 64;
inline constexpr size_t kMaxPathLength = 2048;
// Staging-name random suffix entropy (16 bytes -> 32 hex chars).
inline constexpr size_t kStagingRandomBytes = 16;
inline constexpr int kStagingCreateAttempts = 8;
// Hard bound on entries in a single recursive delete.
inline constexpr size_t kMaxDeleteEntries = 100000;

[[nodiscard]] inline bool is_internal_temp_name(std::string_view name) noexcept {
    return name.starts_with(kTmpPrefix);
}

[[nodiscard]] inline int hex_val(char c) noexcept {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

}  // namespace aegislan::vfs_detail
