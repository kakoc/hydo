//! Milestone 490 (tentative number): the files of an x86_64 image's file systems, read with as few
//! `debugfs` starts as one process needs.
//!
//! [`crate::image::debugfs_cat_at`] read each file with a `debugfs` of its own, and every
//! `debugfs` start calls `fsync` on the whole image (e2fsprogs's `unix_io` does so when it opens a
//! file). A `hydo run` of a 16-service image on the bare-metal machine started `debugfs` 67 times
//! (29 of them for `/etc/hydo/image.json`), 9 s of a 55 s run while other work loaded the machine.
//!
//! Now one process reads each file once, keyed by the image file's identity (as
//! `sha256_file_once` keys its hashes: the same file under any name, unless it was written since):
//!
//! - the directories that hold hydo's own files ([`indexed_dir`]) are read whole: one `debugfs`
//!   lists the directory (`ls -p`) and one more prints every small regular file in it, one `cat`
//!   after another (`-f -`). The answer for a name the directory does not have is "missing" at
//!   once;
//! - any other path, and an entry the batch does not read (a link, a directory, a large file, a
//!   name that `debugfs`'s command line would split), is read alone as before, and its answer is
//!   kept.
//!
//! Each answer is the bytes `debugfs`'s `cat` prints, so the texts are the same as before. The
//! batch's output is split by the sizes that the listing gives, and is used only when each part
//! starts with the command line that `debugfs` echoes before it and the parts fill the output
//! exactly; otherwise every entry of the directory is read alone.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The largest file the batch reads and the cache keeps (a larger one is read alone each time).
pub(crate) const KEEP_MAX: usize = 4 << 20;

/// The most bytes and files one directory's batch reads.
const BATCH_BYTES: usize = 16 << 20;
const BATCH_FILES: usize = 256;

/// The `debugfs` starts of this process (for the tests and the milestone's evidence).
static STARTS: AtomicU64 = AtomicU64::new(0);

/// How many times this process has started `debugfs` to read an image.
pub fn debugfs_starts() -> u64 {
    STARTS.load(Ordering::Relaxed)
}

/// A file's identity: its device, inode, size, and modification and change times in nanoseconds.
fn identity(path: &Path) -> std::io::Result<[i64; 7]> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    Ok([
        m.dev() as i64,
        m.ino() as i64,
        m.size() as i64,
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ])
}

/// The directories read whole: hydo's own files in the root (`etc/hydo`), and the test composer's
/// plan on the client partition (`.plan`, Milestone 409). Every file that hydo reads around a run
/// of an x86_64 image is in one of them, but the image's busybox.
fn indexed_dir(dir: &str, offset: u64) -> bool {
    if offset == crate::image::ROOT_OFFSET {
        dir == "etc/hydo"
    } else {
        dir == ".plan"
    }
}

/// A name `debugfs`'s command line keeps as one word: printable ASCII without quotes, backslashes
/// and spaces, and not `.` or `..`.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\'' | b'\\'))
}

/// The answer for `path` (without the leading slash) in the file system at byte `offset` of the
/// image: `Some(text)` as `debugfs -R "cat /<path>"` prints it, or None when that prints nothing
/// but blanks (the file is missing or empty).
pub(crate) fn cat(image: &Path, path: &str, offset: u64) -> std::io::Result<Option<String>> {
    let Ok(id) = identity(image) else {
        return read_alone(image, path, offset).map(|b| text(&b));
    };
    if let Some((dir, name)) = path.rsplit_once('/') {
        if indexed_dir(dir, offset) && plain(name) {
            if let Ok(listed) = dir_once(image, id, offset, dir) {
                match listed.get(name) {
                    // a name the directory lacks, unless a directory that ignores case might
                    // find it under another spelling (ext4's casefold)
                    None if !listed
                        .keys()
                        .any(|k| !k.is_ascii() || k.eq_ignore_ascii_case(name)) =>
                    {
                        return Ok(None)
                    }
                    Some(Some(body)) => return Ok(text(body)),
                    _ => {}
                }
            }
        }
    }
    path_once(image, id, offset, path)
}

/// The text of a file's bytes as [`crate::image::debugfs_cat_at`] gives it.
fn text(body: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(body).into_owned();
    (!t.trim().is_empty()).then_some(t)
}

type Key = ([i64; 7], u64, String);

