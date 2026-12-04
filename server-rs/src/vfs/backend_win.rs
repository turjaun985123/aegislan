//! Windows backend of `SafeVfs` — a direct port of the archived C++
//! `safe_vfs_win.cpp`, reproducing its invariants with the Win32/NT
//! handle model:
//!
//!   * The root directory is held open as a HANDLE for the life of the
//!     SafeVfs (opened once from the canonical path at create()).
//!   * Every path component is opened with NtCreateFile using
//!     OBJECT_ATTRIBUTES.RootDirectory = the parent directory's HANDLE
//!     and a single-component ObjectName. The kernel resolves the name
//!     inside that already-open directory object — exactly the dirfd
//!     guarantee.
//!   * Every open requests FILE_OPEN_REPARSE_POINT, so a symlink,
//!     junction or other reparse point is opened as itself (never
//!     followed), and the opened handle's FileAttributeTagInformation
//!     is checked immediately: FILE_ATTRIBUTE_REPARSE_POINT ->
//!     SymlinkBlocked, the ELOOP analogue. The check is performed on
//!     the opened object, not on a path, so it has the same race
//!     strength as O_NOFOLLOW + fstat.
//!   * Directory enumeration is NtQueryDirectoryFile on the directory
//!     HANDLE (never a path glob); every returned name is then
//!     classified by a handle-relative attribute open — links are
//!     seen, never walked.
//!   * Rename goes through NtSetInformationFile(FileRenameInformation)
//!     with RootDirectory = parent handle; ReplaceIfExists carries the
//!     caller's overwrite choice, so the NOREPLACE case is atomic
//!     exactly like renameat2(RENAME_NOREPLACE).
//!   * Deletes open the target relative to its parent with DELETE
//!     access and set FileDispositionInformation on that handle.
//!   * All names cross the API boundary as UTF-8 and are converted to
//!     UTF-16 for the NT calls; the ANSI codepage is never involved.
//!
//! Known semantic delta vs POSIX (documented in docs/ARCHITECTURE.md):
//! name matching follows the volume's case rules (NTFS is normally
//! case-insensitive), where Linux is case-sensitive. Escape behaviour
//! — "..", absolute paths, symlink/junction escapes — is identical:
//! those are rejected by validation before any open, and by the
//! handle chain even if validation were bypassed.

use super::{
    is_internal_temp_name, make_error, AtomicUpload, ErrorCode, FileEntry, OpenedFile, SafeVfs,
    VResult, MAX_DELETE_ENTRIES, MAX_PATH_DEPTH, STAGING_CREATE_ATTEMPTS, STAGING_RANDOM_BYTES,
    TMP_PREFIX,
};
use crate::plat::{self, RawFd};
use crate::util::{bytes_to_hex, csprng_bytes};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};

// ------------------------------------------------------------- NT API
// Prototypes declared locally (exactly like the C++ backend, which
// declared them because the WDK headers were unavailable); only the
// names matter for linking against ntdll.

type NtStatus = i32;
type AccessMask = u32;

#[repr(C)]
struct NtUnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[repr(C)]
struct NtObjectAttributes {
    length: u32,
    root_directory: HANDLE,
    object_name: *mut NtUnicodeString,
    attributes: u32,
    security_descriptor: *mut c_void,
    security_quality_of_service: *mut c_void,
}

#[repr(C)]
struct NtIoStatusBlock {
    /// Union of Status (NTSTATUS) and Pointer; the kernel writes the
    /// status zero-extended, so reading the low 32 bits is correct.
    status_or_pointer: usize,
    information: usize,
}

impl NtIoStatusBlock {
    fn new() -> NtIoStatusBlock {
        NtIoStatusBlock {
            status_or_pointer: 0,
            information: 0,
        }
    }
    fn status(&self) -> NtStatus {
        self.status_or_pointer as i32
    }
}

#[repr(C)]
#[derive(Default)]
struct NtFileBasicInformation {
    creation_time: i64,
    last_access_time: i64,
    last_write_time: i64,
    change_time: i64,
    file_attributes: u32,
}

#[repr(C)]
#[derive(Default)]
struct NtFileStandardInformation {
    allocation_size: i64,
    end_of_file: i64,
    number_of_links: u32,
    delete_pending: u8,
    directory: u8,
}

#[repr(C)]
#[derive(Default)]
struct NtFileAttributeTagInformation {
    file_attributes: u32,
    reparse_tag: u32,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtCreateFile(
        file_handle: *mut HANDLE,
        desired_access: AccessMask,
        object_attributes: *mut NtObjectAttributes,
        io_status_block: *mut NtIoStatusBlock,
        allocation_size: *mut i64,
        file_attributes: u32,
        share_access: u32,
        create_disposition: u32,
        create_options: u32,
        ea_buffer: *mut c_void,
        ea_length: u32,
    ) -> NtStatus;
    fn NtQueryInformationFile(
        file_handle: HANDLE,
        io_status_block: *mut NtIoStatusBlock,
        file_information: *mut c_void,
        length: u32,
        file_information_class: u32,
    ) -> NtStatus;
    fn NtSetInformationFile(
        file_handle: HANDLE,
        io_status_block: *mut NtIoStatusBlock,
        file_information: *mut c_void,
        length: u32,
        file_information_class: u32,
    ) -> NtStatus;
    fn NtQueryDirectoryFile(
        file_handle: HANDLE,
        event: HANDLE,
        apc_routine: *mut c_void,
        apc_context: *mut c_void,
        io_status_block: *mut NtIoStatusBlock,
        file_information: *mut c_void,
        length: u32,
        file_information_class: u32,
        return_single_entry: u8,
        file_name: *mut NtUnicodeString,
        restart_scan: u8,
    ) -> NtStatus;
}

