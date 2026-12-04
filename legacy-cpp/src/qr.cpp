#include "qr.hpp"

#include <algorithm>
#include <array>
#include <limits>
#include <sstream>

namespace aegislan {

namespace {

struct VersionSpec {
    int version;
    int size;
    int total_data_codewords;
    int ec_per_block;
    int num_blocks;
    int alignment_center;  // 0 if none (V1), otherwise single non-6 center (V2..V6)
    int remainder_bits;
};

constexpr std::array<VersionSpec, 6> kVersions = {{
    {1, 21, 19, 7, 1, 0, 0},
    {2, 25, 34, 10, 1, 18, 7},
    {3, 29, 55, 15, 1, 22, 7},
    {4, 33, 80, 20, 1, 26, 7},
    {5, 37, 108, 26, 1, 30, 7},
    {6, 41, 136, 18, 2, 34, 7},
}};

[[nodiscard]] uint8_t gf_mul(uint8_t x, uint8_t y) noexcept {
    uint8_t z = 0;
    for (int i = 7; i >= 0; --i) {
        z = static_cast<uint8_t>((z << 1U) ^ ((z >> 7U) * 0x11DU));
        if (((y >> static_cast<unsigned>(i)) & 1U) != 0U) {
            z ^= x;
        }
    }
    return z;
}

[[nodiscard]] std::vector<uint8_t> rs_compute_divisor(int degree) {
    std::vector<uint8_t> result(static_cast<size_t>(degree), 0U);
    result.back() = 1U;
    uint8_t root = 1U;
    for (int i = 0; i < degree; ++i) {
        for (int j = 0; j < degree; ++j) {
            const size_t ju = static_cast<size_t>(j);
            result[ju] = gf_mul(result[ju], root);
            if (j + 1 < degree) {
                result[ju] ^= result[ju + 1U];
            }
        }
        root = gf_mul(root, 0x02U);
    }
    return result;
}

[[nodiscard]] std::vector<uint8_t> rs_compute_remainder(const std::vector<uint8_t>& data,
                                                        const std::vector<uint8_t>& divisor) {
    std::vector<uint8_t> result(divisor.size(), 0U);
    for (const uint8_t b : data) {
        const uint8_t factor = static_cast<uint8_t>(b ^ result[0]);
        std::shift_left(result.begin(), result.end(), 1);
        result.back() = 0U;
        for (size_t i = 0; i < divisor.size(); ++i) {
            result[i] ^= gf_mul(divisor[i], factor);
        }
    }
    return result;
}

class BitBuffer {
public:
    void append_bits(uint32_t val, int len) {
        for (int i = len - 1; i >= 0; --i) {
            const uint8_t bit = static_cast<uint8_t>((val >> static_cast<unsigned>(i)) & 1U);
            if ((bit_len_ & 7U) == 0U) {
                bytes_.push_back(0U);
            }
            if (bit != 0U) {
                bytes_.back() |= static_cast<uint8_t>(1U << (7U - (bit_len_ & 7U)));
            }
            ++bit_len_;
        }
    }

    [[nodiscard]] size_t bit_length() const noexcept { return bit_len_; }
    [[nodiscard]] std::vector<uint8_t>& bytes() noexcept { return bytes_; }

private:
    std::vector<uint8_t> bytes_;
    size_t bit_len_{0};
};

class MatrixBuilder {
public:
    explicit MatrixBuilder(int sz)
        : size_(sz),
          modules_(static_cast<size_t>(sz * sz), 0U),
          is_func_(static_cast<size_t>(sz * sz), 0U) {}

    void set_function(int x, int y, bool dark) {
        if (x < 0 || y < 0 || x >= size_ || y >= size_) return;
        const size_t idx = static_cast<size_t>(y * size_ + x);
        modules_[idx] = dark ? 1U : 0U;
        is_func_[idx] = 1U;
    }

    void draw_finder(int cx, int cy) {
        for (int dy = -4; dy <= 4; ++dy) {
            for (int dx = -4; dx <= 4; ++dx) {
                const int dist = std::max(std::abs(dx), std::abs(dy));
                const int xx = cx + dx;
                const int yy = cy + dy;
                if (xx >= 0 && xx < size_ && yy >= 0 && yy < size_) {
                    set_function(xx, yy, dist != 2 && dist != 4);
                }
            }
        }
    }