/// [`read_alone`] once per image, offset and path; an answer larger than [`KEEP_MAX`] is not
/// kept, and an error (no `debugfs`) is not either.
fn path_once(
    image: &Path,
    id: [i64; 7],
    offset: u64,
    path: &str,
) -> std::io::Result<Option<String>> {
    static KEPT: OnceLock<Mutex<HashMap<Key, Option<String>>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Mutex::default);
    let key = (id, offset, path.to_string());
    if let Some(t) = kept.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(t.clone());
    }
    let body = read_alone(image, path, offset)?;
    let t = text(&body);
    if body.len() <= KEEP_MAX {
        kept.lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, t.clone());
    }
    Ok(t)
}

/// A directory's entries by name: the bytes of each file the batch read, or None for an entry to
/// read alone.
type Listed = HashMap<String, Option<Vec<u8>>>;

/// [`read_dir`] once per image, offset and directory; the first caller reads, the others wait for
/// its answer. An Err (the listing failed or could not be read): read each path alone.
fn dir_once(image: &Path, id: [i64; 7], offset: u64, dir: &str) -> Result<Arc<Listed>, String> {
    type Slot = Arc<OnceLock<Result<Arc<Listed>, String>>>;
    static DONE: OnceLock<Mutex<HashMap<Key, Slot>>> = OnceLock::new();
    let slot = DONE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry((id, offset, dir.to_string()))
        .or_default()
        .clone();
    slot.get_or_init(|| read_dir(image, offset, dir).map(Arc::new))
        .clone()
}

/// `debugfs -R "cat /<path>" <image>?offset=<offset>`'s output (the old way, one start per file).
pub(crate) fn read_alone(image: &Path, path: &str, offset: u64) -> std::io::Result<Vec<u8>> {
    STARTS.fetch_add(1, Ordering::Relaxed);
    let out = Command::new("debugfs")
        .arg("-R")
        .arg(format!("cat /{path}"))
        .arg(device(image, offset))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    // a failed debugfs printed nothing a caller reads (the old way gave "missing" for it)
    Ok(if out.status.success() {
        out.stdout
    } else {
        Vec::new()
    })
}

fn device(image: &Path, offset: u64) -> String {
    format!("{}?offset={}", image.display(), offset)
}

/// One directory read whole: its listing, then one `debugfs` that prints its small regular files.
fn read_dir(image: &Path, offset: u64, dir: &str) -> Result<Listed, String> {
    if !dir.split('/').all(plain) {
        return Err(format!("{dir}: not a plain path"));
    }
    STARTS.fetch_add(1, Ordering::Relaxed);
    let out = Command::new("debugfs")
        .arg("-R")
        .arg(format!("ls -p /{dir}"))
        .arg(device(image, offset))
        .env("DEBUGFS_PAGER", "__none__")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("ls -p /{dir}: {}", out.status));
    }
    let entries = parse_ls(&out.stdout).ok_or_else(|| format!("ls -p /{dir}: unreadable"))?;
    let mut batch: Vec<(String, usize)> = Vec::new();
    let mut bytes = 0usize;
    let mut listed = Listed::new();
    for e in entries {
        if e.name == "." || e.name == ".." {
            continue;
        }
        let small = e.size.is_some_and(|s| s <= KEEP_MAX as u64);
        if e.mode & 0o170000 == 0o100000
            && small
            && plain(&e.name)
            && batch.len() < BATCH_FILES
            && bytes + e.size.unwrap_or(0) as usize <= BATCH_BYTES
        {
            let size = e.size.unwrap_or(0) as usize;
            bytes += size;
            batch.push((e.name.clone(), size));
        }
        listed.insert(e.name, None);
    }
    if batch.is_empty() {
        return Ok(listed);
    }
    let script: String = batch
        .iter()
        .map(|(n, _)| format!("cat /{dir}/{n}\n"))
        .collect();
    STARTS.fetch_add(1, Ordering::Relaxed);
    let mut child = Command::new("debugfs")
        .arg("-f")
        .arg("-")
        .arg(device(image, offset))
        .env("DEBUGFS_PAGER", "__none__")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let writer = std::thread::spawn(move || stdin.write_all(script.as_bytes()));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    // a batch whose output does not split as expected leaves each of its files to read alone
    if let Some(bodies) = split_batch(&out.stdout, dir, &batch) {
        for ((name, _), body) in batch.iter().zip(bodies) {
            listed.insert(name.clone(), Some(body.to_vec()));
        }
    }
    Ok(listed)
}