// FILE_INFORMATION_CLASS values used here.
const FILE_BASIC_INFORMATION: u32 = 4;
const FILE_STANDARD_INFORMATION: u32 = 5;
const FILE_RENAME_INFORMATION: u32 = 10;
const FILE_NAMES_INFORMATION: u32 = 12;
const FILE_DISPOSITION_INFORMATION: u32 = 13;
const FILE_ATTRIBUTE_TAG_INFORMATION: u32 = 35;

// CreateDisposition values.
const FILE_OPEN: u32 = 1;
const FILE_CREATE: u32 = 2;

// CreateOptions values.
const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;
const FILE_OPEN_FOR_BACKUP_INTENT: u32 = 0x0000_4000;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

// Access masks (winnt.h generic + file-specific bits).
const FILE_LIST_DIRECTORY: AccessMask = 0x0001;
const FILE_READ_ATTRIBUTES: AccessMask = 0x0080;
const DELETE_ACCESS: AccessMask = 0x0001_0000;
const SYNCHRONIZE: AccessMask = 0x0010_0000;
const GENERIC_READ: AccessMask = 0x8000_0000;
const GENERIC_WRITE: AccessMask = 0x4000_0000;

const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4; // READ | WRITE | DELETE
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_REPARSE_POINT: u32 = 0x400;

// NTSTATUS codes we map precisely.
const STATUS_SUCCESS: NtStatus = 0;
const STATUS_NO_MORE_FILES: NtStatus = 0x8000_0006u32 as i32;
const STATUS_OBJECT_NAME_NOT_FOUND: NtStatus = 0xC000_0034u32 as i32;
const STATUS_OBJECT_PATH_NOT_FOUND: NtStatus = 0xC000_003Au32 as i32;
const STATUS_OBJECT_NAME_COLLISION: NtStatus = 0xC000_0035u32 as i32;
const STATUS_ACCESS_DENIED: NtStatus = 0xC000_0022u32 as i32;
const STATUS_NOT_A_DIRECTORY: NtStatus = 0xC000_0103u32 as i32;
const STATUS_DELETE_PENDING: NtStatus = 0xC000_0056u32 as i32;
const STATUS_DIRECTORY_NOT_EMPTY: NtStatus = 0xC000_0101u32 as i32;
const STATUS_CANNOT_DELETE: NtStatus = 0xC000_0121u32 as i32;
const STATUS_SHARING_VIOLATION: NtStatus = 0xC000_0043u32 as i32;
const STATUS_FILE_IS_A_DIRECTORY: NtStatus = 0xC000_00BAu32 as i32;
const STATUS_DISK_FULL: NtStatus = 0xC000_007Fu32 as i32;

fn map_nt(status: NtStatus, context: &str) -> super::VfsError {
    let ctx = context;
    match status {
        STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND | STATUS_DELETE_PENDING => {
            make_error(ErrorCode::NotFound, format!("{ctx}: path not found"))
        }
        STATUS_NOT_A_DIRECTORY => {
            make_error(ErrorCode::NotDirectory, format!("{ctx}: expected directory"))
        }
        STATUS_FILE_IS_A_DIRECTORY => {
            make_error(ErrorCode::NotRegularFile, format!("{ctx}: path is a directory"))
        }
        STATUS_ACCESS_DENIED | STATUS_CANNOT_DELETE | STATUS_SHARING_VIOLATION => {
            make_error(ErrorCode::PermissionDenied, format!("{ctx}: permission denied"))
        }
        STATUS_OBJECT_NAME_COLLISION | STATUS_DIRECTORY_NOT_EMPTY => {
            make_error(ErrorCode::AlreadyExists, format!("{ctx}: already exists"))
        }
        STATUS_DISK_FULL => make_error(ErrorCode::IoError, format!("{ctx}: disk full")),
        _ => make_error(
            ErrorCode::IoError,
            format!("{ctx}: NTSTATUS 0x{:08X}", status as u32),
        ),
    }
}

// ------------------------------------------------------- UTF conversion

/// UTF-8 -> UTF-16. Rust names are always valid UTF-8 (they arrive as
/// `String`/`&str`), so unlike the C++ MultiByteToWideChar path this
/// conversion is total.
fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().collect()
}

/// UTF-16 -> UTF-8; None on unpaired surrogates (the C++ failed the
/// conversion the same way with WC_ERR_INVALID_CHARS).
fn utf8(wide: &[u16]) -> Option<String> {
    String::from_utf16(wide).ok()
}

// ------------------------------------------------------- handle helpers

fn to_raw(handle: HANDLE) -> RawFd {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        plat::INVALID_FD
    } else {
        handle as RawFd
    }
}

