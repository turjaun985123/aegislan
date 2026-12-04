//! Port of the C++ `net_utils`: LAN interface enumeration (getifaddrs),
//! primary-interface selection, hostname, and the TCP listener factory.

use crate::vfs::{make_error, ErrorCode, VResult};
use std::os::unix::io::RawFd;

#[derive(Clone, Debug)]
pub struct LanInterface {
    pub if_name: String,
    pub ip: String,
    pub broadcast: String,
}

/// The broadcast/destination member of ifaddrs: `ifa_ifu` on
/// Linux/Android, `ifa_dstaddr` on macOS (the same union slot).
#[cfg(any(target_os = "linux", target_os = "android"))]
fn ifa_broadcast(ifa: &libc::ifaddrs) -> *mut libc::sockaddr {
    ifa.ifa_ifu
}
#[cfg(target_os = "macos")]
fn ifa_broadcast(ifa: &libc::ifaddrs) -> *mut libc::sockaddr {
    ifa.ifa_dstaddr
}

fn ipv4_to_string(addr: &libc::sockaddr_in) -> Option<String> {
    // s_addr bytes sit in memory in dotted order (network byte order);
    // to_ne_bytes reads them back exactly as stored.
    let b = addr.sin_addr.s_addr.to_ne_bytes();
    Some(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]))
}

fn ipv6_to_string(addr: &libc::sockaddr_in6) -> String {
    let bytes = addr.sin6_addr.s6_addr;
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

/// Create a non-blocking TCP listener, mirroring create_tcp_listener:
/// getaddrinfo with AI_PASSIVE|AI_NUMERICHOST first, retry without
/// NUMERICHOST; first address that binds + listens wins.
/// SOCK_CLOEXEC|SOCK_NONBLOCK for the listener's socket(2) type word
/// on Linux/Android; macOS spells neither, so create_tcp_listener's
/// caller applies both via fcntl there instead.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn listener_sock_flags() -> libc::c_int {
    libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn listener_sock_flags() -> libc::c_int {
    0
}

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

/// TCP_NODELAY + whole-second recv/send timeouts; true iff both timeout
/// setsockopts succeeded.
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
        ipv6_to_string(sin6)
    } else {
        "unknown".to_string()
    }
}