    void draw_alignment(int cx, int cy) {
        for (int dy = -2; dy <= 2; ++dy) {
            for (int dx = -2; dx <= 2; ++dx) {
                const int dist = std::max(std::abs(dx), std::abs(dy));
                set_function(cx + dx, cy + dy, dist != 1);
            }
        }
    }

    void draw_function_patterns(const VersionSpec& spec) {
        // Timing patterns
        for (int i = 0; i < size_; ++i) {
            set_function(6, i, (i % 2) == 0);
            set_function(i, 6, (i % 2) == 0);
        }
        // Three finder patterns
        draw_finder(3, 3);
        draw_finder(size_ - 4, 3);
        draw_finder(3, size_ - 4);
        // Alignment pattern (for V2..V6 only center (c, c) avoids finders; (6, c) and (c, 6) overlap finders)
        if (spec.alignment_center != 0) {
            draw_alignment(spec.alignment_center, spec.alignment_center);
        }
        // Dark module
        set_function(8, size_ - 8, true);
        // Reserve format info modules
        draw_format_bits(0);
    }

    void draw_format_bits(int mask) {
        // ECL L = 01
        const int data = (1 << 3) | mask;
        int rem = data;
        for (int i = 0; i < 10; ++i) {
            rem = (rem << 1) ^ (((rem >> 9) & 1) * 0x537);
        }
        const int bits = ((data << 10) | rem) ^ 0x5412;

        for (int i = 0; i <= 5; ++i) {
            set_function(8, i, ((bits >> i) & 1) != 0);
        }
        set_function(8, 7, ((bits >> 6) & 1) != 0);
        set_function(8, 8, ((bits >> 7) & 1) != 0);
        set_function(7, 8, ((bits >> 8) & 1) != 0);
        for (int i = 9; i < 15; ++i) {
            set_function(14 - i, 8, ((bits >> i) & 1) != 0);
        }

        for (int i = 0; i < 8; ++i) {
            set_function(size_ - 1 - i, 8, ((bits >> i) & 1) != 0);
        }
        for (int i = 8; i < 15; ++i) {
            set_function(8, size_ - 15 + i, ((bits >> i) & 1) != 0);
        }
    }

    void place_codewords(const std::vector<uint8_t>& all_cw) {
        size_t bit_idx = 0;
        const size_t total_bits = all_cw.size() * 8U;
        for (int right = size_ - 1; right >= 1; right -= 2) {
            if (right == 6) {
                right = 5;
            }
            for (int vert = 0; vert < size_; ++vert) {
                for (int j = 0; j < 2; ++j) {
                    const int x = right - j;
                    const bool upward = (((right + 1) & 2) == 0);
                    const int y = upward ? (size_ - 1 - vert) : vert;
                    const size_t idx = static_cast<size_t>(y * size_ + x);
                    if (is_func_[idx] == 0U && bit_idx < total_bits) {
                        const uint8_t byte_val = all_cw[bit_idx >> 3U];
                        const uint8_t bit = static_cast<uint8_t>((byte_val >> (7U - (bit_idx & 7U))) & 1U);
                        modules_[idx] = bit;
                        ++bit_idx;
                    }
                }
            }
        }
    }

    void apply_mask(int mask) {
        for (int y = 0; y < size_; ++y) {
            for (int x = 0; x < size_; ++x) {
                const size_t idx = static_cast<size_t>(y * size_ + x);
                if (is_func_[idx] != 0U) continue;
                bool invert = false;
                switch (mask) {
                    case 0: invert = ((x + y) % 2) == 0; break;
                    case 1: invert = (y % 2) == 0; break;
                    case 2: invert = (x % 3) == 0; break;
                    case 3: invert = ((x + y) % 3) == 0; break;
                    case 4: invert = ((x / 3 + y / 2) % 2) == 0; break;
                    case 5: invert = ((x * y) % 2 + (x * y) % 3) == 0; break;
                    case 6: invert = (((x * y) % 2 + (x * y) % 3) % 2) == 0; break;
                    case 7: invert = (((x + y) % 2 + (x * y) % 3) % 2) == 0; break;
                    default: break;
                }
                if (invert) {
                    modules_[idx] ^= 1U;
                }
            }
        }
    }