fn to_handle(fd: RawFd) -> HANDLE {
    fd as HANDLE
}

struct H(RawFd);

impl H {
    fn get(&self) -> RawFd {
        self.0
    }
    fn release(mut self) -> RawFd {
        let fd = self.0;
        self.0 = plat::INVALID_FD;
        fd
    }
}

impl Drop for H {
    fn drop(&mut self) {
        if self.0 != plat::INVALID_FD {
            plat::close_file(self.0);
            self.0 = plat::INVALID_FD;
        }
    }
}

struct NtOpen {
    status: NtStatus,
    handle: RawFd,
}

/// Opens ONE component (`name`, already validated: no separators, no
/// dot segments) relative to the open directory `parent`. With
/// FILE_OPEN_REPARSE_POINT the object itself is opened, never
/// followed.
fn nt_open_relative(
    parent: RawFd,
    name: &[u16],
    access: AccessMask,
    disposition: u32,
    options: u32,
) -> NtOpen {
    let mut wname: Vec<u16> = name.to_vec();
    let mut us = NtUnicodeString {
        length: (wname.len() * 2) as u16,
        maximum_length: (wname.len() * 2) as u16,
        buffer: wname.as_mut_ptr(),
    };
    let mut oa = NtObjectAttributes {
        length: std::mem::size_of::<NtObjectAttributes>() as u32,
        root_directory: to_handle(parent),
        object_name: &mut us,
        attributes: 0, // case sensitivity follows the volume (see header note)
        security_descriptor: std::ptr::null_mut(),
        security_quality_of_service: std::ptr::null_mut(),
    };
    let mut iosb = NtIoStatusBlock::new();
    let mut raw: HANDLE = std::ptr::null_mut();
    let status = unsafe {
        NtCreateFile(
            &mut raw,
            access,
            &mut oa,
            &mut iosb,
            std::ptr::null_mut(),
            FILE_ATTRIBUTE_NORMAL,
            SHARE_ALL,
            disposition,
            options | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null_mut(),
            0,
        )
    };
    let handle = if status == STATUS_SUCCESS {
        to_raw(raw)
    } else {
        plat::INVALID_FD
    };
    NtOpen { status, handle }
}

#[derive(Clone, Copy, Default)]
struct WinStat {
    is_dir: bool,
    is_reparse: bool,
    size: u64,
    modified_ms: i64,
}

fn filetime_to_unix_ms(ft: i64) -> i64 {
    // FILETIME counts 100-ns ticks since 1601-01-01; the Unix epoch
    // offset is 11644473600 seconds.
    (ft - 116_444_736_000_000_000) / 10_000
}

/// Queries basic + standard + tag information on an open handle.
fn query_stat(handle: RawFd, out: &mut WinStat) -> bool {
    unsafe {
        let mut iosb = NtIoStatusBlock::new();
        let mut basic = NtFileBasicInformation::default();
        if NtQueryInformationFile(
            to_handle(handle),
            &mut iosb,
            &mut basic as *mut NtFileBasicInformation as *mut c_void,
            std::mem::size_of::<NtFileBasicInformation>() as u32,
            FILE_BASIC_INFORMATION,
        ) != STATUS_SUCCESS
        {
            return false;
        }
        let mut standard = NtFileStandardInformation::default();
        if NtQueryInformationFile(
            to_handle(handle),
            &mut iosb,
            &mut standard as *mut NtFileStandardInformation as *mut c_void,
            std::mem::size_of::<NtFileStandardInformation>() as u32,
            FILE_STANDARD_INFORMATION,
        ) != STATUS_SUCCESS
        {
            return false;
        }
        let mut attrs = basic.file_attributes;
        let mut tag = NtFileAttributeTagInformation::default();
        if NtQueryInformationFile(
            to_handle(handle),
            &mut iosb,
            &mut tag as *mut NtFileAttributeTagInformation as *mut c_void,
            std::mem::size_of::<NtFileAttributeTagInformation>() as u32,
            FILE_ATTRIBUTE_TAG_INFORMATION,
        ) == STATUS_SUCCESS
        {
            attrs = tag.file_attributes;
        }
        out.is_dir = standard.directory != 0;
        out.is_reparse = attrs & ATTR_REPARSE_POINT != 0;
        out.size = if standard.directory != 0 {
            0
        } else {
            standard.end_of_file.max(0) as u64
        };
        out.modified_ms = filetime_to_unix_ms(basic.last_write_time);
        true
    }
}

/// Stats one component by opening it for attributes only, relative to
/// its parent handle, without following reparse points.
fn stat_relative(parent: RawFd, name: &str, context: &str) -> VResult<WinStat> {
    let wname = wide(name);
    let opened = nt_open_relative(
        parent,
        &wname,
        FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_OPEN,
        FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT,
    );
    if opened.status != STATUS_SUCCESS {
        return Err(map_nt(opened.status, context));
    }
    let h = H(opened.handle);
    let mut st = WinStat::default();
    if !query_stat(h.get(), &mut st) {
        return Err(make_error(
            ErrorCode::IoError,
            format!("{context}: cannot stat entry"),
        ));
    }
    Ok(st)
}

