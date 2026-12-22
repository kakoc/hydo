//! File operations with the semantics of the Python calls hydo-build made (`shutil.copy`,
//! `shutil.copy2`, `shutil.copytree(symlinks=True)`, `os.makedirs`, `open(.., "w")`, `os.walk`),
//! because the staged tree is what mke2fs -d and the cpio writer read: its names, file modes and
//! links must come out the same. Times do not matter (fix_mtimes sets every one afterwards).

use crate::Fail;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub fn io_fail(what: &str, p: &Path, e: io::Error) -> Fail {
    Fail::Crash(format!("{what} {}: {e}", p.display()))
}

pub fn lexists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

pub fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// `os.makedirs(p, exist_ok=True)`.
pub fn makedirs(p: &Path) -> Result<(), Fail> {
    fs::create_dir_all(p).map_err(|e| io_fail("cannot create directory", p, e))
}

/// `open(p, "w").write(text)`.
pub fn write_text(p: &Path, text: &str) -> Result<(), Fail> {
    fs::write(p, text.as_bytes()).map_err(|e| io_fail("cannot write", p, e))
}

pub fn write_bytes(p: &Path, b: &[u8]) -> Result<(), Fail> {
    fs::write(p, b).map_err(|e| io_fail("cannot write", p, e))
}

/// The names under `root` of the regular files that have more than one name, by their file
/// (device, inode); each list in walk order.
pub fn linked_names(
    root: &Path,
) -> Result<std::collections::HashMap<(u64, u64), Vec<PathBuf>>, Fail> {
    let mut m: std::collections::HashMap<(u64, u64), Vec<PathBuf>> = Default::default();
    for w in walk(root)? {
        for f in &w.files {
            let p = w.dir.join(f);
            if let Ok(md) = fs::symlink_metadata(&p) {
                if md.is_file() && md.nlink() > 1 {
                    m.entry((md.dev(), md.ino())).or_default().push(p);
                }
            }
        }
    }
    Ok(m)
}

/// Milestone 453 (tentative number): new bytes `b` for the file at `p`, as an in-place write
/// gives them to every name of the file, without changing the file: a file of one name is
/// written in place, one of several names is replaced under each of `names` (its names in the
/// tree, `p` among them; [`linked_names`]) by one new file with its mode. So a name outside the
/// tree, such as a build's kept layer (`oci::LayerCache`), keeps its bytes.
pub fn replace_file(p: &Path, b: &[u8], names: &[PathBuf]) -> Result<(), Fail> {
    let md = fs::symlink_metadata(p).map_err(|e| io_fail("cannot read", p, e))?;
    if md.nlink() <= 1 {
        return write_bytes(p, b);
    }
    let name = p.file_name().unwrap_or_default().to_string_lossy();
    let tmp = p.with_file_name(format!(".{name}.hydo-new"));
    write_bytes(&tmp, b)?;
    fs::set_permissions(&tmp, md.permissions()).map_err(|e| io_fail("cannot chmod", &tmp, e))?;
    let mut all: Vec<&Path> = names.iter().map(PathBuf::as_path).collect();
    if !all.contains(&p) {
        all.push(p);
    }
    for q in all {
        let qn = q.file_name().unwrap_or_default().to_string_lossy();
        let l = q.with_file_name(format!(".{qn}.hydo-link"));
        let _ = fs::remove_file(&l);
        fs::hard_link(&tmp, &l).map_err(|e| io_fail("cannot link", &l, e))?;
        fs::rename(&l, q).map_err(|e| io_fail("cannot replace", q, e))?;
    }
    fs::remove_file(&tmp).map_err(|e| io_fail("cannot remove", &tmp, e))
}

pub fn chmod(p: &Path, mode: u32) -> Result<(), Fail> {
    fs::set_permissions(p, fs::Permissions::from_mode(mode))
        .map_err(|e| io_fail("cannot chmod", p, e))
}

/// `shutil.copyfile(src, dst)` (src followed) then `copymode`.
fn copy_content_and_mode(src: &Path, dst: &Path) -> Result<(), Fail> {
    let meta = fs::metadata(src).map_err(|e| io_fail("cannot read", src, e))?;
    {
        let mut fi = fs::File::open(src).map_err(|e| io_fail("cannot read", src, e))?;
        let mut fo = fs::File::create(dst).map_err(|e| io_fail("cannot write", dst, e))?;
        io::copy(&mut fi, &mut fo).map_err(|e| io_fail("cannot copy to", dst, e))?;
    }
    chmod(dst, meta.mode() & 0o7777)
}