/// One entry of `debugfs`'s `ls -p`.
#[derive(Debug, PartialEq)]
struct Entry {
    name: String,
    mode: u32,
    /// None for a directory (the listing gives no size for one).
    size: Option<u64>,
}

/// The entries of `ls -p`'s output, one per line: `/<inode>/<mode>/<uid>/<gid>/<name>/<size>/`
/// (a directory: `/<inode>/<mode>/<uid>/<gid>/<name>//`). None if a line does not read so, or if
/// the listing lacks the directory's own `.` (a path that is no directory).
fn parse_ls(out: &[u8]) -> Option<Vec<Entry>> {
    let text = std::str::from_utf8(out).ok()?;
    let mut entries = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let body = line.strip_prefix('/')?.strip_suffix('/')?;
        let mut f = body.splitn(5, '/');
        let (_ino, mode, _uid, _gid, rest) =
            (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
        let mode = u32::from_str_radix(mode, 8).ok()?;
        let (name, size) = rest.rsplit_once('/')?;
        let size = if size.is_empty() {
            None
        } else {
            Some(size.parse().ok()?)
        };
        if name.is_empty() || size.is_none() != (mode & 0o170000 == 0o040000) {
            return None;
        }
        entries.push(Entry {
            name: name.to_string(),
            mode,
            size,
        });
    }
    entries
        .iter()
        .any(|e| e.name == "." && e.mode & 0o170000 == 0o040000)
        .then_some(entries)
}

/// The bodies in the output of `debugfs -f -` for `cat /<dir>/<name>` of each file of `batch`:
/// each one after the command line `debugfs` echoes (`debugfs: cat /<dir>/<name>`), as long as
/// its size. None unless the output is exactly that.
fn split_batch<'a>(out: &'a [u8], dir: &str, batch: &[(String, usize)]) -> Option<Vec<&'a [u8]>> {
    let mut at = 0usize;
    let mut bodies = Vec::with_capacity(batch.len());
    for (name, size) in batch {
        let echo = format!("debugfs: cat /{dir}/{name}\n");
        let rest = out.get(at..)?;
        if !rest.starts_with(echo.as_bytes()) {
            return None;
        }
        at += echo.len();
        bodies.push(out.get(at..at + size)?);
        at += size;
    }
    (at == out.len()).then_some(bodies)
}

#[cfg(test)]
mod tests {
    use super::{parse_ls, plain, split_batch, Entry};

