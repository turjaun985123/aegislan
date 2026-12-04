//! Port of the C++ `net_utils`: LAN interface enumeration
//! (getifaddrs on Unix, GetAdaptersAddresses on Windows — the C++
//! `net_utils_win.cpp` design), primary-interface selection,
//! hostname, and the TCP listener factory.

use crate::plat::{self, RawFd};
use crate::vfs::{make_error, ErrorCode, VResult};

#[derive(Clone, Debug)]
pub struct LanInterface {
    pub if_name: String,
    pub ip: String,
    pub broadcast: String,
}

/// The broadcast/destination member of ifaddrs: `ifa_ifu` on
/// Linux/Android, `ifa_dstaddr` on macOS (the same union slot).
#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
fn ifa_broadcast(ifa: &libc::ifaddrs) -> *mut libc::sockaddr {
    ifa.ifa_ifu
}
#[cfg(all(unix, target_os = "macos"))]
fn ifa_broadcast(ifa: &libc::ifaddrs) -> *mut libc::sockaddr {
    ifa.ifa_dstaddr
}

#[cfg(unix)]
fn ipv4_to_string(addr: &libc::sockaddr_in) -> Option<String> {
    // s_addr bytes sit in memory in dotted order (network byte order);
    // to_ne_bytes reads them back exactly as stored.
    let b = addr.sin_addr.s_addr.to_ne_bytes();
    Some(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]))
}

fn ipv6_bytes_to_string(bytes: &[u8; 16]) -> String {
    let mut groups = [0u16; 8];
    for i in 0..8 {
        groups[i] = u16::from_be_bytes([bytes[i * 2], bytes[i * 2 + 1]]);
    }
    // Find the longest run of zero groups (>= 2) for "::" compression.
    let mut best_start: Option<usize> = None;
    let mut best_len = 0usize;
    let mut i = 0usize;
    while i < 8 {
        if groups[i] == 0 {
            let start = i;
            while i < 8 && groups[i] == 0 {
                i += 1;
            }
            if i - start > best_len {
                best_len = i - start;
                best_start = Some(start);
            }
        } else {
            i += 1;
        }
    }
    let mut out = String::new();
    let mut idx = 0usize;
    while idx < 8 {
        if best_len >= 2 && best_start == Some(idx) {
            if !out.is_empty() && !out.ends_with(':') {
                out.push(':');
            }
            out.push(':');
            idx += best_len;
            continue;
        }
        if !out.is_empty() && !out.ends_with(':') {
            out.push(':');
        }
        out.push_str(&format!("{:x}", groups[idx]));
        idx += 1;
    }
    if out.is_empty() {
        out.push_str("::");
    }
    out
}

#[cfg(unix)]
pub fn discover_lan_interfaces() -> Vec<LanInterface> {
    let mut out = Vec::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut head) } != 0 || head.is_null() {
        return out;
    }
    let mut cur = head;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() {
            continue;
        }
        let flags = ifa.ifa_flags;
        if flags & (libc::IFF_UP as u32) == 0 {
            continue;
        }
        if flags & (libc::IFF_LOOPBACK as u32) != 0 {
            continue;
        }
        let addr = unsafe { &*ifa.ifa_addr };
        if addr.sa_family as i32 != libc::AF_INET {
            continue;
        }
        let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
        let ip = match ipv4_to_string(sin) {
            Some(s) => s,
            None => continue,
        };
        let baddr = ifa_broadcast(ifa);
        let broadcast = if !baddr.is_null()
            && unsafe { (*baddr).sa_family as i32 } == libc::AF_INET
        {
            let bsin = unsafe { &*(baddr as *const libc::sockaddr_in) };
            ipv4_to_string(bsin).unwrap_or_default()
        } else {
            String::new()
        };
        let if_name = if ifa.ifa_name.is_null() {
            "net".to_string()
        } else {
            unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }
                .to_string_lossy()
                .into_owned()
        };
        out.push(LanInterface {
            if_name,
            ip,
            broadcast,
        });
    }
    unsafe { libc::freeifaddrs(head) };
    out
}