/// True if `name` under `parent` is a plain disk file (the C++
/// GetFileType == FILE_TYPE_DISK confirmation used for non-directory
/// entries, so device objects are never treated as files).
fn is_disk_file(parent: RawFd, name: &str) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK};
    let wname = wide(name);
    let opened = nt_open_relative(
        parent,
        &wname,
        FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_OPEN,
        FILE_OPEN_REPARSE_POINT | FILE_NON_DIRECTORY_FILE,
    );
    if opened.status != STATUS_SUCCESS {
        return false;
    }
    let h = H(opened.handle);
    unsafe { GetFileType(to_handle(h.get())) == FILE_TYPE_DISK }
}

/// Enumerates the raw UTF-16 names inside an open directory handle.
/// Handle-relative (NtQueryDirectoryFile), never a path glob.
fn enumerate_names(dir: RawFd) -> VResult<Vec<Vec<u16>>> {
    let mut names = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut restart = true;
    loop {
        let mut iosb = NtIoStatusBlock::new();
        let status = unsafe {
            NtQueryDirectoryFile(
                to_handle(dir),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut iosb,
                buffer.as_mut_ptr() as *mut c_void,
                buffer.len() as u32,
                FILE_NAMES_INFORMATION,
                0,
                std::ptr::null_mut(),
                restart as u8,
            )
        };
        restart = false;
        if status == STATUS_NO_MORE_FILES {
            break;
        }
        if status != STATUS_SUCCESS {
            return Err(map_nt(status, "enumerate directory"));
        }
        let mut offset = 0usize;
        loop {
            // FILE_NAMES_INFORMATION: NextEntryOffset @0, FileIndex
            // @4, FileNameLength (bytes) @8, FileName (WCHAR) @12.
            let base = &buffer[offset..];
            let next = u32::from_ne_bytes(base[0..4].try_into().unwrap()) as usize;
            let name_len =
                u32::from_ne_bytes(base[8..12].try_into().unwrap()) as usize / 2;
            let mut name = Vec::with_capacity(name_len);
            for i in 0..name_len {
                let lo = base[12 + i * 2];
                let hi = base[13 + i * 2];
                name.push(u16::from_ne_bytes([lo, hi]));
            }
            if name != [0x2E] && name != [0x2E, 0x2E] {
                names.push(name);
            }
            if next == 0 {
                break;
            }
            offset += next;
        }
    }
    Ok(names)
}

/// Marks the object behind `handle` for deletion on close.
fn mark_delete(handle: RawFd) -> bool {
    let mut disp = [1u8; 1]; // FileDispositionInformation { BOOLEAN DeleteFile }
    let mut iosb = NtIoStatusBlock::new();
    unsafe {
        NtSetInformationFile(
            to_handle(handle),
            &mut iosb,
            disp.as_mut_ptr() as *mut c_void,
            disp.len() as u32,
            FILE_DISPOSITION_INFORMATION,
        ) == STATUS_SUCCESS
    }
}

/// Opens `name` relative to `parent` with DELETE access and marks it
/// deleted. Used for files and for directories already known to be
/// empty.
fn delete_relative(parent: RawFd, name: &str, is_dir: bool, context: &str) -> VResult<()> {
    let wname = wide(name);
    let options = FILE_OPEN_REPARSE_POINT
        | if is_dir {
            FILE_DIRECTORY_FILE
        } else {
            FILE_NON_DIRECTORY_FILE
        };
    let opened = nt_open_relative(parent, &wname, DELETE_ACCESS | SYNCHRONIZE, FILE_OPEN, options);
    if opened.status != STATUS_SUCCESS {
        return Err(map_nt(opened.status, context));
    }
    let h = H(opened.handle);
    if !mark_delete(h.get()) {
        return Err(make_error(
            ErrorCode::IoError,
            format!("{context}: cannot delete entry"),
        ));
    }
    Ok(()) // deletion completes when the handle closes (RAII)
}

/// Renames the object behind `handle` to the single component
/// `new_name` inside the directory `parent`. ReplaceIfExists mirrors
/// the POSIX behaviour split: renameat2(RENAME_NOREPLACE) vs plain
/// renameat.
fn rename_by_handle(
    handle: RawFd,
    parent: RawFd,
    new_name: &str,
    replace: bool,
    context: &str,
) -> VResult<()> {
    let wname = wide(new_name);
    // FILE_RENAME_INFORMATION layout: BOOLEAN ReplaceIfExists @0,
    // padding, HANDLE RootDirectory @8, ULONG FileNameLength @16,
    // WCHAR FileName[] @20.
    if wname.len() >= 256 {
        return Err(make_error(
            ErrorCode::BadRequest,
            format!("{context}: filename too long"),
        ));
    }
    let mut buf = vec![0u8; 20 + wname.len() * 2];
    buf[0] = replace as u8;
    buf[8..16].copy_from_slice(&(parent as usize).to_ne_bytes());
    buf[16..20].copy_from_slice(&((wname.len() * 2) as u32).to_ne_bytes());
    for (i, ch) in wname.iter().enumerate() {
        buf[20 + i * 2..22 + i * 2].copy_from_slice(&ch.to_ne_bytes());
    }
    let mut iosb = NtIoStatusBlock::new();
    let status = unsafe {
        NtSetInformationFile(
            to_handle(handle),
            &mut iosb,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            FILE_RENAME_INFORMATION,
        )
    };
    if status != STATUS_SUCCESS {
        return Err(map_nt(status, context));
    }
    Ok(())
}

