//! Port of the C++ `safe_vfs` (POSIX backend + common logic): a pinned
//! root fd and an O_NOFOLLOW openat chain for every operation, so neither
//! `..` segments nor symlinks (in any component, including the last) can
//! escape the vault. Validation rules and error strings mirror
//! `safe_vfs_common.cpp` exactly.

use crate::util::{bytes_to_hex, csprng_bytes, to_lower_ascii};
use std::ffi::CString;
use std::os::unix::io::RawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub const MAX_PATH_LENGTH: usize = 2048;
pub const MAX_PATH_DEPTH: usize = 64;
pub const MAX_LIST_ENTRIES: usize = 10001;
pub const MAX_DELETE_ENTRIES: usize = 100000;
pub const TMP_PREFIX: &str = ".aegislan_tmp_";
const STAGING_CREATE_ATTEMPTS: usize = 8;
const STAGING_RANDOM_BYTES: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrorCode {
    Ok,
    NotFound,
    PermissionDenied,
    PathTraversal,
    SymlinkBlocked,
    HiddenBlocked,
    Forbidden,
    AlreadyExists,
    NotDirectory,
    NotRegularFile,
    PayloadTooLarge,
    BadRequest,
    Unauthorized,
    RateLimited,
    Timeout,
    InvalidArgument,
    IoError,
    InternalError,
}

#[derive(Clone, Debug)]
pub struct VfsError {
    pub code: ErrorCode,
    pub message: String,
}

pub type VResult<T> = Result<T, VfsError>;