    #[test]
    fn a_listing_reads_as_its_entries() {
        let out = b"/417/040755/0/0/.//\n/414/040755/0/0/..//\n/418/040755/0/0/compose//\n\
/422/100644/0/0/control/8/\n/492/100644/0/0/pre lude.sh/116/\n/493/120777/0/0/l/7/\n\n";
        let e = parse_ls(out).unwrap();
        assert_eq!(e.len(), 6);
        assert_eq!(
            e[3],
            Entry {
                name: "control".into(),
                mode: 0o100644,
                size: Some(8)
            }
        );
        assert_eq!(e[2].size, None);
        assert_eq!(e[4].name, "pre lude.sh");
        assert_eq!(e[5].mode, 0o120777);
        // no listing of a directory: nothing, an error text, a line that does not read
        for bad in [
            &b""[..],
            b"/422/100644/0/0/control/8/\n",
            b"/417/040755/0/0/.//\nls: not a directory\n",
            b"/417/040755/0/0/.//\n/422/100644/0/0/control//\n",
            b"/417/040755/0/0/.//\n/422/040755/0/0/d/9/\n",
            b"/417/040755/0/0/.//\n/422/1x0644/0/0/control/8/\n",
        ] {
            assert_eq!(parse_ls(bad), None, "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn a_batch_splits_by_its_sizes_and_echoes() {
        let batch = vec![
            ("a".to_string(), 3),
            ("e".to_string(), 0),
            ("b".to_string(), 5),
        ];
        let out = b"debugfs: cat /etc/hydo/a\nx\nydebugfs: cat /etc/hydo/e\ndebugfs: cat /etc/hydo/b\n\0\xff\n\n\n";
        let b = split_batch(out, "etc/hydo", &batch).unwrap();
        assert_eq!(b, vec![&b"x\ny"[..], b"", b"\0\xff\n\n\n"]);
        // a body shorter or longer than its size, a missing echo, output left over
        let short = b"debugfs: cat /etc/hydo/a\nx\ndebugfs: cat /etc/hydo/e\ndebugfs: cat /etc/hydo/b\n12345";
        assert_eq!(split_batch(short, "etc/hydo", &batch), None);
        let long = b"debugfs: cat /etc/hydo/a\nx\nyzdebugfs: cat /etc/hydo/e\ndebugfs: cat /etc/hydo/b\n1234";
        assert_eq!(split_batch(long, "etc/hydo", &batch), None);
        assert_eq!(split_batch(b"x\ny", "etc/hydo", &batch[..1]), None);
        let more = b"debugfs: cat /etc/hydo/a\nx\nyz";
        assert_eq!(split_batch(more, "etc/hydo", &batch[..1]), None);
    }

    #[test]
    fn plain_names() {
        for n in [
            "control",
            "image.json",
            "a-b_c+d,e=f@g:h%i~j",
            "compose.json",
        ] {
            assert!(plain(n), "{n}");
        }
        for n in ["", ".", "..", "a b", "a\"b", "a'b", "a\\b", "a\tb", "é"] {
            assert!(!plain(n), "{n}");
        }
    }

    /// A host tool from PATH or the usual sbin directories.
    fn tool(n: &str) -> Option<String> {
        let path = std::env::var("PATH").unwrap_or_default();
        let found = path
            .split(':')
            .chain(["/sbin", "/usr/sbin"])
            .map(|d| format!("{d}/{n}"))
            .find(|p| std::path::Path::new(p).is_file());
        found
    }

    /// Compares the reader of this module with the old one (a `debugfs` for each file) for each
    /// path, twice; the answers must be the same, text for text or error for error.
    fn same_answers(img: &std::path::Path, offset: u64, paths: &[String]) {
        for round in 0..2 {
            for p in paths {
                let old = crate::image::debugfs_cat_read(img, p, offset).map_err(|e| e.to_string());
                let new = crate::image::debugfs_cat_at(img, p, offset).map_err(|e| e.to_string());
                assert_eq!(new, old, "{p} at {offset} (round {round})");
            }
        }
    }

    /// Milestone 490 (tentative number): on a host with e2fsprogs (the bare-metal machine), a
    /// disk with a root file system at 1 MiB and a client one after it gives the same answer
    /// for every path with this module's reader as with a `debugfs` for each file: files of
    /// every kind in `etc/hydo` (empty, blank, binary, a name with a space, a link, a
    /// directory, a file too large to keep, more files than one batch reads), paths outside
    /// it, missing ones, and the client's `.plan`. The directory is read with two `debugfs`
    /// starts, and a file written again is read again. With `HYDO_TEST_IMAGE` naming a built
    /// x86_64 image, every file of its `/etc/hydo` is compared too. Without e2fsprogs (the Mac)
    /// it says so.
    #[test]
    fn the_reader_answers_as_one_debugfs_per_file() {
        use std::fs;
        use std::process::Command;
        let (Some(mke2fs), Some(_)) = (tool("mke2fs"), tool("debugfs")) else {
            eprintln!("SKIPPED: no mke2fs and debugfs on this host");
            return;
        };
        let d = std::env::temp_dir().join(format!("hydo-ext4-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let tree = d.join("root");
        let h = tree.join("etc/hydo");
        fs::create_dir_all(h.join("compose/bind")).unwrap();
        fs::create_dir_all(tree.join("bin")).unwrap();
        fs::write(h.join("control"), "agent 1\n").unwrap();
        fs::write(h.join("image.json"), "{\"epoch\": 8}\n").unwrap();
        fs::write(h.join("empty"), "").unwrap();
        fs::write(h.join("blank"), " \n\t\n").unwrap();
        fs::write(h.join("binary"), [0u8, 0xff, 0xfe, b'a', 0, b'\n']).unwrap();
        fs::write(h.join("no-newline"), "tsc").unwrap();
        fs::write(h.join("with space"), "spaced\n").unwrap();
        fs::write(h.join("Upper"), "upper\n").unwrap();
        fs::write(h.join("big"), "y".repeat(super::KEEP_MAX + 3)).unwrap();
        fs::write(h.join("compose/bind/f"), "bound\n").unwrap();
        std::os::unix::fs::symlink("control", h.join("link")).unwrap();
        std::os::unix::fs::symlink("compose", h.join("dirlink")).unwrap();
        for i in 0..300 {
            fs::write(h.join(format!("m{i:03}")), format!("{i}\n").repeat(i % 7)).unwrap();
        }
        fs::write(tree.join("bin/busybox"), "busybox bytes\n").unwrap();
        let client = d.join("client");
        fs::create_dir_all(client.join(".plan")).unwrap();
        fs::create_dir_all(client.join("workload")).unwrap();
        fs::write(client.join(".plan/compose.json"), "{}\n").unwrap();
        fs::write(client.join("workload/w"), "#!/bin/sh\n").unwrap();
        let mkfs = |src: &std::path::Path, out: &std::path::Path, mib: u64| {
            let st = Command::new(&mke2fs)
                .args(["-q", "-F", "-t", "ext4", "-d"])
                .arg(src)
                .arg(out)
                .arg(format!("{mib}M"))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(st.success());
            fs::read(out).unwrap()
        };
        let disk = d.join("t-disk.img");
        let write_disk = || {
            let mut b = vec![0u8; super::super::image::ROOT_OFFSET as usize];
            b.extend(mkfs(&tree, &d.join("root.fs"), 32));
            assert_eq!(b.len(), 33 << 20);
            b.extend(mkfs(&client, &d.join("client.fs"), 8));
            fs::write(&disk, b).unwrap();
        };
        write_disk();
        let root = super::super::image::ROOT_OFFSET;
        let client_at = 33u64 << 20;
        let mut paths: Vec<String> = [
            "etc/hydo/control",
            "etc/hydo/image.json",
            "etc/hydo/empty",
            "etc/hydo/blank",
            "etc/hydo/binary",
            "etc/hydo/no-newline",
            "etc/hydo/with space",
            "etc/hydo/Upper",
            "etc/hydo/upper",
            "etc/hydo/big",
            "etc/hydo/link",
            "etc/hydo/dirlink/bind/f",
            "etc/hydo/compose",
            "etc/hydo/compose/bind/f",
            "etc/hydo/none",
            "etc/hydo/m000",
            "etc/hydo/m150",
            "etc/hydo/m299",
            "etc/hydo/./control",
            "etc/hydo/",
            "etc/none/x",
            "bin/busybox",
            "bin/none",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let n0 = super::debugfs_starts();
        let first = crate::image::debugfs_cat_at(&disk, "etc/hydo/control", root).unwrap();
        assert_eq!(first, "agent 1\n");
        // the listing and one batch
        assert_eq!(super::debugfs_starts() - n0, 2);
        let n1 = super::debugfs_starts();
        for p in [
            "etc/hydo/image.json",
            "etc/hydo/none",
            "etc/hydo/m010",
            "etc/hydo/empty",
        ] {
            let _ = crate::image::debugfs_cat_at(&disk, p, root);
        }
        assert_eq!(super::debugfs_starts(), n1, "read from the batch");
        same_answers(&disk, root, &paths);
        let plan: Vec<String> = [".plan/compose.json", ".plan/none", "workload/w", "none"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        same_answers(&disk, client_at, &plan);
        // the same name written again is another file
        fs::write(h.join("control"), "agent 2\n").unwrap();
        write_disk();
        assert_eq!(
            crate::image::debugfs_cat_at(&disk, "etc/hydo/control", root).unwrap(),
            "agent 2\n"
        );
        same_answers(&disk, root, &paths);
        if let Ok(img) = std::env::var("HYDO_TEST_IMAGE") {
            let img = std::path::PathBuf::from(img);
            let out = Command::new(tool("debugfs").unwrap())
                .args(["-R", "ls -p /etc/hydo"])
                .arg(format!("{}?offset={root}", img.display()))
                .output()
                .unwrap();
            // an image without /etc/hydo (a shell-init image) lists nothing
            let listed = parse_ls(&out.stdout).unwrap_or_default();
            paths = listed
                .iter()
                .map(|e| format!("etc/hydo/{}", e.name))
                .chain(["etc/hydo/none", "etc/hydo/control", "bin/busybox"].map(String::from))
                .collect();
            eprintln!("{}: {} paths", img.display(), paths.len());
            same_answers(&img, root, &paths);
            if let Some(off) = crate::image::client_offset(&img) {
                let plan: Vec<String> = [".plan/compose.json", ".plan/compose.yaml", ".plan/none"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                eprintln!("{}: its client partition at {off}", img.display());
                same_answers(&img, off, &plan);
            }
        }
        let _ = fs::remove_dir_all(&d);
    }
}