// ------------------------------------------------------------------ root

impl SafeVfs {
    pub fn create(root_dir: &std::path::Path, allow_hidden: bool) -> VResult<SafeVfs> {
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        let canon = match std::fs::canonicalize(root_dir) {
            Ok(p) => p,
            Err(e) => {
                return Err(make_error(
                    ErrorCode::NotFound,
                    format!("Root directory inaccessible: {e}"),
                ))
            }
        };
        let meta = std::fs::metadata(&canon).map_err(|_| {
            make_error(ErrorCode::IoError, "Root directory inaccessible")
        })?;
        if !meta.is_dir() {
            return Err(make_error(ErrorCode::NotDirectory, "Root path is not a directory"));
        }
        // std::fs::canonicalize returns a verbatim (\\?\) path; that
        // form is what CreateFileW gets (it handles long paths), while
        // the stored display form drops the prefix, like the C++
        // std::filesystem::canonical result.
        let canon_str = canon.to_string_lossy().into_owned();
        let display = if let Some(rest) = canon_str.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = canon_str.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            canon_str.clone()
        };
        let wpath: Vec<u16> = canon_str.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wpath.as_ptr(),
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if to_raw(handle) == plat::INVALID_FD {
            return Err(make_error(ErrorCode::IoError, "open root directory failed"));
        }
        let root_fd = to_raw(handle);
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
        if ok == 0 || info.dwFileAttributes & ATTR_DIRECTORY == 0 {
            plat::close_file(root_fd);
            return Err(make_error(ErrorCode::NotDirectory, "Root path is not a directory"));
        }
        let name = std::path::Path::new(&display)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| display.clone());
        Ok(SafeVfs {
            root_fd,
            root_path: display,
            root_name: name,
            allow_hidden,
            swept_staging_count: AtomicUsize::new(0),
        })
    }

    fn open_dir_chain(&self, segments: &[String]) -> VResult<H> {
        use windows_sys::Win32::Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // Re-opening the root = duplicating its handle (the POSIX
        // backend re-opens "."; DuplicateHandle is the same
        // fresh-description move).
        let mut dup: HANDLE = std::ptr::null_mut();
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                to_handle(self.root_fd),
                GetCurrentProcess(),
                &mut dup,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 || to_raw(dup) == plat::INVALID_FD {
            return Err(make_error(ErrorCode::IoError, "open root directory failed"));
        }
        let mut cur = H(to_raw(dup));
        for seg in segments {
            let wseg = wide(seg);
            let opened = nt_open_relative(
                cur.get(),
                &wseg,
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT,
            );
            if opened.status != STATUS_SUCCESS {
                return Err(map_nt(opened.status, "open directory"));
            }
            let next = H(opened.handle);
            let mut st = WinStat::default();
            if !query_stat(next.get(), &mut st) {
                return Err(make_error(
                    ErrorCode::IoError,
                    "open directory: cannot stat entry",
                ));
            }
            if st.is_reparse {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "open directory: symbolic link blocked",
                ));
            }
            if !st.is_dir {
                return Err(make_error(
                    ErrorCode::NotDirectory,
                    "open directory: expected directory",
                ));
            }
            cur = next;
        }
        Ok(cur)
    }

    // ---------------------------------------------------------------- sweep

    pub fn sweep_staging(&self) -> usize {
        // The staleness horizon is expressed in epoch milliseconds to
        // match WinStat (the POSIX backend uses seconds).
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut swept = 0usize;
        self.sweep_recursive(self.root_fd, 0, &mut swept, now_ms - 60_000);
        self.swept_staging_count.store(swept, Ordering::Relaxed);
        swept
    }

    fn sweep_recursive(&self, dir_fd: RawFd, depth: usize, swept: &mut usize, stale_before: i64) {
        if depth > MAX_PATH_DEPTH {
            return;
        }
        let names = match enumerate_names(dir_fd) {
            Ok(n) => n,
            Err(_) => return, // best effort, like the POSIX sweep
        };
        let mut subdirs: Vec<String> = Vec::new();
        for wname in names {
            let name = match utf8(&wname) {
                Some(n) => n,
                None => continue,
            };
            let st = match stat_relative(dir_fd, &name, "sweep") {
                Ok(s) => s,
                Err(_) => continue,
            };
            if !st.is_dir && !st.is_reparse && is_internal_temp_name(&name) && st.modified_ms <= stale_before {
                if delete_relative(dir_fd, &name, false, "sweep").is_ok() {
                    *swept += 1;
                }
            } else if st.is_dir && !st.is_reparse {
                subdirs.push(name);
            }
        }
        for sub in subdirs {
            let wsub = wide(&sub);
            let opened = nt_open_relative(
                dir_fd,
                &wsub,
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT,
            );
            if opened.status == STATUS_SUCCESS {
                let h = H(opened.handle);
                self.sweep_recursive(h.get(), depth + 1, swept, stale_before);
            }
        }
    }

    // ------------------------------------------------------------- listing

    pub fn list_directory_limited(&self, rel_path: &str, limit: usize) -> VResult<Vec<FileEntry>> {
        let segs = self.split_and_validate(rel_path)?;
        let dir_fd = self.open_dir_chain(&segs)?;
        let names = enumerate_names(dir_fd.get())?;
        let base_rel = Self::normalize_clean_rel_path(&segs);
        let mut entries = Vec::new();
        for wname in names {
            let name = match utf8(&wname) {
                Some(n) => n,
                None => continue,
            };
            if is_internal_temp_name(&name) {
                continue;
            }
            if !self.allow_hidden && name.starts_with('.') {
                continue;
            }
            let st = match stat_relative(dir_fd.get(), &name, "list directory") {
                Ok(s) => s,
                Err(_) => continue,
            };
            // Explicitly ignore symbolic links and every non-regular,
            // non-directory object — the same rule as the POSIX listing.
            if st.is_reparse {
                continue;
            }
            if !st.is_dir && !is_disk_file(dir_fd.get(), &name) {
                continue;
            }
            let is_dir = st.is_dir;
            let child_rel = if base_rel == "/" {
                format!("/{name}")
            } else {
                format!("{base_rel}/{name}")
            };
            let mime = if is_dir {
                "inode/directory".to_string()
            } else {
                Self::mime_type_for_name(&name)
            };
            entries.push(FileEntry {
                name,
                rel_path: child_rel,
                is_dir,
                size: if is_dir { 0 } else { st.size },
                modified_ms: st.modified_ms,
                previewable: !is_dir && Self::is_previewable_mime(&mime),
                mime_type: mime,
            });
            if entries.len() >= limit {
                break;
            }
        }
        Ok(entries)
    }

    // ----------------------------------------------------------------- read

    pub fn open_file_for_read(&self, rel_path: &str) -> VResult<OpenedFile> {
        use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK};
        let segs = self.split_and_validate(rel_path)?;
        if segs.is_empty() {
            return Err(make_error(
                ErrorCode::NotRegularFile,
                "Cannot read root directory as file",
            ));
        }
        let filename = segs[segs.len() - 1].clone();
        let parent_fd = self.open_dir_chain(&segs[..segs.len() - 1])?;
        let wname = wide(&filename);
        let opened = nt_open_relative(
            parent_fd.get(),
            &wname,
            GENERIC_READ | SYNCHRONIZE,
            FILE_OPEN,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        );
        if opened.status != STATUS_SUCCESS {
            return Err(map_nt(opened.status, "open file"));
        }
        let h = H(opened.handle);
        let mut st = WinStat::default();
        if !query_stat(h.get(), &mut st) {
            return Err(make_error(ErrorCode::IoError, "fstat file failed"));
        }
        if st.is_reparse {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "open file: symbolic link blocked",
            ));
        }
        if st.is_dir {
            return Err(make_error(
                ErrorCode::NotRegularFile,
                "Requested path is a directory",
            ));
        }
        if unsafe { GetFileType(to_handle(h.get())) } != FILE_TYPE_DISK {
            return Err(make_error(ErrorCode::Forbidden, "Special file type blocked"));
        }
        Ok(OpenedFile {
            fd: h.release(),
            size: st.size,
            modified_ms: st.modified_ms,
            name: filename.clone(),
            mime_type: Self::mime_type_for_name(&filename),
        })
    }

    // -------------------------------------------------------------- uploads

    pub fn begin_atomic_upload(
        &self,
        dir_rel_path: &str,
        raw_filename: &str,
        allow_overwrite: bool,
    ) -> VResult<AtomicUpload> {
        let clean_name = self.validate_single_name(raw_filename)?;
        let dir_segs = self.split_and_validate(dir_rel_path)?;
        let parent_fd = self.open_dir_chain(&dir_segs)?;

        if let Ok(existing) = stat_relative(parent_fd.get(), &clean_name, "create staging file") {
            if existing.is_reparse {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Target is a symbolic link",
                ));
            }
            if existing.is_dir {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target is an existing directory",
                ));
            }
            if !allow_overwrite {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target file already exists",
                ));
            }
        }

        // Unpredictable staging names from the CSPRNG, fail-closed —
        // identical contract to the POSIX backend.
        for _ in 0..STAGING_CREATE_ATTEMPTS {
            let mut rnd = [0u8; STAGING_RANDOM_BYTES];
            if !csprng_bytes(&mut rnd) {
                return Err(make_error(
                    ErrorCode::InternalError,
                    "Secure random source unavailable for staging file",
                ));
            }
            let tmp_name = format!("{}{}", TMP_PREFIX, bytes_to_hex(&rnd));
            let wtmp = wide(&tmp_name);
            let created = nt_open_relative(
                parent_fd.get(),
                &wtmp,
                GENERIC_WRITE | SYNCHRONIZE,
                FILE_CREATE,
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
            );
            if created.status == STATUS_SUCCESS {
                return Ok(AtomicUpload {
                    parent_fd: parent_fd.release(),
                    tmp_fd: created.handle,
                    tmp_name,
                    target_name: clean_name,
                    allow_overwrite,
                    committed: false,
                    bytes_written: 0,
                });
            }
            if created.status != STATUS_OBJECT_NAME_COLLISION {
                return Err(map_nt(created.status, "create staging file"));
            }
        }
        Err(make_error(
            ErrorCode::AlreadyExists,
            "Could not allocate a unique staging file name",
        ))
    }

    // ------------------------------------------------------- mkdir / rename

    pub fn create_directory(&self, parent_rel_path: &str, folder_name: &str) -> VResult<()> {
        let clean_name = self.validate_single_name(folder_name)?;
        let parent_segs = self.split_and_validate(parent_rel_path)?;
        let parent_fd = self.open_dir_chain(&parent_segs)?;
        let wname = wide(&clean_name);
        let created = nt_open_relative(
            parent_fd.get(),
            &wname,
            FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_CREATE,
            FILE_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT,
        );
        if created.status != STATUS_SUCCESS {
            return Err(map_nt(created.status, "create directory"));
        }
        let _h = H(created.handle);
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
        let old_st = stat_relative(parent_fd.get(), &old_name, "stat rename source")?;
        if old_st.is_reparse {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "Cannot rename symbolic link",
            ));
        }
        if stat_relative(parent_fd.get(), &clean_new, "stat rename destination").is_ok() {
            return Err(make_error(
                ErrorCode::AlreadyExists,
                "Destination name already exists",
            ));
        }
        let wold = wide(&old_name);
        let options = FILE_OPEN_REPARSE_POINT
            | if old_st.is_dir {
                FILE_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT
            } else {
                FILE_NON_DIRECTORY_FILE
            };
        let opened = nt_open_relative(
            parent_fd.get(),
            &wold,
            DELETE_ACCESS | SYNCHRONIZE,
            FILE_OPEN,
            options,
        );
        if opened.status != STATUS_SUCCESS {
            return Err(map_nt(opened.status, "rename"));
        }
        let h = H(opened.handle);
        // NOREPLACE: a destination appearing after the stat above
        // yields NAME_COLLISION -> AlreadyExists, never a silent
        // overwrite.
        rename_by_handle(h.get(), parent_fd.get(), &clean_new, false, "rename")
    }

    // ---------------------------------------------------------------- delete

    fn validate_delete_tree(&self, dir_fd: RawFd, depth: usize, total: &mut usize) -> VResult<()> {
        if depth > MAX_PATH_DEPTH {
            return Err(make_error(
                ErrorCode::BadRequest,
                "Directory delete depth exceeded",
            ));
        }
        let names = enumerate_names(dir_fd)?;
        let mut subdirs: Vec<String> = Vec::new();
        for wname in names {
            let name = match utf8(&wname) {
                Some(n) => n,
                None => {
                    return Err(make_error(
                        ErrorCode::InvalidArgument,
                        "directory entry is not valid UTF-8",
                    ))
                }
            };
            *total += 1;
            if *total > MAX_DELETE_ENTRIES {
                return Err(make_error(
                    ErrorCode::PayloadTooLarge,
                    "Directory delete exceeds maximum entry count",
                ));
            }
            let st = stat_relative(dir_fd, &name, "fstatat delete validation")?;
            if st.is_reparse {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to delete tree containing a symbolic link",
                ));
            }
            if st.is_dir {
                subdirs.push(name);
            } else if !is_disk_file(dir_fd, &name) {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to delete tree containing a special file",
                ));
            }
        }
        for sub in subdirs {
            let wsub = wide(&sub);
            let opened = nt_open_relative(
                dir_fd,
                &wsub,
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT,
            );
            if opened.status != STATUS_SUCCESS {
                return Err(map_nt(opened.status, "open subdir for delete validation"));
            }
            let h = H(opened.handle);
            let mut st = WinStat::default();
            if !query_stat(h.get(), &mut st) || st.is_reparse {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to delete tree containing a symbolic link",
                ));
            }
            self.validate_delete_tree(h.get(), depth + 1, total)?;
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
        let wname = wide(name);
        let sub = nt_open_relative(
            parent_fd,
            &wname,
            FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT,
        );
        if sub.status != STATUS_SUCCESS {
            return Err(map_nt(sub.status, "open subdir for delete"));
        }
        let sub = H(sub.handle);
        let names = enumerate_names(sub.get())?;
        let mut children: Vec<(String, bool)> = Vec::new();
        for wn in names {
            let cname = match utf8(&wn) {
                Some(n) => n,
                None => {
                    return Err(make_error(
                        ErrorCode::InvalidArgument,
                        "directory entry is not valid UTF-8",
                    ))
                }
            };
            let st = stat_relative(sub.get(), &cname, "fstatat delete")?;
            if st.is_reparse {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to traverse symbolic link during delete",
                ));
            }
            if !st.is_dir && !is_disk_file(sub.get(), &cname) {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to unlink special file during delete",
                ));
            }
            children.push((cname, st.is_dir));
        }
        for (cname, is_dir) in children {
            if is_dir {
                self.remove_dir_recursive(sub.get(), &cname, depth + 1)?;
            } else {
                delete_relative(sub.get(), &cname, false, "unlinkat child")?;
            }
        }
        drop(sub);
        delete_relative(parent_fd, name, true, "unlinkat dir")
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
        let st = stat_relative(parent_fd.get(), &target, "stat delete target")?;
        if st.is_reparse {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "Refusing to delete symbolic link",
            ));
        }
        if st.is_dir {
            // Two-phase delete, identical to POSIX: validate the whole
            // subtree first (any link/special file aborts with nothing
            // unlinked), only then run the unlinking pass.
            let wtarget = wide(&target);
            let sub = nt_open_relative(
                parent_fd.get(),
                &wtarget,
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT,
            );
            if sub.status != STATUS_SUCCESS {
                return Err(map_nt(sub.status, "open dir for delete validation"));
            }
            let sub = H(sub.handle);
            let mut total = 0usize;
            self.validate_delete_tree(sub.get(), 0, &mut total)?;
            drop(sub);
            return self.remove_dir_recursive(parent_fd.get(), &target, 0);
        }
        // Refuse special files consistently with the read/list paths.
        if !is_disk_file(parent_fd.get(), &target) {
            return Err(make_error(
                ErrorCode::SymlinkBlocked,
                "Refusing to delete special file",
            ));
        }
        delete_relative(parent_fd.get(), &target, false, "unlinkat")
    }
}