/// `shutil.copy(src, dst)`: content and mode bits (into dst/basename(src) when dst is a directory).
pub fn copy_file(src: &Path, dst: &Path) -> Result<(), Fail> {
    let dst = if dst.is_dir() {
        dst.join(src.file_name().unwrap_or_default())
    } else {
        dst.to_path_buf()
    };
    copy_content_and_mode(src, &dst)
}

fn set_times_nofollow(p: &Path, at: (i64, i64), mt: (i64, i64)) -> Result<(), Fail> {
    let c =
        CString::new(p.as_os_str().as_bytes()).map_err(|_| Fail::Crash("NUL in a path".into()))?;
    let ts = [
        libc::timespec {
            tv_sec: at.0 as _,
            tv_nsec: at.1 as _,
        },
        libc::timespec {
            tv_sec: mt.0 as _,
            tv_nsec: mt.1 as _,
        },
    ];
    let r = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            c.as_ptr(),
            ts.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if r != 0 {
        return Err(io_fail(
            "cannot set the times of",
            p,
            io::Error::last_os_error(),
        ));
    }
    Ok(())
}

/// `shutil.copystat(src, dst, follow_symlinks=...)`: mode (not of a symlink on Linux) and times.
fn copystat(src: &Path, dst: &Path, follow: bool) -> Result<(), Fail> {
    let m = if follow {
        fs::metadata(src)
    } else {
        fs::symlink_metadata(src)
    }
    .map_err(|e| io_fail("cannot stat", src, e))?;
    let link = m.file_type().is_symlink();
    if !link {
        chmod(dst, m.mode() & 0o7777)?;
    } else {
        #[cfg(target_os = "macos")]
        {
            let c = CString::new(dst.as_os_str().as_bytes())
                .map_err(|_| Fail::Crash("NUL in a path".into()))?;
            unsafe { libc::lchmod(c.as_ptr(), (m.mode() & 0o7777) as libc::mode_t) };
        }
    }
    set_times_nofollow(
        dst,
        (m.atime(), m.atime_nsec()),
        (m.mtime(), m.mtime_nsec()),
    )
}

/// `shutil.copy2(src, dst, follow_symlinks=False)`.
pub fn copy2_nofollow(src: &Path, dst: &Path) -> Result<(), Fail> {
    if is_link(src) {
        let t = fs::read_link(src).map_err(|e| io_fail("cannot read link", src, e))?;
        std::os::unix::fs::symlink(&t, dst).map_err(|e| io_fail("cannot create link", dst, e))?;
        return copystat(src, dst, false);
    }
    copy_content_and_mode(src, dst)?;
    copystat(src, dst, true)
}

/// `shutil.copytree(src, dst, symlinks=True, dirs_exist_ok=...)`.
pub fn copytree(src: &Path, dst: &Path) -> Result<(), Fail> {
    makedirs(dst)?;
    let mut ents: Vec<_> = fs::read_dir(src)
        .map_err(|e| io_fail("cannot list", src, e))?
        .filter_map(Result::ok)
        .collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let s = e.path();
        let d = dst.join(e.file_name());
        let ft = e
            .file_type()
            .map_err(|err| io_fail("cannot stat", &s, err))?;
        if ft.is_symlink() {
            let t = fs::read_link(&s).map_err(|err| io_fail("cannot read link", &s, err))?;
            std::os::unix::fs::symlink(&t, &d)
                .map_err(|err| io_fail("cannot create link", &d, err))?;
            copystat(&s, &d, false)?;
        } else if ft.is_dir() {
            copytree(&s, &d)?;
        } else {
            copy2_nofollow(&s, &d)?;
        }
    }
    copystat(src, dst, true)
}

/// Milestone 505 (tentative number): a folder of a `root.files` source that is hydo's own: the
/// build's staging tree `.hydo`, the runs' `hydo-out`, and the image files of `hydo/images`. A
/// bind of the repository's top (Shiori's `./:/src/shiori`) copied the staging tree into itself
/// until the path was too long, and would carry the image files into the root.
fn hydos_own(dir: &Path) -> bool {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let parent = dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");
    name == ".hydo" || name == "hydo-out" || (name == "images" && parent == "hydo")
}