/// Windows enumeration via GetAdaptersAddresses (the getifaddrs
/// analogue, mirroring `net_utils_win.cpp`): adapters that are up and
/// not loopback, their IPv4 unicast addresses, and a broadcast
/// address derived from the address + OnLinkPrefixLength.
#[cfg(windows)]
pub fn discover_lan_interfaces() -> Vec<LanInterface> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    let mut out = Vec::new();
    if !plat::net_init() {
        return out;
    }
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    const ERROR_BUFFER_OVERFLOW_RAW: u32 = 111;
    let mut size: u32 = 16 * 1024;
    let mut buffer: Vec<u8> = Vec::new();
    let mut rc = ERROR_BUFFER_OVERFLOW_RAW;
    for _ in 0..3 {
        if rc != ERROR_BUFFER_OVERFLOW_RAW {
            break;
        }
        buffer = vec![0u8; size as usize];
        rc = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null_mut(),
                buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
    }
    if rc != 0 {
        return out;
    }
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_OPER_STATUS_UP: i32 = 1;
    unsafe {
        let mut adapter = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !adapter.is_null() {
            let a = &*adapter;
            adapter = a.Next;
            if a.OperStatus.0 != IF_OPER_STATUS_UP {
                continue;
            }
            if a.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            // FriendlyName is a NUL-terminated UTF-16 string.
            let if_name = if a.FriendlyName.is_null() {
                "net".to_string()
            } else {
                let mut len = 0usize;
                while *a.FriendlyName.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(a.FriendlyName, len);
                let s = String::from_utf16_lossy(slice);
                if s.is_empty() {
                    "net".to_string()
                } else {
                    s
                }
            };
            let mut uni = a.FirstUnicastAddress;
            while !uni.is_null() {
                let u = &*uni;
                uni = u.Next;
                let sockaddr = u.Address.lpSockaddr;
                if sockaddr.is_null() {
                    continue;
                }
                if (*sockaddr).sa_family != AF_INET {
                    continue;
                }
                // sockaddr_in: family(2) port(2) addr(4) — read the
                // IPv4 bytes straight out of the address block.
                let raw = sockaddr as *const u8;
                let ip = format!(
                    "{}.{}.{}.{}",
                    *raw.add(4),
                    *raw.add(5),
                    *raw.add(6),
                    *raw.add(7)
                );
                let prefix = u.OnLinkPrefixLength as u32;
                let broadcast = if prefix <= 32 {
                    let mask: u32 = if prefix == 0 {
                        0
                    } else {
                        u32::MAX << (32 - prefix)
                    };
                    let host = u32::from_be_bytes([*raw.add(4), *raw.add(5), *raw.add(6), *raw.add(7)]);
                    let b = (host | !mask).to_be_bytes();
                    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
                } else {
                    String::new()
                };
                out.push(LanInterface {
                    if_name: if_name.clone(),
                    ip,
                    broadcast,
                });
            }
        }
    }
    out
}

pub fn primary_lan_interface(interfaces: &[LanInterface]) -> Option<LanInterface> {
    let mut best: Option<&LanInterface> = None;
    for iface in interfaces {
        if iface.ip.starts_with("169.254.") || iface.ip.starts_with("0.") {
            continue;
        }
        if best.is_none() {
            best = Some(iface);
        }
        if !iface.broadcast.is_empty() {
            return Some(iface.clone());
        }
    }
    if let Some(b) = best {
        return Some(b.clone());
    }
    interfaces.first().cloned()
}

#[cfg(unix)]
pub fn local_hostname() -> String {
    let mut buf = [0u8; 256];
    let rc = unsafe {
        libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len())
    };
    if rc == 0 {
        let cstr = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr() as *const libc::c_char) };
        let s = cstr.to_string_lossy().into_owned();
        if !s.is_empty() {
            return s;
        }
    }
    "aegislan-host".to_string()
}

#[cfg(windows)]
pub fn local_hostname() -> String {
    use windows_sys::Win32::Networking::WinSock::gethostname;
    if !plat::net_init() {
        return "aegislan-host".to_string();
    }
    let mut buf = [0u8; 256];
    let rc = unsafe { gethostname(buf.as_mut_ptr(), buf.len() as i32) };
    if rc == 0 {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[..end]).into_owned();
        if !s.is_empty() {
            return s;
        }
    }
    "aegislan-host".to_string()
}

/// Create a non-blocking TCP listener, mirroring create_tcp_listener:
/// getaddrinfo with AI_PASSIVE|AI_NUMERICHOST first, retry without
/// NUMERICHOST; first address that binds + listens wins.
/// SOCK_CLOEXEC|SOCK_NONBLOCK for the listener's socket(2) type word
/// on Linux/Android; macOS spells neither, so create_tcp_listener's
/// caller applies both via fcntl there instead.
#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
fn listener_sock_flags() -> libc::c_int {
    libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK
}
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn listener_sock_flags() -> libc::c_int {
    0
}