pub fn make_error(code: ErrorCode, message: impl Into<String>) -> VfsError {
    VfsError {
        code,
        message: message.into(),
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Address of the thread-local errno cell, spelled per libc flavour.
/// Used by the readdir loops, which must zero errno before the call to
/// distinguish end-of-directory from a real error.
#[cfg(target_os = "linux")]
fn errno_slot() -> *mut i32 {
    unsafe { libc::__errno_location() }
}
#[cfg(target_os = "android")]
fn errno_slot() -> *mut i32 {
    unsafe { libc::__errno() }
}
#[cfg(target_os = "macos")]
fn errno_slot() -> *mut i32 {
    unsafe { libc::__error() }
}

/// fdatasync(2) where the platform has it. macOS has no fdatasync:
/// F_FULLFSYNC is its stronger equivalent (the C++ macOS build made the
/// same choice), with fsync as fallback for filesystems refusing it.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn sync_data_fd(fd: RawFd) -> i32 {
    unsafe { libc::fdatasync(fd) }
}
#[cfg(target_os = "macos")]
fn sync_data_fd(fd: RawFd) -> i32 {
    if unsafe { libc::fcntl(fd, libc::F_FULLFSYNC) } == 0 {
        0
    } else {
        unsafe { libc::fsync(fd) }
    }
}
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
fn sync_data_fd(fd: RawFd) -> i32 {
    unsafe { libc::fsync(fd) }
}

pub fn map_errno(err: i32, context: &str) -> VfsError {
    let code = match err {
        libc::ELOOP => ErrorCode::SymlinkBlocked,
        libc::ENOENT => ErrorCode::NotFound,
        libc::ENOTDIR => ErrorCode::NotDirectory,
        libc::EACCES | libc::EPERM => ErrorCode::PermissionDenied,
        libc::EEXIST => ErrorCode::AlreadyExists,
        _ => ErrorCode::IoError,
    };
    let message = match code {
        ErrorCode::SymlinkBlocked => format!("{context}: symbolic link blocked"),
        ErrorCode::NotFound => format!("{context}: path not found"),
        ErrorCode::NotDirectory => format!("{context}: expected directory"),
        ErrorCode::PermissionDenied => format!("{context}: permission denied"),
        ErrorCode::AlreadyExists => format!("{context}: already exists"),
        _ => {
            let desc = unsafe {
                let p = libc::strerror(err);
                if p.is_null() {
                    "unknown error".to_string()
                } else {
                    std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            format!("{context}: {desc}")
        }
    };
    VfsError { code, message }
}

fn is_internal_temp_name(name: &str) -> bool {
    name.starts_with(TMP_PREFIX)
}

fn stat_mtime_ms(st: &libc::stat) -> i64 {
    st.st_mtime * 1000 + st.st_mtime_nsec / 1_000_000
}

// The S_IF* constants are mode_t: u32 on Linux/Android, u16 on macOS —
// normalise to the u32 the helpers take.
fn is_reg(mode: u32) -> bool {
    (mode & (libc::S_IFMT as u32)) == (libc::S_IFREG as u32)
}
fn is_dir(mode: u32) -> bool {
    (mode & (libc::S_IFMT as u32)) == (libc::S_IFDIR as u32)
}
fn is_lnk(mode: u32) -> bool {
    (mode & (libc::S_IFMT as u32)) == (libc::S_IFLNK as u32)
}

struct Fd(RawFd);

impl Fd {
    fn get(&self) -> RawFd {
        self.0
    }
    fn release(mut self) -> RawFd {
        let fd = self.0;
        self.0 = -1;
        fd
    }
    fn close_now(&mut self) {
        if self.0 >= 0 {
            unsafe { libc::close(self.0) };
            self.0 = -1;
        }
    }
}

impl Drop for Fd {
    fn drop(&mut self) {
        self.close_now();
    }
}

fn cstr(s: &str) -> VResult<CString> {
    CString::new(s.as_bytes())
        .map_err(|_| make_error(ErrorCode::PathTraversal, "Illegal character in path"))
}

fn fstatat_nofollow(dirfd: RawFd, name: &str) -> Option<libc::stat> {
    let c = CString::new(name.as_bytes()).ok()?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::fstatat(dirfd, c.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) };
    if rc == 0 {
        Some(st)
    } else {
        None
    }
}

/// Read all names of an open directory fd (via a dup + fdopendir, like the
/// C++), returning (name, stat) pairs with "." / ".." removed.
fn read_dir_entries(dirfd: RawFd) -> VResult<Vec<(String, libc::stat)>> {
    let dup = unsafe { libc::fcntl(dirfd, libc::F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        return Err(map_errno(errno(), "dup dir fd"));
    }
    let dir = unsafe { libc::fdopendir(dup) };
    if dir.is_null() {
        let e = errno();
        unsafe { libc::close(dup) };
        return Err(map_errno(e, "fdopendir"));
    }
    let mut out = Vec::new();
    let mut read_err: Option<VfsError> = None;
    loop {
        unsafe { *errno_slot() = 0 };
        let ent = unsafe { libc::readdir(dir) };
        if ent.is_null() {
            let e = unsafe { *errno_slot() };
            if e != 0 {
                read_err = Some(map_errno(e, "readdir"));
            }
            break;
        }
        let name_c = unsafe { std::ffi::CStr::from_ptr((*ent).d_name.as_ptr()) };
        let name_bytes = name_c.to_bytes();
        if name_bytes == b"." || name_bytes == b".." {
            continue;
        }
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        if let Some(st) = fstatat_nofollow(dirfd, &name) {
            out.push((name, st));
        }
    }
    unsafe { libc::closedir(dir) };
    match read_err {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

static RENAME_NOREPLACE_SUPPORTED: AtomicBool = AtomicBool::new(true);

fn rename_noreplace(olddirfd: RawFd, old: &str, newdirfd: RawFd, new: &str) -> i32 {
    let cold = match CString::new(old.as_bytes()) {
        Ok(c) => c,
        Err(_) => return libc::EINVAL,
    };
    let cnew = match CString::new(new.as_bytes()) {
        Ok(c) => c,
        Err(_) => return libc::EINVAL,
    };
    if RENAME_NOREPLACE_SUPPORTED.load(Ordering::Relaxed) {
        // renameat2(RENAME_NOREPLACE) on Linux/Android; renameatx_np
        // (RENAME_EXCL) is the macOS spelling of the same guarantee.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let rc = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                olddirfd,
                cold.as_ptr(),
                newdirfd,
                cnew.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        let rc = unsafe {
            libc::renameatx_np(
                olddirfd,
                cold.as_ptr(),
                newdirfd,
                cnew.as_ptr(),
                libc::RENAME_EXCL,
            ) as i64
        };
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        let rc = unsafe { libc::renameat(olddirfd, cold.as_ptr(), newdirfd, cnew.as_ptr()) as i64 };
        if rc == 0 {
            return 0;
        }
        let e = errno();
        if e != libc::ENOSYS {
            return e;
        }
        RENAME_NOREPLACE_SUPPORTED.store(false, Ordering::Relaxed);
    }
    let rc = unsafe { libc::renameat(olddirfd, cold.as_ptr(), newdirfd, cnew.as_ptr()) };
    if rc == 0 {
        0
    } else {
        errno()
    }
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: i64,
    pub mime_type: String,
    pub previewable: bool,
}

pub struct OpenedFile {
    pub fd: RawFd,
    pub size: u64,
    pub modified_ms: i64,
    pub name: String,
    pub mime_type: String,
}

impl Drop for OpenedFile {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe { libc::close(self.fd) };
            self.fd = -1;
        }
    }
}

impl OpenedFile {
    pub fn take_fd(&mut self) -> RawFd {
        let fd = self.fd;
        self.fd = -1;
        fd
    }
    /// Positioned read (pread) of up to `len` bytes at `offset`.
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = unsafe {
                libc::pread(
                    self.fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    offset as libc::off_t,
                )
            };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(e);
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct FolderSummary {
    pub files: u64,
    pub dirs: u64,
    pub total_bytes: u64,
    pub truncated: bool,
}

pub struct SafeVfs {
    root_fd: RawFd,
    root_path: String,
    root_name: String,
    allow_hidden: bool,
    swept_staging_count: AtomicUsize,
}

impl Drop for SafeVfs {
    fn drop(&mut self) {
        if self.root_fd >= 0 {
            unsafe { libc::close(self.root_fd) };
        }
    }
}

// The root fd is only ever used through openat/fstatat (thread-safe syscalls).
unsafe impl Send for SafeVfs {}
unsafe impl Sync for SafeVfs {}

impl SafeVfs {
    pub fn create(root_dir: &std::path::Path, allow_hidden: bool) -> VResult<SafeVfs> {
        let canon = match std::fs::canonicalize(root_dir) {
            Ok(p) => p,
            Err(e) => {
                return Err(make_error(
                    ErrorCode::NotFound,
                    format!("Root directory inaccessible: {e}"),
                ))
            }
        };
        let meta = std::fs::metadata(&canon)
            .map_err(|e| map_errno(e.raw_os_error().unwrap_or(0), "stat root"))?;
        if !meta.is_dir() {
            return Err(make_error(ErrorCode::NotDirectory, "Root path is not a directory"));
        }
        let canon_str = canon.to_string_lossy().into_owned();
        let c = CString::new(canon_str.clone())
            .map_err(|_| make_error(ErrorCode::InternalError, "Invalid root path"))?;
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(map_errno(errno(), "open root directory"));
        }
        let name = canon
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| canon_str.clone());
        Ok(SafeVfs {
            root_fd: fd,
            root_path: canon_str,
            root_name: name,
            allow_hidden,
            swept_staging_count: AtomicUsize::new(0),
        })
    }

    pub fn root_path(&self) -> &str {
        &self.root_path
    }

    pub fn root_name(&self) -> &str {
        &self.root_name
    }

    pub fn swept_staging_files(&self) -> usize {
        self.swept_staging_count.load(Ordering::Relaxed)
    }

    pub fn percent_decode_strict(input: &[u8]) -> VResult<Vec<u8>> {
        if input.len() > MAX_PATH_LENGTH * 3 {
            return Err(make_error(ErrorCode::BadRequest, "URI path too long"));
        }
        fn hex_val(b: u8) -> i32 {
            match b {
                b'0'..=b'9' => (b - b'0') as i32,
                b'a'..=b'f' => (b - b'a' + 10) as i32,
                b'A'..=b'F' => (b - b'A' + 10) as i32,
                _ => -1,
            }
        }
        let mut out = Vec::with_capacity(input.len());
        let mut i = 0;
        while i < input.len() {
            let ch = input[i];
            if ch == b'%' {
                if i + 2 >= input.len() {
                    return Err(make_error(
                        ErrorCode::BadRequest,
                        "Truncated percent-encoding in path",
                    ));
                }
                let hi = hex_val(input[i + 1]);
                let lo = hex_val(input[i + 2]);
                if hi < 0 || lo < 0 {
                    return Err(make_error(
                        ErrorCode::BadRequest,
                        "Invalid hex digit in percent-encoding",
                    ));
                }
                let decoded = ((hi << 4) | lo) as u8;
                if decoded == 0 {
                    return Err(make_error(
                        ErrorCode::PathTraversal,
                        "Null byte in path blocked",
                    ));
                }
                if decoded == b'\\' {
                    return Err(make_error(
                        ErrorCode::PathTraversal,
                        "Backslash in path blocked",
                    ));
                }
                out.push(decoded);
                i += 3;
            } else {
                if ch == 0 {
                    return Err(make_error(
                        ErrorCode::PathTraversal,
                        "Null byte in path blocked",
                    ));
                }
                if ch == b'\\' {
                    return Err(make_error(
                        ErrorCode::PathTraversal,
                        "Backslash in path blocked",
                    ));
                }
                out.push(ch);
                i += 1;
            }
        }
        Ok(out)
    }

    pub fn split_and_validate(&self, rel_path: &str) -> VResult<Vec<String>> {
        if rel_path.as_bytes().contains(&0) || rel_path.contains('\\') {
            return Err(make_error(
                ErrorCode::PathTraversal,
                "Illegal character in path",
            ));
        }
        if rel_path.len() > MAX_PATH_LENGTH {
            return Err(make_error(
                ErrorCode::BadRequest,
                "Path exceeds maximum length",
            ));
        }
        let mut segments: Vec<String> = Vec::new();
        for seg in rel_path.split('/') {
            if seg.is_empty() {
                continue;
            }
            if seg == "." || seg == ".." {
                return Err(make_error(
                    ErrorCode::PathTraversal,
                    "Dot-segment traversal blocked",
                ));
            }
            if seg.len() > 255 {
                return Err(make_error(
                    ErrorCode::BadRequest,
                    "Filename segment exceeds 255 bytes",
                ));
            }
            for &c in seg.as_bytes() {
                if c < 0x20 || c == 0x7f {
                    return Err(make_error(
                        ErrorCode::PathTraversal,
                        "Control character in path blocked",
                    ));
                }
            }
            if is_internal_temp_name(seg) {
                return Err(make_error(
                    ErrorCode::Forbidden,
                    "Internal staging file protected",
                ));
            }
            if !self.allow_hidden && seg.starts_with('.') {
                return Err(make_error(
                    ErrorCode::HiddenBlocked,
                    "Hidden dot-entry access blocked",
                ));
            }
            segments.push(seg.to_string());
            if segments.len() > MAX_PATH_DEPTH {
                return Err(make_error(
                    ErrorCode::BadRequest,
                    "Directory nesting depth exceeded",
                ));
            }
        }
        Ok(segments)
    }

    pub fn validate_single_name(&self, raw_name: &str) -> VResult<String> {
        if raw_name.is_empty() || raw_name.len() > 255 {
            return Err(make_error(ErrorCode::BadRequest, "Invalid filename length"));
        }
        if raw_name == "." || raw_name == ".." {
            return Err(make_error(ErrorCode::PathTraversal, "Dot filename blocked"));
        }
        for &c in raw_name.as_bytes() {
            if c < 0x20 || c == 0x7f || c == b'/' || c == b'\\' {
                return Err(make_error(
                    ErrorCode::PathTraversal,
                    "Illegal character in filename",
                ));
            }
        }
        if is_internal_temp_name(raw_name) {
            return Err(make_error(ErrorCode::Forbidden, "Reserved filename prefix"));
        }
        if !self.allow_hidden && raw_name.starts_with('.') {
            return Err(make_error(
                ErrorCode::HiddenBlocked,
                "Hidden filename blocked",
            ));
        }
        Ok(raw_name.to_string())
    }

    pub fn normalize_clean_rel_path(segments: &[String]) -> String {
        if segments.is_empty() {
            return "/".to_string();
        }
        let mut out = String::new();
        for s in segments {
            out.push('/');
            out.push_str(s);
        }
        out
    }

    fn open_dir_chain(&self, segments: &[String]) -> VResult<Fd> {
        let dot = CString::new(".").unwrap();
        let fd = unsafe {
            libc::openat(
                self.root_fd,
                dot.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(map_errno(errno(), "open root directory"));
        }
        let mut cur = Fd(fd);
        for seg in segments {
            let c = cstr(seg)?;
            let next = unsafe {
                libc::openat(
                    cur.get(),
                    c.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if next < 0 {
                return Err(map_errno(errno(), "open directory"));
            }
            cur = Fd(next);
        }
        Ok(cur)
    }

    pub fn list_directory(&self, rel_path: &str) -> VResult<Vec<FileEntry>> {
        self.list_directory_limited(rel_path, MAX_LIST_ENTRIES)
    }

    pub fn list_directory_limited(&self, rel_path: &str, limit: usize) -> VResult<Vec<FileEntry>> {
        let segs = self.split_and_validate(rel_path)?;
        let dir_fd = self.open_dir_chain(&segs)?;
        let raw = read_dir_entries(dir_fd.get())?;
        let base_rel = Self::normalize_clean_rel_path(&segs);
        let mut entries = Vec::new();
        for (name, st) in raw {
            if is_internal_temp_name(&name) {
                continue;
            }
            if !self.allow_hidden && name.starts_with('.') {
                continue;
            }
            let mode = st.st_mode as u32;
            if !is_reg(mode) && !is_dir(mode) {
                continue;
            }
            let dir = is_dir(mode);
            let child_rel = if base_rel == "/" {
                format!("/{name}")
            } else {
                format!("{base_rel}/{name}")
            };
            let mime = if dir {
                "inode/directory".to_string()
            } else {
                Self::mime_type_for_name(&name)
            };
            entries.push(FileEntry {
                name,
                rel_path: child_rel,
                is_dir: dir,
                size: if dir { 0 } else { st.st_size.max(0) as u64 },
                modified_ms: stat_mtime_ms(&st),
                previewable: !dir && Self::is_previewable_mime(&mime),
                mime_type: mime,
            });
            if entries.len() >= limit {
                break;
            }
        }
        Ok(entries)
    }

    pub fn open_file_for_read(&self, rel_path: &str) -> VResult<OpenedFile> {
        let segs = self.split_and_validate(rel_path)?;
        if segs.is_empty() {
            return Err(make_error(
                ErrorCode::NotRegularFile,
                "Cannot read root directory as file",
            ));
        }
        let filename = segs[segs.len() - 1].clone();
        let parent_fd = self.open_dir_chain(&segs[..segs.len() - 1])?;
        let c = cstr(&filename)?;
        let fd = unsafe {
            libc::openat(
                parent_fd.get(),
                c.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(map_errno(errno(), "open file"));
        }
        let mut file = OpenedFile {
            fd,
            size: 0,
            modified_ms: 0,
            name: filename.clone(),
            mime_type: Self::mime_type_for_name(&filename),
        };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } != 0 {
            return Err(map_errno(errno(), "fstat file"));
        }
        let mode = st.st_mode as u32;
        if !is_reg(mode) {
            if is_dir(mode) {
                return Err(make_error(
                    ErrorCode::NotRegularFile,
                    "Requested path is a directory",
                ));
            }
            return Err(make_error(ErrorCode::Forbidden, "Special file type blocked"));
        }
        file.size = st.st_size.max(0) as u64;
        file.modified_ms = stat_mtime_ms(&st);
        // Clear O_NONBLOCK now that we know it is a regular file.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL, 0) };
        if flags >= 0 {
            unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) };
        }
        Ok(file)
    }

    pub fn begin_atomic_upload(
        &self,
        dir_rel_path: &str,
        raw_filename: &str,
        allow_overwrite: bool,
    ) -> VResult<AtomicUpload> {
        let clean_name = self.validate_single_name(raw_filename)?;
        let dir_segs = self.split_and_validate(dir_rel_path)?;
        let parent_fd = self.open_dir_chain(&dir_segs)?;

        if let Some(st) = fstatat_nofollow(parent_fd.get(), &clean_name) {
            let mode = st.st_mode as u32;
            if is_lnk(mode) {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Target is a symbolic link",
                ));
            }
            if is_dir(mode) {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target is an existing directory",
                ));
            }
            if !is_reg(mode) {
                return Err(make_error(ErrorCode::Forbidden, "Target is a special file"));
            }
            if !allow_overwrite {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target file already exists",
                ));
            }
        }

        for _ in 0..STAGING_CREATE_ATTEMPTS {
            let mut rnd = [0u8; STAGING_RANDOM_BYTES];
            if !csprng_bytes(&mut rnd) {
                return Err(make_error(
                    ErrorCode::InternalError,
                    "Secure random source unavailable for staging file",
                ));
            }
            let tmp_name = format!("{}{}", TMP_PREFIX, bytes_to_hex(&rnd));
            let c = cstr(&tmp_name)?;
            let tmp_fd = unsafe {
                libc::openat(
                    parent_fd.get(),
                    c.as_ptr(),
                    libc::O_WRONLY
                        | libc::O_CREAT
                        | libc::O_EXCL
                        | libc::O_NOFOLLOW
                        | libc::O_CLOEXEC,
                    0o644,
                )
            };
            if tmp_fd >= 0 {
                return Ok(AtomicUpload {
                    parent_fd: parent_fd.release(),
                    tmp_fd,
                    tmp_name,
                    target_name: clean_name,
                    allow_overwrite,
                    committed: false,
                    bytes_written: 0,
                });
            }
            let e = errno();
            if e != libc::EEXIST {
                return Err(map_errno(e, "create staging file"));
            }
        }
        Err(make_error(
            ErrorCode::AlreadyExists,
            "Could not allocate a unique staging file name",
        ))
    }

    pub fn create_directory(&self, parent_rel_path: &str, folder_name: &str) -> VResult<()> {
        let clean_name = self.validate_single_name(folder_name)?;
        let parent_segs = self.split_and_validate(parent_rel_path)?;
        let parent_fd = self.open_dir_chain(&parent_segs)?;
        let c = cstr(&clean_name)?;
        let rc = unsafe { libc::mkdirat(parent_fd.get(), c.as_ptr(), 0o755) };
        if rc != 0 {
            return Err(map_errno(errno(), "mkdirat"));
        }
        Ok(())
    }

    pub fn rename_entry(&self, rel_path: &str, new_name: &str) -> VResult<()> {
        let clean_new = self.validate_single_name(new_name)?;
        let segs = self.split_and_validate(rel_path)?;
        if segs.is_empty() {
            return Err(make_error(
                ErrorCode::Forbidden,
                "Cannot rename root directory",
            ));
        }
        let old_name = segs[segs.len() - 1].clone();
        let parent_fd = self.open_dir_chain(&segs[..segs.len() - 1])?;
        let old_st = match fstatat_nofollow(parent_fd.get(), &old_name) {
            Some(st) => st,
            None => return Err(map_errno(errno(), "stat rename source")),
        };
        if is_lnk(old_st.st_mode as u32) {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "Cannot rename symbolic link",
            ));
        }
        if fstatat_nofollow(parent_fd.get(), &clean_new).is_some() {
            return Err(make_error(
                ErrorCode::AlreadyExists,
                "Destination name already exists",
            ));
        }
        let err = rename_noreplace(parent_fd.get(), &old_name, parent_fd.get(), &clean_new);
        if err != 0 {
            return Err(map_errno(err, "renameat"));
        }
        Ok(())
    }

    fn validate_delete_tree(&self, dir_fd: RawFd, depth: usize, total: &mut usize) -> VResult<()> {
        if depth > MAX_PATH_DEPTH {
            return Err(make_error(
                ErrorCode::BadRequest,
                "Directory delete depth exceeded",
            ));
        }
        let entries = {
            let dup = unsafe { libc::fcntl(dir_fd, libc::F_DUPFD_CLOEXEC, 0) };
            if dup < 0 {
                return Err(map_errno(errno(), "dup subdir fd"));
            }
            let dir = unsafe { libc::fdopendir(dup) };
            if dir.is_null() {
                let e = errno();
                unsafe { libc::close(dup) };
                return Err(map_errno(e, "fdopendir delete validation"));
            }
            let mut out = Vec::new();
            let mut read_err: Option<VfsError> = None;
            loop {
                unsafe { *errno_slot() = 0 };
                let ent = unsafe { libc::readdir(dir) };
                if ent.is_null() {
                    let e = unsafe { *errno_slot() };
                    if e != 0 {
                        read_err = Some(map_errno(e, "readdir delete validation"));
                    }
                    break;
                }
                let name_c = unsafe { std::ffi::CStr::from_ptr((*ent).d_name.as_ptr()) };
                let nb = name_c.to_bytes();
                if nb == b"." || nb == b".." {
                    continue;
                }
                *total += 1;
                if *total > MAX_DELETE_ENTRIES {
                    unsafe { libc::closedir(dir) };
                    return Err(make_error(
                        ErrorCode::PayloadTooLarge,
                        "Directory delete exceeds maximum entry count",
                    ));
                }
                let name = String::from_utf8_lossy(nb).into_owned();
                match fstatat_nofollow(dir_fd, &name) {
                    Some(st) => out.push((name, st)),
                    None => {
                        unsafe { libc::closedir(dir) };
                        return Err(map_errno(errno(), "fstatat delete validation"));
                    }
                }
            }
            unsafe { libc::closedir(dir) };
            if let Some(e) = read_err {
                return Err(e);
            }
            out
        };
        let mut subdirs = Vec::new();
        for (name, st) in entries {
            let mode = st.st_mode as u32;
            if is_lnk(mode) {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to delete tree containing a symbolic link",
                ));
            }
            if is_dir(mode) {
                subdirs.push(name);
            } else if !is_reg(mode) {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to delete tree containing a special file",
                ));
            }
        }
        for sub in subdirs {
            let c = cstr(&sub)?;
            let sub_fd = unsafe {
                libc::openat(
                    dir_fd,
                    c.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if sub_fd < 0 {
                return Err(map_errno(errno(), "open subdir for delete validation"));
            }
            let f = Fd(sub_fd);
            let r = self.validate_delete_tree(f.get(), depth + 1, total);
            if let Err(e) = r {
                return Err(e);
            }
        }
        Ok(())
    }

    fn remove_dir_recursive(&self, parent_fd: RawFd, name: &str, depth: usize) -> VResult<()> {
        if depth > MAX_PATH_DEPTH {
            return Err(make_error(
                ErrorCode::BadRequest,
                "Directory delete depth exceeded",
            ));
        }
        let c = cstr(name)?;
        let sub_fd_raw = unsafe {
            libc::openat(
                parent_fd,
                c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if sub_fd_raw < 0 {
            return Err(map_errno(errno(), "open subdir for delete"));
        }
        let sub_fd = Fd(sub_fd_raw);
        let children = {
            let dup = unsafe { libc::fcntl(sub_fd.get(), libc::F_DUPFD_CLOEXEC, 0) };
            if dup < 0 {
                return Err(map_errno(errno(), "dup subdir fd"));
            }
            let dir = unsafe { libc::fdopendir(dup) };
            if dir.is_null() {
                let e = errno();
                unsafe { libc::close(dup) };
                return Err(map_errno(e, "fdopendir delete"));
            }
            let mut out: Vec<(String, bool)> = Vec::new();
            let mut failure: Option<VfsError> = None;
            loop {
                unsafe { *errno_slot() = 0 };
                let ent = unsafe { libc::readdir(dir) };
                if ent.is_null() {
                    let e = unsafe { *errno_slot() };
                    if e != 0 {
                        failure = Some(map_errno(e, "readdir delete"));
                    }
                    break;
                }
                let name_c = unsafe { std::ffi::CStr::from_ptr((*ent).d_name.as_ptr()) };
                let nb = name_c.to_bytes();
                if nb == b"." || nb == b".." {
                    continue;
                }
                let cname = String::from_utf8_lossy(nb).into_owned();
                match fstatat_nofollow(sub_fd.get(), &cname) {
                    Some(st) => {
                        let mode = st.st_mode as u32;
                        if is_lnk(mode) {
                            failure = Some(make_error(
                                ErrorCode::SymlinkBlocked,
                                "Refusing to traverse symbolic link during delete",
                            ));
                            break;
                        }
                        if !is_dir(mode) && !is_reg(mode) {
                            failure = Some(make_error(
                                ErrorCode::SymlinkBlocked,
                                "Refusing to unlink special file during delete",
                            ));
                            break;
                        }
                        out.push((cname, is_dir(mode)));
                    }
                    None => {
                        failure = Some(map_errno(errno(), "fstatat delete"));
                        break;
                    }
                }
            }
            unsafe { libc::closedir(dir) };
            if let Some(e) = failure {
                return Err(e);
            }
            out
        };
        for (cname, child_is_dir) in children {
            if child_is_dir {
                self.remove_dir_recursive(sub_fd.get(), &cname, depth + 1)?;
            } else {
                let cc = cstr(&cname)?;
                if unsafe { libc::unlinkat(sub_fd.get(), cc.as_ptr(), 0) } != 0 {
                    return Err(map_errno(errno(), "unlinkat child"));
                }
            }
        }
        drop(sub_fd);
        let c2 = cstr(name)?;
        if unsafe { libc::unlinkat(parent_fd, c2.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
            return Err(map_errno(errno(), "unlinkat dir"));
        }
        Ok(())
    }

    pub fn delete_entry(&self, rel_path: &str) -> VResult<()> {
        let segs = self.split_and_validate(rel_path)?;
        if segs.is_empty() {
            return Err(make_error(
                ErrorCode::Forbidden,
                "Cannot delete root directory",
            ));
        }
        let target = segs[segs.len() - 1].clone();
        let parent_fd = self.open_dir_chain(&segs[..segs.len() - 1])?;
        let st = match fstatat_nofollow(parent_fd.get(), &target) {
            Some(st) => st,
            None => return Err(map_errno(errno(), "stat delete target")),
        };
        let mode = st.st_mode as u32;
        if is_lnk(mode) {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "Refusing to delete symbolic link",
            ));
        }
        if is_dir(mode) {
            let c = cstr(&target)?;
            let sub_raw = unsafe {
                libc::openat(
                    parent_fd.get(),
                    c.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if sub_raw < 0 {
                return Err(map_errno(errno(), "open dir for delete validation"));
            }
            let sub_fd = Fd(sub_raw);
            let mut total = 0usize;
            self.validate_delete_tree(sub_fd.get(), 0, &mut total)?;
            drop(sub_fd);
            return self.remove_dir_recursive(parent_fd.get(), &target, 0);
        }
        if !is_reg(mode) {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "Refusing to delete special file",
            ));
        }
        let c = cstr(&target)?;
        if unsafe { libc::unlinkat(parent_fd.get(), c.as_ptr(), 0) } != 0 {
            return Err(map_errno(errno(), "unlinkat"));
        }
        Ok(())
    }

    pub fn sweep_staging(&self) -> usize {
        let stale_before = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0) as i64)
            - 60;
        let mut swept = 0usize;
        self.sweep_recursive(self.root_fd, 0, &mut swept, stale_before);
        self.swept_staging_count.store(swept, Ordering::Relaxed);
        swept
    }

    fn sweep_recursive(&self, dir_fd: RawFd, depth: usize, swept: &mut usize, stale_before: i64) {
        if depth > MAX_PATH_DEPTH {
            return;
        }
        let entries = match read_dir_entries(dir_fd) {
            Ok(e) => e,
            Err(_) => return,
        };
        let mut subdirs = Vec::new();
        for (name, st) in entries {
            let mode = st.st_mode as u32;
            if is_reg(mode) && is_internal_temp_name(&name) && st.st_mtime <= stale_before {
                if let Ok(c) = CString::new(name.as_bytes()) {
                    if unsafe { libc::unlinkat(dir_fd, c.as_ptr(), 0) } == 0 {
                        *swept += 1;
                    }
                }
            } else if is_dir(mode) {
                subdirs.push(name);
            }
        }
        for sub in subdirs {
            if let Ok(c) = CString::new(sub.as_bytes()) {
                let fd = unsafe {
                    libc::openat(
                        dir_fd,
                        c.as_ptr(),
                        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    )
                };
                if fd >= 0 {
                    let f = Fd(fd);
                    self.sweep_recursive(f.get(), depth + 1, swept, stale_before);
                }
            }
        }
    }

    pub fn compute_summary(&self, max_entries: usize) -> FolderSummary {
        let mut sum = FolderSummary::default();
        let mut stack: Vec<String> = vec!["/".to_string()];
        let mut visited = 0usize;
        while let Some(cur) = stack.pop() {
            let entries = match self.list_directory(&cur) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for e in entries {
                visited += 1;
                if visited > max_entries {
                    sum.truncated = true;
                    return sum;
                }
                if e.is_dir {
                    sum.dirs += 1;
                    stack.push(e.rel_path);
                } else {
                    sum.files += 1;
                    sum.total_bytes += e.size;
                }
            }
        }
        sum
    }

    pub fn mime_type_for_name(filename: &str) -> String {
        let dot = match filename.rfind('.') {
            Some(d) => d,
            None => return "application/octet-stream".to_string(),
        };
        let ext = to_lower_ascii(&filename[dot..]);
        let mime = match ext.as_str() {
            ".html" | ".htm" => "text/html; charset=utf-8",
            ".css" => "text/css; charset=utf-8",
            ".js" | ".mjs" => "application/javascript; charset=utf-8",
            ".json" => "application/json; charset=utf-8",
            ".xml" => "application/xml; charset=utf-8",
            ".txt" | ".log" | ".ini" | ".conf" | ".cfg" | ".env" | ".csv" | ".yaml" | ".yml"
            | ".toml" | ".c" | ".cpp" | ".h" | ".hpp" | ".kt" | ".kts" | ".java" | ".py"
            | ".rs" | ".go" | ".sh" | ".ts" | ".tsx" | ".jsx" | ".sql" => {
                "text/plain; charset=utf-8"
            }
            ".md" | ".markdown" => "text/markdown; charset=utf-8",
            ".png" => "image/png",
            ".jpg" | ".jpeg" => "image/jpeg",
            ".gif" => "image/gif",
            ".webp" => "image/webp",
            ".svg" => "image/svg+xml",
            ".ico" => "image/x-icon",
            ".bmp" => "image/bmp",
            ".mp4" | ".m4v" => "video/mp4",
            ".webm" => "video/webm",
            ".mkv" => "video/x-matroska",
            ".mov" => "video/quicktime",
            ".mp3" => "audio/mpeg",
            ".wav" => "audio/wav",
            ".ogg" | ".opus" => "audio/ogg",
            ".flac" => "audio/flac",
            ".m4a" => "audio/mp4",
            ".pdf" => "application/pdf",
            ".zip" => "application/zip",
            ".tar" => "application/x-tar",
            ".gz" | ".tgz" => "application/gzip",
            ".apk" => "application/vnd.android.package-archive",
            _ => "application/octet-stream",
        };
        mime.to_string()
    }

    pub fn is_previewable_mime(mime: &str) -> bool {
        mime.starts_with("image/")
            || mime.starts_with("video/")
            || mime.starts_with("audio/")
            || mime.starts_with("text/")
            || mime == "application/json; charset=utf-8"
            || mime == "application/javascript; charset=utf-8"
            || mime == "application/xml; charset=utf-8"
            || mime == "application/pdf"
    }
}