/// [`copytree`] without hydo's own folders ([`hydos_own`]) and without a folder that holds
/// `dst` itself.
fn copytree_project(src: &Path, dst: &Path, top: &Path) -> Result<(), Fail> {
    makedirs(dst)?;
    let mut ents: Vec<_> = fs::read_dir(src)
        .map_err(|e| io_fail("cannot list", src, e))?
        .filter_map(Result::ok)
        .collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let s = e.path();
        let d = dst.join(e.file_name());
        let ft = e
            .file_type()
            .map_err(|err| io_fail("cannot stat", &s, err))?;
        if ft.is_symlink() {
            let t = fs::read_link(&s).map_err(|err| io_fail("cannot read link", &s, err))?;
            std::os::unix::fs::symlink(&t, &d)
                .map_err(|err| io_fail("cannot create link", &d, err))?;
            copystat(&s, &d, false)?;
        } else if ft.is_dir() {
            let holds_dst = fs::canonicalize(&s).is_ok_and(|c| top.starts_with(&c));
            if hydos_own(&s) || holds_dst {
                continue;
            }
            copytree_project(&s, &d, top)?;
        } else {
            copy2_nofollow(&s, &d)?;
        }
    }
    copystat(src, dst, true)
}

/// hydo-build's `copy_into(src, dst)`.
pub fn copy_into(src: &Path, dst: &Path) -> Result<(), Fail> {
    if src.is_dir() && !is_link(src) {
        makedirs(dst)?;
        let top = fs::canonicalize(dst).unwrap_or_else(|_| dst.to_path_buf());
        return copytree_project(src, dst, &top);
    }
    if let Some(p) = dst.parent() {
        makedirs(p)?;
    }
    if lexists(dst) {
        if !is_link(dst) {
            chmod(dst, 0o755)?;
        }
        fs::remove_file(dst).map_err(|e| io_fail("cannot remove", dst, e))?;
    }
    copy2_nofollow(src, dst)
}

/// `chmod -R u+w p; shutil.rmtree(p)` (or unlink a file or link).
pub fn force_remove(p: &Path) -> Result<(), Fail> {
    let _ = std::process::Command::new("chmod")
        .arg("-R")
        .arg("u+w")
        .arg(p)
        .status();
    if p.is_dir() && !is_link(p) {
        fs::remove_dir_all(p).map_err(|e| io_fail("cannot remove", p, e))
    } else {
        fs::remove_file(p).map_err(|e| io_fail("cannot remove", p, e))
    }
}

/// Milestone 456 (tentative number): [`force_remove`] in a thread while the build goes on. The
/// path is renamed at once to a hidden name in the folder `aside` (`.<name>.removing-<pid>-<n>`),
/// which no step reads, so it is gone for every later step; [`finish_removals`] waits for the threads before the build ends.
/// Removing the last build's root tree (64,000 files of the Chatwoot example) took 34 to 57 s of
/// its builds on the bare-metal machine's rotating disks, before anything else of the build. When
/// the rename fails, the path is removed here, as before.
pub fn remove_later(p: &Path, aside: &Path) -> Result<(), Fail> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let name = basename_str(p);
    let trash = aside.join(format!(
        ".{name}.removing-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    if fs::rename(p, &trash).is_err() {
        return force_remove(p);
    }
    let h = std::thread::spawn(move || {
        let _ = force_remove(&trash);
    });
    removals().lock().unwrap_or_else(|e| e.into_inner()).push(h);
    Ok(())
}

fn removals() -> &'static std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> {
    static R: std::sync::OnceLock<std::sync::Mutex<Vec<std::thread::JoinHandle<()>>>> =
        std::sync::OnceLock::new();
    R.get_or_init(Default::default)
}

/// The names that [`remove_later`] of another process left in `aside` when it ended before its
/// threads did (a killed build), removed in threads as [`remove_later`] removes.
pub fn remove_leftovers(aside: &Path) {
    let Ok(rd) = fs::read_dir(aside) else { return };
    let mine = format!(".removing-{}-", std::process::id());
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with('.') && n.contains(".removing-") && !n.contains(&mine) {
            let p = e.path();
            let h = std::thread::spawn(move || {
                let _ = force_remove(&p);
            });
            removals().lock().unwrap_or_else(|e| e.into_inner()).push(h);
        }
    }
}

/// Wait for every [`remove_later`] of this process.
pub fn finish_removals() {
    let hs: Vec<_> = std::mem::take(&mut *removals().lock().unwrap_or_else(|e| e.into_inner()));
    for h in hs {
        let _ = h.join();
    }
}

