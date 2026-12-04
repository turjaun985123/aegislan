//! VFS ports of the C++ safe_vfs test substance: traversal + symlink
//! confinement, hidden/staging rules, upload staging + 409 collision,
//! rename no-replace, two-phase delete, census, staging sweep, MIME.
//! Cross-platform: on Windows the symlink cases run against the NT
//! handle-relative backend (reparse points are refused there too);
//! creation is hard-asserted so a privilege failure can never pass
//! silently as a skip.

use aegislan_rs::vfs::{ErrorCode, SafeVfs};
use std::fs;
use std::path::{Path, PathBuf};

fn temp_vault(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "aegislan-rs-vfs-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A file outside any vault, for escape links to point at.
fn outside_file(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "aegislan-rs-outside-{}-{}.txt",
        std::process::id(),
        tag
    ));
    fs::write(&p, b"outside").unwrap();
    p
}

/// A directory outside any vault, for escape dir-links to point at.
fn outside_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "aegislan-rs-outdir-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("secret.txt"), b"outside").unwrap();
    d
}

#[cfg(unix)]
fn make_file_link(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}
#[cfg(windows)]
fn make_file_link(target: &Path, link: &Path) {
    std::os::windows::fs::symlink_file(target, link).unwrap();
}
#[cfg(unix)]
fn make_dir_link(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}
#[cfg(windows)]
fn make_dir_link(target: &Path, link: &Path) {
    std::os::windows::fs::symlink_dir(target, link).unwrap();
}

/// Expected code when a symlink is an intermediate path component:
/// Linux openat2/O_NOFOLLOW yields ENOTDIR (mapped NotDirectory);
/// the NT backend checks the reparse tag on every component and
/// reports SymlinkBlocked. Both refuse — only the code differs.
#[cfg(unix)]
const INTERMEDIATE_LINK_CODE: ErrorCode = ErrorCode::NotDirectory;
#[cfg(windows)]
const INTERMEDIATE_LINK_CODE: ErrorCode = ErrorCode::SymlinkBlocked;

fn vfs(root: &Path) -> SafeVfs {
    SafeVfs::create(root, false).expect("vfs")
}

