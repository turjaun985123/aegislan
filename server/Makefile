# AegisLAN — single-binary LAN vault
# Plain Makefile by design: no build-system dependency beyond a C++23 compiler.

CXX      ?= g++
PYTHON   ?= python3
BUILD    := build
BIN      := $(BUILD)/aegislan
SRC_DIR  := src
WEB_DIR  := web
TEST_BIN := $(BUILD)/aegislan_tests
AUTH_TEST_BIN := $(BUILD)/test_auth
WEB_HDR  := $(BUILD)/web_assets.hpp
EMBED    := ../tools/embed_web.py

SRCS := $(filter-out $(SRC_DIR)/%_win.cpp,$(wildcard $(SRC_DIR)/*.cpp))
OBJS := $(patsubst $(SRC_DIR)/%.cpp,$(BUILD)/%.o,$(SRCS))
DEPS := $(OBJS:.o=.d)

CPPFLAGS += -I$(SRC_DIR) -I$(BUILD) -D_FILE_OFFSET_BITS=64 -D_GNU_SOURCE
CXXFLAGS ?= -std=c++23 -O2 -g
# -fcf-protection is an x86-only option: gate it on the compiler's target
# machine so aarch64 (Linux ARM runners, NDK clang) builds are not broken
# by a flag meant for x86 CET.
CXX_MACHINE := $(shell $(CXX) -dumpmachine 2>/dev/null)
ifneq (,$(findstring x86_64,$(CXX_MACHINE)))
CF_PROTECT := -fcf-protection=full
else
CF_PROTECT :=
endif
CXXFLAGS += -pipe -Wall -Wextra -Wpedantic -Wshadow -Wformat=2 \
            -fstack-protector-strong -fstack-clash-protection $(CF_PROTECT) \
            -fno-omit-frame-pointer -D_GLIBCXX_ASSERTIONS
LDFLAGS  += -pthread
HARDEN_LDFLAGS := -Wl,-z,relro,-z,now,-z,noexecstack -Wl,--as-needed -pie

.PHONY: all release debug sanitize sanitize-test test integration clean run help

all: $(BIN)

release: CXXFLAGS := -std=c++23 -O3 -DNDEBUG -pipe -Wall -Wextra -Wpedantic \
                     -fstack-protector-strong -fstack-clash-protection $(CF_PROTECT) \
                     -fno-omit-frame-pointer -flto -D_FORTIFY_SOURCE=3
release: LDFLAGS += $(HARDEN_LDFLAGS) -flto
release: clean $(BIN)

debug: CXXFLAGS := -std=c++23 -O0 -g3 -pipe -Wall -Wextra -Wpedantic -Wshadow \
                   -fstack-protector-strong -D_GLIBCXX_ASSERTIONS
debug: clean $(BIN)

sanitize: CXXFLAGS := -std=c++23 -O1 -g -pipe -Wall -Wextra -Wpedantic \
                      -fsanitize=address,undefined -fno-omit-frame-pointer
sanitize: LDFLAGS += -fsanitize=address,undefined
sanitize: clean $(BIN)

# Sanitized build of everything the test suite exercises: the server binary
# (same $(BIN) path as `sanitize`, so a following `make integration` reuses
# it) plus both unit-test binaries, all with the same ASan+UBSan flags as
# `sanitize`. Target-specific flags propagate to all prerequisites
# ($(OBJS), $(TEST_BIN) and $(AUTH_TEST_BIN)), mirroring `sanitize`.
# Build only — CI runs the binaries itself so it can set
# ASAN_OPTIONS/UBSAN_OPTIONS for the run steps.
sanitize-test: CXXFLAGS := -std=c++23 -O1 -g -pipe -Wall -Wextra -Wpedantic \
                      -fsanitize=address,undefined -fno-omit-frame-pointer
sanitize-test: LDFLAGS += -fsanitize=address,undefined
sanitize-test: clean $(BIN) $(TEST_BIN) $(AUTH_TEST_BIN)

$(BIN): $(OBJS)
	$(CXX) $(OBJS) -o $@ $(LDFLAGS) $(HARDEN_LDFLAGS)
	@printf '  built  %s\n' "$@"

$(BUILD)/%.o: $(SRC_DIR)/%.cpp $(WEB_HDR)
	@mkdir -p $(BUILD)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) -MMD -MP -c $< -o $@

$(WEB_HDR): $(EMBED) $(shell find $(WEB_DIR) -type f 2>/dev/null)
	@mkdir -p $(BUILD)
	$(PYTHON) $(EMBED) --web $(WEB_DIR) --out $@

$(TEST_BIN): tests/test_core.cpp $(WEB_HDR)
	@mkdir -p $(BUILD)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) tests/test_core.cpp $(SRC_DIR)/safe_vfs.cpp $(SRC_DIR)/safe_vfs_common.cpp \
		$(SRC_DIR)/http_parser.cpp $(SRC_DIR)/net_utils.cpp $(SRC_DIR)/logger.cpp \
		-o $@ $(LDFLAGS)

# Auth tests: auth.cpp's non-header deps today are only the header-only
# safe_types/config helpers; logger/net_utils are linked defensively (fixed-
# string security logging may land there), and a standalone sha256 TU is
# picked up automatically if Seat A's hash-keyed sessions add one.
$(AUTH_TEST_BIN): tests/test_auth.cpp $(SRC_DIR)/auth.cpp
	@mkdir -p $(BUILD)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) tests/test_auth.cpp $(SRC_DIR)/auth.cpp \
		$(SRC_DIR)/logger.cpp $(SRC_DIR)/net_utils.cpp \
		$(wildcard $(SRC_DIR)/sha256.cpp) \
		-o $@ $(LDFLAGS)

test: $(TEST_BIN) $(AUTH_TEST_BIN)
	@$(TEST_BIN)
	@$(AUTH_TEST_BIN)

integration: $(BIN)
	@AEGISLAN_BIN="$(abspath $(BIN))" bash tests/integration.sh

run: $(BIN)
	@./$(BIN)

clean:
	rm -rf $(BUILD)

help:
	@printf 'AegisLAN build targets\n'
	@printf '  make            optimised build with hardening flags\n'
	@printf '  make release    LTO + FORTIFY_SOURCE=3 hardened release build\n'
	@printf '  make debug      unoptimised build with debug symbols\n'
	@printf '  make sanitize   AddressSanitizer + UBSan build\n'
	@printf '  make sanitize-test  ASan + UBSan build of server and unit tests\n'
	@printf '  make test       compile and run the unit tests\n' \
		'  make integration  run the end-to-end HTTP probe\n'
	@printf '  make clean      remove build artifacts\n'

-include $(DEPS)