pub struct AtomicUpload {
    parent_fd: RawFd,
    tmp_fd: RawFd,
    tmp_name: String,
    target_name: String,
    allow_overwrite: bool,
    committed: bool,
    bytes_written: u64,
}

// The fds are used only via syscalls; ownership is unique.
unsafe impl Send for AtomicUpload {}

impl AtomicUpload {
    pub fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    pub fn target_name(&self) -> &str {
        &self.target_name
    }

    pub fn write_chunk(&mut self, data: &[u8]) -> VResult<()> {
        if self.tmp_fd < 0 || self.committed {
            return Err(make_error(ErrorCode::InternalError, "Invalid upload state"));
        }
        let mut offset = 0usize;
        while offset < data.len() {
            let n = unsafe {
                libc::write(
                    self.tmp_fd,
                    data[offset..].as_ptr() as *const libc::c_void,
                    data.len() - offset,
                )
            };
            if n > 0 {
                offset += n as usize;
                self.bytes_written += n as u64;
            } else if n < 0 && errno() == libc::EINTR {
                continue;
            } else {
                return Err(map_errno(errno(), "upload write"));
            }
        }
        Ok(())
    }

    pub fn commit(mut self) -> VResult<()> {
        if self.tmp_fd < 0 || self.parent_fd < 0 || self.committed {
            return Err(make_error(
                ErrorCode::InternalError,
                "Cannot commit closed upload",
            ));
        }
        let mut target_exists = false;
        if let Some(st) = fstatat_nofollow(self.parent_fd, &self.target_name) {
            target_exists = true;
            let mode = st.st_mode as u32;
            if is_lnk(mode) {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to overwrite symbolic link",
                ));
            }
            if is_dir(mode) {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target is an existing directory",
                ));
            }
            if !is_reg(mode) {
                return Err(make_error(
                    ErrorCode::Forbidden,
                    "Refusing to overwrite special file",
                ));
            }
            if !self.allow_overwrite {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target file already exists",
                ));
            }
        }
        if sync_data_fd(self.tmp_fd) != 0 {
            let e = errno();
            return Err(map_errno(e, "upload commit fdatasync"));
        }
        unsafe { libc::close(self.tmp_fd) };
        self.tmp_fd = -1;
        let rename_err = if self.allow_overwrite && target_exists {
            let c1 = cstr(&self.tmp_name)?;
            let c2 = cstr(&self.target_name)?;
            let rc = unsafe { libc::renameat(self.parent_fd, c1.as_ptr(), self.parent_fd, c2.as_ptr()) };
            if rc == 0 {
                0
            } else {
                errno()
            }
        } else {
            rename_noreplace(self.parent_fd, &self.tmp_name, self.parent_fd, &self.target_name)
        };
        if rename_err != 0 {
            return Err(map_errno(rename_err, "upload commit"));
        }
        self.committed = true;
        unsafe { libc::fsync(self.parent_fd) };
        Ok(())
    }

    pub fn abort(&mut self) {
        if self.tmp_fd >= 0 {
            unsafe { libc::close(self.tmp_fd) };
            self.tmp_fd = -1;
        }
        if !self.committed && self.parent_fd >= 0 && !self.tmp_name.is_empty() {
            if let Ok(c) = CString::new(self.tmp_name.as_bytes()) {
                unsafe { libc::unlinkat(self.parent_fd, c.as_ptr(), 0) };
            }
            self.committed = true;
        }
    }
}

impl Drop for AtomicUpload {
    fn drop(&mut self) {
        self.abort();
        if self.parent_fd >= 0 {
            unsafe { libc::close(self.parent_fd) };
            self.parent_fd = -1;
        }
    }
}
