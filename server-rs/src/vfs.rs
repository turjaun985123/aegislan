//! Port of the C++ `safe_vfs`: a pinned root handle and a
//! handle-relative open chain for every operation, so neither `..`
//! segments nor symlinks (in any component, including the last) can
//! escape the vault. Validation rules and error strings mirror
//! `safe_vfs_common.cpp` exactly.
//!
//! This module holds the platform-independent half (validation, name
//! rules, MIME table, census). The OS backends live in
//! `backend_unix.rs` (openat/O_NOFOLLOW chain) and `backend_win.rs`
//! (NT handle-relative chain, mirroring the archived C++
//! `safe_vfs_win.cpp`) and implement the same `SafeVfs` operations
//! behind cfg gates.

use crate::plat::{self, RawFd};
use crate::util::to_lower_ascii;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
mod backend_unix;
#[cfg(windows)]
mod backend_win;

pub const MAX_PATH_LENGTH: usize = 2048;
pub const MAX_PATH_DEPTH: usize = 64;
pub const MAX_LIST_ENTRIES: usize = 10001;
pub const MAX_DELETE_ENTRIES: usize = 100000;
pub const TMP_PREFIX: &str = ".aegislan_tmp_";
pub(crate) const STAGING_CREATE_ATTEMPTS: usize = 8;
pub(crate) const STAGING_RANDOM_BYTES: usize = 16;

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

pub(crate) fn is_internal_temp_name(name: &str) -> bool {
    name.starts_with(TMP_PREFIX)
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
        if self.fd != plat::INVALID_FD {
            plat::close_file(self.fd);
            self.fd = plat::INVALID_FD;
        }
    }
}

impl OpenedFile {
    pub fn take_fd(&mut self) -> RawFd {
        let fd = self.fd;
        self.fd = plat::INVALID_FD;
        fd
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
        if self.root_fd != plat::INVALID_FD {
            plat::close_file(self.root_fd);
        }
    }
}

// The root handle is only ever used through handle-relative syscalls
// (openat / NtCreateFile chains), which are thread-safe.
unsafe impl Send for SafeVfs {}
unsafe impl Sync for SafeVfs {}

impl SafeVfs {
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

    pub fn list_directory(&self, rel_path: &str) -> VResult<Vec<FileEntry>> {
        self.list_directory_limited(rel_path, MAX_LIST_ENTRIES)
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

// The handles are used only via syscalls; ownership is unique.
unsafe impl Send for AtomicUpload {}

impl AtomicUpload {
    pub fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    pub fn target_name(&self) -> &str {
        &self.target_name
    }
}

impl Drop for AtomicUpload {
    fn drop(&mut self) {
        self.abort();
        if self.parent_fd != plat::INVALID_FD {
            plat::close_file(self.parent_fd);
            self.parent_fd = plat::INVALID_FD;
        }
    }
}