#[cfg(unix)]
pub fn create_tcp_listener(bind_host: &str, port: u16) -> VResult<RawFd> {
    for numeric_only in [true, false] {
        let fd = try_listener_with(bind_host, port, numeric_only)?;
        match fd {
            Some(fd) => return Ok(fd),
            None => continue,
        }
    }
    Err(make_error(
        ErrorCode::IoError,
        format!("Unable to bind {bind_host}:{port}"),
    ))
}

#[cfg(unix)]
fn try_listener_with(bind_host: &str, port: u16, numeric_only: bool) -> VResult<Option<RawFd>> {
    let host_c = std::ffi::CString::new(bind_host)
        .map_err(|_| make_error(ErrorCode::InvalidArgument, "Invalid bind host"))?;
    let port_s = std::ffi::CString::new(port.to_string()).unwrap();
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = libc::AF_UNSPEC;
    hints.ai_socktype = libc::SOCK_STREAM;
    hints.ai_flags = libc::AI_PASSIVE | if numeric_only { libc::AI_NUMERICHOST } else { 0 };
    let mut list: *mut libc::addrinfo = std::ptr::null_mut();
    let rc = unsafe {
        libc::getaddrinfo(
            host_c.as_ptr(),
            port_s.as_ptr(),
            &hints,
            &mut list,
        )
    };
    if rc != 0 || list.is_null() {
        if numeric_only {
            return Ok(None);
        }
        return Err(make_error(
            ErrorCode::InvalidArgument,
            format!("Unable to resolve bind host {bind_host}"),
        ));
    }
    let mut result: Option<RawFd> = None;
    let mut cur = list;
    while !cur.is_null() {
        let ai = unsafe { &*cur };
        cur = ai.ai_next;
        let fd = unsafe {
            libc::socket(
                ai.ai_family,
                ai.ai_socktype | listener_sock_flags(),
                ai.ai_protocol,
            )
        };
        if fd < 0 {
            continue;
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        unsafe {
            // macOS socket(2) type has no SOCK_CLOEXEC/SOCK_NONBLOCK:
            // set both via fcntl instead (same end state).
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            let fl = libc::fcntl(fd, libc::F_GETFL);
            if fl >= 0 {
                libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
            }
        }
        let on: libc::c_int = 1;
        unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_REUSEADDR,
                &on as *const libc::c_int as *const libc::c_void,
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
        let brc = unsafe { libc::bind(fd, ai.ai_addr, ai.ai_addrlen) };
        if brc != 0 {
            unsafe { libc::close(fd) };
            continue;
        }
        if unsafe { libc::listen(fd, libc::SOMAXCONN) } != 0 {
            unsafe { libc::close(fd) };
            continue;
        }
        result = Some(fd);
        break;
    }
    unsafe { libc::freeaddrinfo(list) };
    Ok(result)
}

/// Windows listener: std::net resolves the bind host (numeric first
/// through the same defaulting upstream), then the socket is taken
/// raw and switched to non-blocking Winsock operation — the
/// poll-loop accept design needs a non-blocking listener exactly
/// like the Unix one (C++ `net_utils_win.cpp` parity).
#[cfg(windows)]
pub fn create_tcp_listener(bind_host: &str, port: u16) -> VResult<RawFd> {
    use std::net::ToSocketAddrs;
    use std::os::windows::io::IntoRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        ioctlsocket, setsockopt, FIONBIO, SOCKET, SOL_SOCKET, SO_REUSEADDR,
    };
    if !plat::net_init() {
        return Err(make_error(
            ErrorCode::IoError,
            format!("Unable to bind {bind_host}:{port}"),
        ));
    }
    let addrs: Vec<std::net::SocketAddr> = (bind_host, port)
        .to_socket_addrs()
        .map(|it| it.collect())
        .unwrap_or_default();
    for addr in addrs {
        let listener = match std::net::TcpListener::bind(addr) {
            Ok(l) => l,
            Err(_) => continue,
        };
        let raw = listener.into_raw_socket();
        let sock = raw as SOCKET;
        unsafe {
            let on: i32 = 1;
            setsockopt(
                sock,
                SOL_SOCKET as i32,
                SO_REUSEADDR as i32,
                &on as *const i32 as *const u8,
                4,
            );
            let mut nb: u32 = 1;
            if ioctlsocket(sock, FIONBIO as i32, &mut nb) != 0 {
                plat::close_socket(raw as RawFd);
                continue;
            }
        }
        return Ok(raw as RawFd);
    }
    Err(make_error(
        ErrorCode::IoError,
        format!("Unable to bind {bind_host}:{port}"),
    ))
}