    [[nodiscard]] int penalty_score() const noexcept {
        int penalty = 0;
        // Rule 1: Adjacent modules in row/column
        for (int y = 0; y < size_; ++y) {
            int run_len = 0;
            uint8_t run_color = 2;
            for (int x = 0; x < size_; ++x) {
                const uint8_t c = modules_[static_cast<size_t>(y * size_ + x)];
                if (c == run_color) {
                    ++run_len;
                    if (run_len == 5) penalty += 3;
                    else if (run_len > 5) penalty += 1;
                } else {
                    run_color = c;
                    run_len = 1;
                }
            }
        }
        for (int x = 0; x < size_; ++x) {
            int run_len = 0;
            uint8_t run_color = 2;
            for (int y = 0; y < size_; ++y) {
                const uint8_t c = modules_[static_cast<size_t>(y * size_ + x)];
                if (c == run_color) {
                    ++run_len;
                    if (run_len == 5) penalty += 3;
                    else if (run_len > 5) penalty += 1;
                } else {
                    run_color = c;
                    run_len = 1;
                }
            }
        }
        // Rule 2: 2x2 blocks
        for (int y = 0; y < size_ - 1; ++y) {
            for (int x = 0; x < size_ - 1; ++x) {
                const uint8_t c = modules_[static_cast<size_t>(y * size_ + x)];
                if (c == modules_[static_cast<size_t>(y * size_ + x + 1)] &&
                    c == modules_[static_cast<size_t>((y + 1) * size_ + x)] &&
                    c == modules_[static_cast<size_t>((y + 1) * size_ + x + 1)]) {
                    penalty += 3;
                }
            }
        }
        // Rule 4: Dark ratio
        int dark = 0;
        for (const uint8_t m : modules_) {
            if (m != 0U) ++dark;
        }
        const int total = size_ * size_;
        const int k = (std::abs(dark * 20 - total * 10) + total - 1) / total - 1;
        if (k > 0) {
            penalty += k * 10;
        }
        return penalty;
    }