impl OpenedFile {
    /// Positioned read (ReadFile with OVERLAPPED) of up to `len`
    /// bytes at `offset`.
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        plat::file_read_at(self.fd, buf, offset)
    }
}

impl AtomicUpload {
    pub fn write_chunk(&mut self, data: &[u8]) -> VResult<()> {
        use windows_sys::Win32::Storage::FileSystem::WriteFile;
        if self.tmp_fd == plat::INVALID_FD || self.committed {
            return Err(make_error(ErrorCode::InternalError, "Invalid upload state"));
        }
        let mut offset = 0usize;
        while offset < data.len() {
            let want = (data.len() - offset).min(u32::MAX as usize) as u32;
            let mut wrote: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    to_handle(self.tmp_fd),
                    data[offset..].as_ptr(),
                    want,
                    &mut wrote,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(make_error(ErrorCode::IoError, "upload write failed"));
            }
            offset += wrote as usize;
            self.bytes_written += wrote as u64;
        }
        Ok(())
    }

    pub fn commit(mut self) -> VResult<()> {
        use windows_sys::Win32::Storage::FileSystem::FlushFileBuffers;
        if self.tmp_fd == plat::INVALID_FD || self.parent_fd == plat::INVALID_FD || self.committed {
            return Err(make_error(
                ErrorCode::InternalError,
                "Cannot commit closed upload",
            ));
        }
        // Same pre-rename target checks as the POSIX backend. (On an
        // early error return, Drop aborts and removes the staging
        // file, exactly like the POSIX flow.)
        let mut target_exists = false;
        if let Ok(target) = stat_relative(self.parent_fd, &self.target_name, "upload commit") {
            target_exists = true;
            if target.is_reparse {
                return Err(make_error(
                    ErrorCode::SymlinkBlocked,
                    "Refusing to overwrite symbolic link",
                ));
            }
            if target.is_dir {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target is an existing directory",
                ));
            }
            if !self.allow_overwrite {
                return Err(make_error(
                    ErrorCode::AlreadyExists,
                    "Target file already exists",
                ));
            }
        }

        // Durability before the rename, exactly like fdatasync on
        // POSIX: a flush failure is a commit failure — no rename.
        if unsafe { FlushFileBuffers(to_handle(self.tmp_fd)) } == 0 {
            return Err(make_error(ErrorCode::IoError, "upload commit flush failed"));
        }

        // Rename by handle: a DELETE-access handle on the staging
        // file, renamed relative to the parent directory handle.
        // ReplaceIfExists is true only on the caller-requested
        // replacement path (with an existing regular target verified
        // above); every other commit is NOREPLACE-atomic.
        let wtmp = wide(&self.tmp_name);
        let rename_handle = nt_open_relative(
            self.parent_fd,
            &wtmp,
            DELETE_ACCESS | SYNCHRONIZE,
            FILE_OPEN,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
        );
        if rename_handle.status != STATUS_SUCCESS {
            return Err(map_nt(rename_handle.status, "upload commit"));
        }
        let rename_handle = H(rename_handle.handle);
        plat::close_file(self.tmp_fd);
        self.tmp_fd = plat::INVALID_FD;
        let replace = self.allow_overwrite && target_exists;
        rename_by_handle(
            rename_handle.get(),
            self.parent_fd,
            &self.target_name,
            replace,
            "upload commit",
        )?;
        self.committed = true;
        // Best-effort parent-directory flush, mirroring the POSIX
        // fsync note: the rename already happened; only name
        // durability is at stake.
        unsafe { FlushFileBuffers(to_handle(self.parent_fd)) };
        Ok(())
    }

    pub fn abort(&mut self) {
        if self.tmp_fd != plat::INVALID_FD {
            plat::close_file(self.tmp_fd);
            self.tmp_fd = plat::INVALID_FD;
        }
        if !self.committed && self.parent_fd != plat::INVALID_FD && !self.tmp_name.is_empty() {
            let _ = delete_relative(self.parent_fd, &self.tmp_name, false, "abort upload");
            self.committed = true;
        }
    }
}