/// TCP_NODELAY + whole-second recv/send timeouts; true iff both timeout
/// setsockopts succeeded.
#[cfg(unix)]
pub fn configure_client_socket(fd: RawFd, recv_timeout_sec: i64, send_timeout_sec: i64) -> bool {
    let on: libc::c_int = 1;
    unsafe {
        libc::setsockopt(
            fd,
            libc::IPPROTO_TCP,
            libc::TCP_NODELAY,
            &on as *const libc::c_int as *const libc::c_void,
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
    let mut ok = true;
    for (opt, secs) in [
        (libc::SO_RCVTIMEO, recv_timeout_sec),
        (libc::SO_SNDTIMEO, send_timeout_sec),
    ] {
        let tv = libc::timeval {
            tv_sec: secs as libc::time_t,
            tv_usec: 0,
        };
        let rc = unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                opt,
                &tv as *const libc::timeval as *const libc::c_void,
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        if rc != 0 {
            ok = false;
        }
    }
    ok
}

/// Windows client socket setup (C++ parity): TCP_NODELAY plus
/// SO_RCVTIMEO / SO_SNDTIMEO as DWORD milliseconds.
#[cfg(windows)]
pub fn configure_client_socket(fd: RawFd, recv_timeout_sec: i64, send_timeout_sec: i64) -> bool {
    use windows_sys::Win32::Networking::WinSock::{
        setsockopt, IPPROTO_TCP, SOCKET, SOL_SOCKET, SO_RCVTIMEO, SO_SNDTIMEO, TCP_NODELAY,
    };
    let sock = fd as SOCKET;
    let on: i32 = 1;
    unsafe {
        setsockopt(
            sock,
            IPPROTO_TCP as i32,
            TCP_NODELAY as i32,
            &on as *const i32 as *const u8,
            4,
        );
    }
    let mut ok = true;
    for (opt, secs) in [(SO_RCVTIMEO, recv_timeout_sec), (SO_SNDTIMEO, send_timeout_sec)] {
        let ms: u32 = (secs.max(0) as u64 * 1000).min(u32::MAX as u64) as u32;
        let rc = unsafe {
            setsockopt(
                sock,
                SOL_SOCKET as i32,
                opt as i32,
                &ms as *const u32 as *const u8,
                4,
            )
        };
        if rc != 0 {
            ok = false;
        }
    }
    ok
}

#[cfg(unix)]
pub fn peer_ip(fd: RawFd) -> String {
    let mut addr: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let rc = unsafe {
        libc::getpeername(
            fd,
            &mut addr as *mut libc::sockaddr_storage as *mut libc::sockaddr,
            &mut len,
        )
    };
    if rc != 0 {
        return "unknown".to_string();
    }
    let family = addr.ss_family as i32;
    if family == libc::AF_INET {
        let sin = unsafe { &*(&addr as *const libc::sockaddr_storage as *const libc::sockaddr_in) };
        ipv4_to_string(sin).unwrap_or_else(|| "unknown".to_string())
    } else if family == libc::AF_INET6 {
        let sin6 =
            unsafe { &*(&addr as *const libc::sockaddr_storage as *const libc::sockaddr_in6) };
        ipv6_bytes_to_string(&sin6.sin6_addr.s6_addr)
    } else {
        "unknown".to_string()
    }
}

/// Windows peer address: getpeername into a plain byte buffer and
/// read the sockaddr layout directly (family @0, IPv4 @4..8,
/// IPv6 address @8..24).
#[cfg(windows)]
pub fn peer_ip(fd: RawFd) -> String {
    use windows_sys::Win32::Networking::WinSock::{getpeername, SOCKADDR, SOCKET};
    let mut buf = [0u8; 128];
    let mut len = buf.len() as i32;
    let rc = unsafe {
        getpeername(
            fd as SOCKET,
            buf.as_mut_ptr() as *mut SOCKADDR,
            &mut len,
        )
    };
    if rc != 0 || len < 2 {
        return "unknown".to_string();
    }
    let family = u16::from_ne_bytes([buf[0], buf[1]]);
    if family == 2 {
        format!("{}.{}.{}.{}", buf[4], buf[5], buf[6], buf[7])
    } else if family == 23 {
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&buf[8..24]);
        ipv6_bytes_to_string(&bytes)
    } else {
        "unknown".to_string()
    }
}