#[test]
fn list_and_open_round_trip() {
    let root = temp_vault("basic");
    fs::write(root.join("hello.txt"), b"hello").unwrap();
    fs::create_dir(root.join("Photos")).unwrap();
    fs::write(root.join("Photos/aurora.png"), b"PNG").unwrap();
    let v = vfs(&root);
    let entries = v.list_directory("/").unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"hello.txt"));
    assert!(names.contains(&"Photos"));
    let f = v.open_file_for_read("/Photos/aurora.png").unwrap();
    assert_eq!(f.size, 3);
    assert_eq!(f.mime_type, "image/png");
    assert_eq!(f.name, "aurora.png");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn dot_segment_traversal_blocked() {
    let root = temp_vault("traversal");
    fs::write(root.join("hello.txt"), b"hi").unwrap();
    let v = vfs(&root);
    for p in ["/../hello.txt", "/a/../../etc/passwd", "/..", "/./../x", "/a/./b"] {
        let err = v.open_file_for_read(p).err().expect("must fail");
        assert_eq!(err.code, ErrorCode::PathTraversal, "path {p}");
    }
    let err = v.list_directory("/../../").err().unwrap();
    assert_eq!(err.code, ErrorCode::PathTraversal);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn backslash_and_control_blocked() {
    let root = temp_vault("backslash");
    let v = vfs(&root);
    let err = v.open_file_for_read("/a\\b").err().unwrap();
    assert_eq!(err.code, ErrorCode::PathTraversal);
    let err = v.open_file_for_read("/a\u{1}b").err().unwrap();
    assert_eq!(err.code, ErrorCode::PathTraversal);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn symlink_escape_blocked_everywhere() {
    let root = temp_vault("symlink");
    let outside = outside_file("symlink");
    let outdir = outside_dir("symlink");
    fs::write(root.join("real.txt"), b"real").unwrap();
    make_file_link(&outside, &root.join("escape"));
    fs::create_dir(root.join("sub")).unwrap();
    make_dir_link(&outdir, &root.join("sub/dirlink"));
    make_file_link(Path::new("real.txt"), &root.join("filelink"));
    let v = vfs(&root);
    // Final-component symlink (file and dir forms).
    assert_eq!(
        v.open_file_for_read("/escape").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    assert_eq!(
        v.open_file_for_read("/filelink").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    // Symlink as an intermediate directory component: refused on
    // every platform (the error code differs — see
    // INTERMEDIATE_LINK_CODE).
    assert_eq!(
        v.open_file_for_read("/sub/dirlink/secret.txt").err().unwrap().code,
        INTERMEDIATE_LINK_CODE
    );
    assert_eq!(
        v.list_directory("/sub/dirlink").err().unwrap().code,
        INTERMEDIATE_LINK_CODE
    );
    // Listings hide symlinks entirely.
    let entries = v.list_directory("/").unwrap();
    assert!(entries.iter().all(|e| e.name != "escape" && e.name != "filelink"));
    // Delete / rename of a symlink are refused, link left in place.
    assert_eq!(
        v.delete_entry("/escape").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    assert!(root.join("escape").exists() || root.join("escape").symlink_metadata().is_ok());
    assert_eq!(
        v.rename_entry("/filelink", "x.txt").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    // Upload onto a symlink target is refused.
    assert_eq!(
        v.begin_atomic_upload("/", "escape", true).err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hidden_and_staging_names_blocked() {
    let root = temp_vault("hidden");
    fs::write(root.join(".secret"), b"x").unwrap();
    let v = vfs(&root);
    assert_eq!(
        v.open_file_for_read("/.secret").err().unwrap().code,
        ErrorCode::HiddenBlocked
    );
    let entries = v.list_directory("/").unwrap();
    assert!(entries.is_empty());
    assert_eq!(
        v.validate_single_name(".aegislan_tmp_abc").err().unwrap().code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        v.validate_single_name(".hidden").err().unwrap().code,
        ErrorCode::HiddenBlocked
    );
    assert_eq!(
        v.validate_single_name("..").err().unwrap().code,
        ErrorCode::PathTraversal
    );
    assert_eq!(
        v.validate_single_name("a/b").err().unwrap().code,
        ErrorCode::PathTraversal
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn upload_commit_and_collision() {
    let root = temp_vault("upload");
    let v = vfs(&root);
    let mut up = v.begin_atomic_upload("/", "data.bin", false).unwrap();
    up.write_chunk(b"first").unwrap();
    up.commit().unwrap();
    assert_eq!(fs::read(root.join("data.bin")).unwrap(), b"first");
    // Second upload without overwrite -> AlreadyExists at begin.
    assert_eq!(
        v.begin_atomic_upload("/", "data.bin", false).err().unwrap().code,
        ErrorCode::AlreadyExists
    );
    // With overwrite it replaces.
    let mut up2 = v.begin_atomic_upload("/", "data.bin", true).unwrap();
    up2.write_chunk(b"second").unwrap();
    up2.commit().unwrap();
    assert_eq!(fs::read(root.join("data.bin")).unwrap(), b"second");
    // Abandoned upload leaves no staging residue.
    {
        let mut up3 = v.begin_atomic_upload("/", "gone.bin", false).unwrap();
        up3.write_chunk(b"partial").unwrap();
    }
    let entries = v.list_directory("/").unwrap();
    assert!(entries.iter().all(|e| e.name != "gone.bin"));
    assert!(!root.join("gone.bin").exists());
    let names: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().all(|n| !n.starts_with(".aegislan_tmp_")),
        "staging residue: {names:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mkdir_rename_delete() {
    let root = temp_vault("mutate");
    let v = vfs(&root);
    v.create_directory("/", "Docs").unwrap();
    assert!(root.join("Docs").is_dir());
    assert_eq!(
        v.create_directory("/", "Docs").err().unwrap().code,
        ErrorCode::AlreadyExists
    );
    fs::write(root.join("Docs/a.txt"), b"a").unwrap();
    fs::write(root.join("Docs/b.txt"), b"b").unwrap();
    // Rename onto an existing name -> 409, both intact.
    assert_eq!(
        v.rename_entry("/Docs/a.txt", "b.txt").err().unwrap().code,
        ErrorCode::AlreadyExists
    );
    assert_eq!(fs::read(root.join("Docs/a.txt")).unwrap(), b"a");
    v.rename_entry("/Docs/a.txt", "c.txt").unwrap();
    assert!(root.join("Docs/c.txt").exists());
    // Recursive delete.
    v.delete_entry("/Docs").unwrap();
    assert!(!root.join("Docs").exists());
    // Root is protected.
    assert_eq!(
        v.delete_entry("/").err().unwrap().code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        v.rename_entry("/", "x").err().unwrap().code,
        ErrorCode::Forbidden
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn delete_tree_with_symlink_refused_atomically() {
    let root = temp_vault("deltree");
    let outside = outside_file("deltree");
    fs::create_dir_all(root.join("tree/inner")).unwrap();
    fs::write(root.join("tree/inner/keep.txt"), b"keep").unwrap();
    make_file_link(&outside, &root.join("tree/inner/bad"));
    let v = vfs(&root);
    assert_eq!(
        v.delete_entry("/tree").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    // Two-phase: nothing was unlinked.
    assert_eq!(fs::read(root.join("tree/inner/keep.txt")).unwrap(), b"keep");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn census_counts_and_truncation() {
    let root = temp_vault("census");
    fs::create_dir_all(root.join("d1/d2")).unwrap();
    for i in 0..10 {
        fs::write(root.join(format!("f{i}.txt")), b"x").unwrap();
    }
    fs::write(root.join("d1/inner.txt"), b"yy").unwrap();
    let outside = outside_file("census");
    make_file_link(&outside, &root.join("link"));
    let v = vfs(&root);
    let sum = v.compute_summary(10000);
    assert_eq!(sum.files, 11);
    assert_eq!(sum.dirs, 2);
    assert_eq!(sum.total_bytes, 12);
    assert!(!sum.truncated);
    let small = v.compute_summary(3);
    assert!(small.truncated);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sweep_removes_only_stale_staging() {
    let root = temp_vault("sweep");
    let stale = root.join(".aegislan_tmp_deadbeef");
    fs::write(&stale, b"old").unwrap();
    // Backdate the stale file by 1 hour. (Write access is required:
    // Windows refuses set_modified on a read-only handle.)
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let f = fs::OpenOptions::new()
        .write(true)
        .open(&stale)
        .unwrap();
    f.set_modified(past).unwrap();
    drop(f);
    let fresh = root.join(".aegislan_tmp_fresh");
    fs::write(&fresh, b"new").unwrap();
    let v = vfs(&root);
    let swept = v.sweep_staging();
    assert_eq!(swept, 1);
    assert!(!stale.exists());
    assert!(fresh.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn percent_decode_strict_rules() {
    assert_eq!(
        SafeVfs::percent_decode_strict(b"/a%20b").unwrap(),
        b"/a b".to_vec()
    );
    assert_eq!(
        SafeVfs::percent_decode_strict(b"/%2e%2e/x").unwrap(),
        b"/../x".to_vec()
    );
    assert!(SafeVfs::percent_decode_strict(b"/%zz").is_err());
    assert!(SafeVfs::percent_decode_strict(b"/%2").is_err());
    assert_eq!(
        SafeVfs::percent_decode_strict(b"/%00").err().unwrap().code,
        ErrorCode::PathTraversal
    );
    assert_eq!(
        SafeVfs::percent_decode_strict(b"/%5c").err().unwrap().code,
        ErrorCode::PathTraversal
    );
}

#[test]
fn mime_table() {
    assert_eq!(SafeVfs::mime_type_for_name("a.PNG"), "image/png");
    assert_eq!(SafeVfs::mime_type_for_name("a.txt"), "text/plain; charset=utf-8");
    assert_eq!(SafeVfs::mime_type_for_name("a.cc"), "application/octet-stream");
    assert_eq!(SafeVfs::mime_type_for_name("noext"), "application/octet-stream");
    assert_eq!(
        SafeVfs::mime_type_for_name("x.apk"),
        "application/vnd.android.package-archive"
    );
    assert!(SafeVfs::is_previewable_mime("application/pdf"));
    assert!(!SafeVfs::is_previewable_mime("application/zip"));
}

#[test]
fn root_must_exist_and_be_dir() {
    let root = temp_vault("rootcheck");
    let file = root.join("afile");
    fs::write(&file, b"x").unwrap();
    assert_eq!(
        SafeVfs::create(&file, false).err().unwrap().code,
        ErrorCode::NotDirectory
    );
    assert_eq!(
        SafeVfs::create(&root.join("missing"), false).err().unwrap().code,
        ErrorCode::NotFound
    );
    // A symlinked root path is canonicalised at create.
    let link = root.join("rootlink");
    let real = root.join("realroot");
    fs::create_dir(&real).unwrap();
    make_dir_link(&real, &link);
    let v = SafeVfs::create(&link, false).unwrap();
    let canon = real.canonicalize().unwrap().to_string_lossy().into_owned();
    // The stored display path strips the Windows verbatim prefix.
    #[cfg(windows)]
    let canon = canon
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| canon.strip_prefix(r"\\?\").map(|s| s.to_string()))
        .unwrap_or(canon);
    assert_eq!(v.root_path(), canon);
    let _ = fs::remove_dir_all(&root);
}
