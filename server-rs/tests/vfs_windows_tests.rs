//! Windows-only VFS confinement tests: ports of the C++
//! `safe_vfs_win` cases from `legacy-cpp/tests/test_core.cpp`.
//! Symlinks and junctions (reparse points) must be created for real
//! and then refused by the NT handle-relative backend — listings
//! must hide them, opens through them must fail, and a delete tree
//! containing one must be refused atomically. Creation is
//! hard-asserted: on the CI runner (elevated) both symlink creation
//! and `mklink /J` succeed, so a silent skip would fake the
//! evidence these tests exist to produce.

#![cfg(windows)]

use aegislan_rs::vfs::{ErrorCode, SafeVfs};
use std::fs;
use std::os::windows::fs::{symlink_dir, symlink_file};
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_vault(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "aegislan-rs-win-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn outside_file(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "aegislan-rs-win-outside-{}-{}.txt",
        std::process::id(),
        tag
    ));
    fs::write(&p, b"outside-secret").unwrap();
    p
}

fn outside_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "aegislan-rs-win-outdir-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("secret.txt"), b"outside-secret").unwrap();
    d
}

/// Create a directory junction with mklink /J (no privilege needed),
/// exactly like the C++ test. Hard-asserts success. Paths are passed
/// in pure backslash form: mklink is a cmd.exe builtin whose own
/// argument parser treats `/` as a switch prefix, so a link path
/// built with `join("tree/j")` (mixed separators) is misparsed.
fn make_junction(link: &Path, target: &Path) {
    let link_s = link.to_string_lossy().replace('/', "\\");
    let target_s = target.to_string_lossy().replace('/', "\\");
    let status = Command::new("cmd")
        .args(["/c", "mklink", "/J", &link_s, &target_s])
        .status()
        .expect("mklink must run");
    assert!(status.success(), "mklink /J failed for {link:?}");
    assert!(
        fs::symlink_metadata(link).is_ok(),
        "junction was not created at {link:?}"
    );
}

fn vfs(root: &Path) -> SafeVfs {
    SafeVfs::create(root, false).expect("vfs")
}

#[test]
fn file_symlink_escape_refused() {
    let root = temp_vault("wsymfile");
    let outside = outside_file("wsymfile");
    symlink_file(&outside, root.join("escape")).expect("symlink creation must succeed");
    let v = vfs(&root);
    assert_eq!(
        v.open_file_for_read("/escape").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    let entries = v.list_directory("/").unwrap();
    assert!(entries.iter().all(|e| e.name != "escape"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn dir_symlink_escape_refused() {
    let root = temp_vault("wsymdir");
    let outdir = outside_dir("wsymdir");
    symlink_dir(&outdir, root.join("dirlink")).expect("dir symlink creation must succeed");
    let v = vfs(&root);
    // Opening a file THROUGH the link, and listing the link itself,
    // are both refused.
    assert_eq!(
        v.open_file_for_read("/dirlink/secret.txt").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    assert_eq!(
        v.list_directory("/dirlink").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    let entries = v.list_directory("/").unwrap();
    assert!(entries.iter().all(|e| e.name != "dirlink"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn junction_escape_refused() {
    let root = temp_vault("wjunction");
    let outdir = outside_dir("wjunction");
    make_junction(&root.join("jlink"), &outdir);
    let v = vfs(&root);
    assert_eq!(
        v.open_file_for_read("/jlink/secret.txt").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    assert_eq!(
        v.list_directory("/jlink").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    let entries = v.list_directory("/").unwrap();
    assert!(entries.iter().all(|e| e.name != "jlink"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn junction_as_intermediate_component_refused() {
    // A junction buried one level down, used as an intermediate
    // component of a longer path — the per-component reparse check
    // in the directory chain must still stop it.
    let root = temp_vault("wjmid");
    let outdir = outside_dir("wjmid");
    fs::create_dir(root.join("mid")).unwrap();
    make_junction(&root.join("mid/j"), &outdir);
    let v = vfs(&root);
    assert_eq!(
        v.open_file_for_read("/mid/j/secret.txt").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    assert_eq!(
        v.list_directory("/mid/j").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    let entries = v.list_directory("/mid").unwrap();
    assert!(entries.iter().all(|e| e.name != "j"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn delete_tree_with_junction_refused_atomically() {
    let root = temp_vault("wdelj");
    let outdir = outside_dir("wdelj");
    fs::create_dir_all(root.join("tree")).unwrap();
    fs::write(root.join("tree/keep.txt"), b"keep").unwrap();
    make_junction(&root.join("tree/j"), &outdir);
    let v = vfs(&root);
    assert_eq!(
        v.delete_entry("/tree").err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    // Two-phase validation: nothing was unlinked, and the junction
    // target outside the vault is untouched.
    assert_eq!(fs::read(root.join("tree/keep.txt")).unwrap(), b"keep");
    assert_eq!(
        fs::read(outdir.join("secret.txt")).unwrap(),
        b"outside-secret"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn upload_onto_symlink_target_refused() {
    let root = temp_vault("wupsym");
    let outside = outside_file("wupsym");
    symlink_file(&outside, root.join("escape")).expect("symlink creation must succeed");
    let v = vfs(&root);
    assert_eq!(
        v.begin_atomic_upload("/", "escape", true).err().unwrap().code,
        ErrorCode::SymlinkBlocked
    );
    // The outside file was not truncated or replaced.
    assert_eq!(fs::read(&outside).unwrap(), b"outside-secret");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unicode_filenames_round_trip() {
    // Bengali + accented names must survive upload, listing, open
    // and rename through the UTF-16 NT layer.
    let root = temp_vault("wunicode");
    let v = vfs(&root);
    let name = "আমার ফাইল-ñ.txt";
    let mut up = v.begin_atomic_upload("/", name, false).unwrap();
    up.write_chunk("হ্যালো".as_bytes()).unwrap();
    up.commit().unwrap();
    assert!(root.join(name).exists());
    let entries = v.list_directory("/").unwrap();
    assert!(entries.iter().any(|e| e.name == name));
    let f = v.open_file_for_read(&format!("/{name}")).unwrap();
    assert_eq!(f.size, "হ্যালো".len() as u64);
    v.rename_entry(&format!("/{name}"), "নতুন নাম.txt").unwrap();
    assert!(root.join("নতুন নাম.txt").exists());
    let _ = fs::remove_dir_all(&root);
}
