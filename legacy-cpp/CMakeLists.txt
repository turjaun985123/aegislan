cmake_minimum_required(VERSION 3.20)
project(aegislan LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

if(NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE Release CACHE STRING "Build type" FORCE)
endif()

find_package(Threads REQUIRED)
find_package(Python3 REQUIRED COMPONENTS Interpreter)

set(WEB_DIR ${CMAKE_CURRENT_SOURCE_DIR}/web)
set(WEB_HEADER ${CMAKE_CURRENT_BINARY_DIR}/web_assets.hpp)
file(GLOB_RECURSE WEB_ASSETS CONFIGURE_DEPENDS ${WEB_DIR}/*)

add_custom_command(
    OUTPUT ${WEB_HEADER}
    COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/../tools/embed_web.py
            --web ${WEB_DIR} --out ${WEB_HEADER}
    DEPENDS ${WEB_ASSETS} ${CMAKE_CURRENT_SOURCE_DIR}/../tools/embed_web.py
    COMMENT "Embedding AegisLAN web assets"
    VERBATIM)

add_custom_target(aegislan_web_assets DEPENDS ${WEB_HEADER})

# Platform backends: safe_vfs and net_utils each have a POSIX and a
# Windows implementation behind the same headers (see plat_compat.hpp).
# Exactly one of each pair is compiled per platform; the shared VFS logic
# lives in safe_vfs_common.cpp on both.
if(WIN32)
    set(AEGISLAN_VFS_BACKEND src/safe_vfs_win.cpp)
    set(AEGISLAN_NET_BACKEND src/net_utils_win.cpp)
else()
    set(AEGISLAN_VFS_BACKEND src/safe_vfs.cpp)
    set(AEGISLAN_NET_BACKEND src/net_utils.cpp)
endif()

add_executable(aegislan
    ${WEB_HEADER}
    src/auth.cpp
    src/discovery.cpp
    src/http_parser.cpp
    src/http_server.cpp
    src/logger.cpp
    src/main.cpp
    src/qr.cpp
    src/router.cpp
    src/safe_vfs_common.cpp
    ${AEGISLAN_NET_BACKEND}
    ${AEGISLAN_VFS_BACKEND})

target_include_directories(aegislan PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src ${CMAKE_CURRENT_BINARY_DIR})
target_compile_options(aegislan PRIVATE
    -Wall -Wextra -Wpedantic -Wshadow -Wformat=2
    -fstack-protector-strong
    -fno-omit-frame-pointer)
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    # GNU/Linux-only hardening: x86 CET flag, GNU ld -z options and the
    # libstdc++ assertion macro mean nothing to (or break) the macOS and
    # Android NDK toolchains, which share this file for the v2.1.0 matrix.
    target_compile_options(aegislan PRIVATE
        -fstack-clash-protection -D_GLIBCXX_ASSERTIONS)
    if(CMAKE_SYSTEM_PROCESSOR MATCHES "^(x86_64|AMD64)$")
        target_compile_options(aegislan PRIVATE -fcf-protection=full)
    endif()
    target_link_options(aegislan PRIVATE -Wl,-z,relro,-z,now,-z,noexecstack -Wl,--as-needed)
endif()
target_link_libraries(aegislan PRIVATE Threads::Threads)
if(WIN32)
    # Winsock, BCrypt (CSPRNG), the NT native API (handle-relative VFS
    # opens) and IP Helper (adapter enumeration for discovery).
    target_link_libraries(aegislan PRIVATE ws2_32 bcrypt ntdll iphlpapi)
    target_compile_definitions(aegislan PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX)
endif()
add_dependencies(aegislan aegislan_web_assets)

install(TARGETS aegislan RUNTIME DESTINATION bin)