    [[nodiscard]] std::vector<uint8_t> take_modules() { return modules_; }

private:
    int size_;
    std::vector<uint8_t> modules_;
    std::vector<uint8_t> is_func_;
};

}  // namespace

std::optional<QrCode> QrCode::encode_text(std::string_view text) {
    if (text.empty()) {
        return std::nullopt;
    }
    const VersionSpec* chosen = nullptr;
    for (const auto& spec : kVersions) {
        const size_t needed_bits = 4U + 8U + text.size() * 8U;
        if (needed_bits <= static_cast<size_t>(spec.total_data_codewords) * 8U) {
            chosen = &spec;
            break;
        }
    }
    if (chosen == nullptr) {
        return std::nullopt;
    }

    BitBuffer bb;
    bb.append_bits(0b0100U, 4);  // Byte mode
    bb.append_bits(static_cast<uint32_t>(text.size()), 8);
    for (const char c : text) {
        bb.append_bits(static_cast<uint8_t>(c), 8);
    }

    const size_t capacity_bits = static_cast<size_t>(chosen->total_data_codewords) * 8U;
    const size_t term_bits = std::min<size_t>(4U, capacity_bits - bb.bit_length());
    bb.append_bits(0U, static_cast<int>(term_bits));
    if ((bb.bit_length() & 7U) != 0U) {
        bb.append_bits(0U, static_cast<int>(8U - (bb.bit_length() & 7U)));
    }
    while (bb.bytes().size() < static_cast<size_t>(chosen->total_data_codewords)) {
        bb.append_bits(((bb.bytes().size() % 2U) == 0U) ? 0xECU : 0x11U, 8);
    }

    // Build data + ECC blocks (interleaved if num_blocks > 1)
    const auto divisor = rs_compute_divisor(chosen->ec_per_block);
    const size_t block_data_len =
        static_cast<size_t>(chosen->total_data_codewords / chosen->num_blocks);
    std::vector<std::vector<uint8_t>> data_blocks;
    std::vector<std::vector<uint8_t>> ec_blocks;
    for (int b = 0; b < chosen->num_blocks; ++b) {
        const size_t start = static_cast<size_t>(b) * block_data_len;
        std::vector<uint8_t> blk(
            bb.bytes().begin() + static_cast<std::ptrdiff_t>(start),
            bb.bytes().begin() + static_cast<std::ptrdiff_t>(start + block_data_len));
        auto ec = rs_compute_remainder(blk, divisor);
        data_blocks.push_back(std::move(blk));
        ec_blocks.push_back(std::move(ec));
    }

    std::vector<uint8_t> all_codewords;
    all_codewords.reserve(static_cast<size_t>(
        chosen->total_data_codewords + chosen->num_blocks * chosen->ec_per_block));
    for (size_t i = 0; i < block_data_len; ++i) {
        for (const auto& blk : data_blocks) {
            all_codewords.push_back(blk[i]);
        }
    }
    for (size_t i = 0; i < static_cast<size_t>(chosen->ec_per_block); ++i) {
        for (const auto& ec : ec_blocks) {
            all_codewords.push_back(ec[i]);
        }
    }

    MatrixBuilder base(chosen->size);
    base.draw_function_patterns(*chosen);
    base.place_codewords(all_codewords);

    int best_mask = 0;
    int best_penalty = std::numeric_limits<int>::max();
    std::vector<uint8_t> best_modules;
    for (int mask = 0; mask < 8; ++mask) {
        MatrixBuilder trial = base;
        trial.apply_mask(mask);
        trial.draw_format_bits(mask);
        const int pen = trial.penalty_score();
        if (pen < best_penalty) {
            best_penalty = pen;
            best_mask = mask;
            best_modules = trial.take_modules();
        }
    }
    (void)best_mask;

    QrCode qr;
    qr.size_ = chosen->size;
    qr.modules_ = std::move(best_modules);
    return qr;
}

bool QrCode::get(int x, int y) const noexcept {
    if (x < 0 || y < 0 || x >= size_ || y >= size_) {
        return false;
    }
    return modules_[static_cast<size_t>(y * size_ + x)] != 0U;
}

std::string QrCode::to_terminal_utf8(bool ansi_color, int quiet_zone) const {
    std::string out;
    for (int y = -quiet_zone; y < size_ + quiet_zone; y += 2) {
        out.append("  ");
        if (ansi_color) {
            out.append("\x1b[30;107m");
        }
        for (int x = -quiet_zone; x < size_ + quiet_zone; ++x) {
            const bool top = get(x, y);
            const bool bot = (y + 1 < size_ + quiet_zone) ? get(x, y + 1) : false;
            if (ansi_color) {
                // Black ink (fg) on bright white quiet background (bg)
                if (top && bot) {
                    out.append("█");
                } else if (top && !bot) {
                    out.append("▀");
                } else if (!top && bot) {
                    out.append("▄");
                } else {
                    out.append(" ");
                }
            } else {
                // Dark terminal fallback without ANSI escapes: light modules rendered as blocks
                if (!top && !bot) {
                    out.append("█");
                } else if (!top && bot) {
                    out.append("▀");
                } else if (top && !bot) {
                    out.append("▄");
                } else {
                    out.append(" ");
                }
            }
        }
        if (ansi_color) {
            out.append("\x1b[0m");
        }
        out.push_back('\n');
    }
    return out;
}

std::string QrCode::to_svg(int quiet_zone) const {
    const int dim = size_ + quiet_zone * 2;
    std::ostringstream oss;
    oss << "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 " << dim << ' ' << dim
        << "\" shape-rendering=\"crispEdges\">"
        << "<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>"
        << "<path fill=\"#0b101b\" d=\"";
    for (int y = 0; y < size_; ++y) {
        for (int x = 0; x < size_; ++x) {
            if (get(x, y)) {
                oss << 'M' << (x + quiet_zone) << ',' << (y + quiet_zone) << "h1v1h-1z";
            }
        }
    }
    oss << "\"/></svg>";
    return oss.str();
}

}  // namespace aegislan
