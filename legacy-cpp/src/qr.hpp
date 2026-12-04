#pragma once

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace aegislan {

class QrCode {
public:
    [[nodiscard]] static std::optional<QrCode> encode_text(std::string_view text);

    [[nodiscard]] int size() const noexcept { return size_; }
    [[nodiscard]] bool get(int x, int y) const noexcept;

    // Compact UTF-8 terminal rendering using Unicode half-blocks (2 rows per line).
    [[nodiscard]] std::string to_terminal_utf8(bool ansi_color = true, int quiet_zone = 2) const;

    // Clean standalone SVG markup (usable directly in /api/qr.svg).
    [[nodiscard]] std::string to_svg(int quiet_zone = 2) const;

private:
    int size_{0};
    std::vector<uint8_t> modules_;
};

}  // namespace aegislan