/// One step of `os.walk(top)` (top-down, links to directories listed with the directories but
/// not entered): (dir, dirs, files), every list in the order `sort_names` gives.
pub struct WalkEntry {
    pub dir: PathBuf,
    pub dirs: Vec<std::ffi::OsString>,
    pub files: Vec<std::ffi::OsString>,
}

/// `os.walk(top)` with `dirs.sort()` applied at each step (so the traversal is sorted); `files`
/// are sorted too (callers that care sort them anyway).
pub fn walk(top: &Path) -> Result<Vec<WalkEntry>, Fail> {
    let mut out = Vec::new();
    walk_into(top, &mut out)?;
    Ok(out)
}

fn walk_into(d: &Path, out: &mut Vec<WalkEntry>) -> Result<(), Fail> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let rd = match fs::read_dir(d) {
        Ok(r) => r,
        Err(_) => return Ok(()), // os.walk ignores directories it cannot list
    };
    for e in rd.filter_map(Result::ok) {
        let p = e.path();
        // os.scandir's is_dir() follows a symlink
        if p.is_dir() {
            dirs.push(e.file_name());
        } else {
            files.push(e.file_name());
        }
    }
    dirs.sort();
    files.sort();
    let sub: Vec<PathBuf> = dirs
        .iter()
        .map(|n| d.join(n))
        .filter(|p| !is_link(p))
        .collect();
    out.push(WalkEntry {
        dir: d.to_path_buf(),
        dirs,
        files,
    });
    for p in sub {
        walk_into(&p, out)?;
    }
    Ok(())
}

pub const FIXED_MTIME: i64 = 1600000000;

/// hydo-build's `fix_mtimes(root)`: every entry's (and the root's) atime and mtime to FIXED_MTIME,
/// links themselves (not their targets).
pub fn fix_mtimes(root: &Path) -> Result<(), Fail> {
    for w in walk(root)? {
        for n in w.dirs.iter().chain(w.files.iter()) {
            set_times_nofollow(&w.dir.join(n), (FIXED_MTIME, 0), (FIXED_MTIME, 0))?;
        }
    }
    set_times_nofollow(root, (FIXED_MTIME, 0), (FIXED_MTIME, 0))
}

/// `hashlib.sha256` of a file, hex.
pub fn sha(p: &Path) -> Result<String, Fail> {
    let mut f = fs::File::open(p).map_err(|e| io_fail("cannot read", p, e))?;
    let mut h = crate::sha::Sha::new();
    io::copy(&mut f, &mut h).map_err(|e| io_fail("cannot read", p, e))?;
    Ok(h.hex())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn basename_str(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 456 (tentative number): a tree removed later is gone from its place at once, and
    /// gone from the folder aside after [`finish_removals`]; so is a leftover of a killed build.
    #[test]
    fn a_tree_removed_later_is_gone_at_once() {
        let d = std::env::temp_dir().join(format!("hydo-remove-later-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let root = d.join("x-root");
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("a/b/f"), "x").unwrap();
        // a folder its owner cannot write, as image trees have
        fs::set_permissions(root.join("a/b"), fs::Permissions::from_mode(0o555)).unwrap();
        let old = d.join(".y-root.removing-1-0");
        fs::create_dir_all(old.join("c")).unwrap();
        remove_later(&root, &d).unwrap();
        assert!(!root.exists());
        remove_leftovers(&d);
        finish_removals();
        let left: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    /// Milestone 505 (tentative number): a bind of the repository's top, with the build's tree
    /// inside it, copies the project without hydo's own folders and without itself.
    #[test]
    fn a_copy_of_the_repository_leaves_out_hydos_own_folders() {
        let d = std::env::temp_dir().join(format!("hydo-copy-own-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for f in [
            "src/main.go",
            "hydo/hydo.yaml",
            "hydo/images/a.tar",
            "hydo-out/x/r.json",
        ] {
            let p = d.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let dst = d.join(".hydo/root/etc/hydo/compose/bind/0-app");
        copy_into(&d, &dst).unwrap();
        assert!(dst.join("src/main.go").is_file());
        assert!(dst.join("hydo/hydo.yaml").is_file());
        assert!(!dst.join("hydo/images").exists());
        assert!(!dst.join("hydo-out").exists());
        assert!(!dst.join(".hydo").exists());
        let _ = fs::remove_dir_all(&d);
    }
}
