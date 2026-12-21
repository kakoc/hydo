//! The arm64 initramfs: a newc cpio archive of the staged root, entries sorted by path, owners
//! 0:0 (or an image service's owners and modes), one fixed mtime, gzip-compressed exactly as
//! Python's `gzip.GzipFile(filename="", mtime=0, compresslevel=9)` writes it (zlib's deflate at
//! level 9, the header with XFL=2 and OS=255). Port of hydo_build_arm64.py's `_cpio`.
//!
//! Hard links (Milestone 338, from the fingerprint epoch 5,
//! [`hydo_image::EpochDefaults::cpio_hard_links`]): the paths of the tree that are one file get
//! one inode number and their count of links, and the first of them in path order carries the
//! bytes. The kernel's unpacker (`init/initramfs.c`, `maybe_link`) and busybox's `cpio -i` (which
//! unpacks the root of `guest.root: disk`) make the later paths links to the first. Before, each
//! path was a file of its own: the busybox image's 400 applets were 400 copies of busybox in the
//! guest's RAM.

use crate::fsx::{self, io_fail};
use crate::Fail;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// An image service's file: (S_IFMT kind, permission bits, uid, gid).
pub type Meta = HashMap<String, (u32, u32, u32, u32)>;

pub const S_IFMT: u32 = 0o170000;
pub const S_IFLNK: u32 = 0o120000;
pub const S_IFREG: u32 = 0o100000;
pub const S_IFDIR: u32 = 0o040000;
pub const S_IFCHR: u32 = 0o020000;
pub const S_IFIFO: u32 = 0o010000;

struct Writer<W: Write> {
    buf: W,
    ino: u32,
    mtime: u64,
    /// the first write error (the archive is then incomplete)
    err: Option<std::io::Error>,
}

impl<W: Write> Writer<W> {
    fn put(&mut self, b: &[u8]) {
        if self.err.is_none() {
            if let Err(e) = self.buf.write_all(b) {
                self.err = Some(e);
            }
        }
    }

    fn ent(
        &mut self,
        name: &[u8],
        mode: u32,
        data: &[u8],
        nlink: u32,
        rdev: (u32, u32),
        meta: Option<&Meta>,
    ) {
        let ino = self.ino;
        self.ino += 1;
        self.ent_ino(ino, name, mode, data, nlink, rdev, meta);
    }

    /// An entry with the inode number `ino`; a later link of a file reuses the first's.
    #[allow(clippy::too_many_arguments)]
    fn ent_ino(
        &mut self,
        ino: u32,
        name: &[u8],
        mut mode: u32,
        data: &[u8],
        nlink: u32,
        rdev: (u32, u32),
        meta: Option<&Meta>,
    ) {
        let mut nb = name.to_vec();
        nb.push(0);
        let (mut uid, mut gid) = (0u32, 0u32);
        if let Some(m) = meta.and_then(|m| std::str::from_utf8(name).ok().and_then(|n| m.get(n))) {
            let (kind, perm, u, g) = *m;
            mode = (mode & S_IFMT) | if kind != S_IFLNK { perm } else { 0o777 };
            uid = u;
            gid = g;
        }
        let fields = [
            ino,
            mode,
            uid,
            gid,
            nlink,
            self.mtime as u32,
            data.len() as u32,
            0,
            0,
            rdev.0,
            rdev.1,
            nb.len() as u32,
            0,
        ];
        let mut hdr = String::from("070701");
        for v in fields {
            hdr.push_str(&format!("{v:08x}"));
        }
        self.put(hdr.as_bytes());
        self.put(&nb);
        let pad = (4 - (110 + nb.len()) % 4) % 4;
        self.put(&[0u8; 4][..pad]);
        self.put(data);
        let pad = (4 - data.len() % 4) % 4;
        self.put(&[0u8; 4][..pad]);
    }
}

/// The relative paths `_cpio` archives: every directory, file and link under root (links to
/// directories as links, not entered), sorted.
fn paths_of(root: &Path) -> Result<Vec<Vec<u8>>, Fail> {
    let mut paths: Vec<Vec<u8>> = Vec::new();
    for w in fsx::walk(root)? {
        let rel = w.dir.strip_prefix(root).unwrap_or(Path::new(""));
        let relb = rel.as_os_str().as_bytes();
        let join = |n: &std::ffi::OsString| -> Vec<u8> {
            if relb.is_empty() {
                n.as_bytes().to_vec()
            } else {
                let mut v = relb.to_vec();
                v.push(b'/');
                v.extend_from_slice(n.as_bytes());
                v
            }
        };
        if !relb.is_empty() {
            paths.push(relb.to_vec());
        }
        for d in &w.dirs {
            if fsx::is_link(&w.dir.join(d)) {
                paths.push(join(d));
            }
        }
        for f in &w.files {
            paths.push(join(f));
        }
    }
    paths.sort();
    Ok(paths)
}

/// `_cpio(root, out_gz, mtime, meta)`. `links`: keep the tree's hard links as links (from the
/// fingerprint epoch 5, [`hydo_image::EpochDefaults::cpio_hard_links`]); false writes each path
/// as a file of its own, as before.
pub fn write_cpio_gz(
    root: &Path,
    out_gz: &Path,
    mtime: u64,
    meta: Option<&Meta>,
    any_zlib: bool,
    links: bool,
) -> Result<(), Fail> {
    write_cpio_gz_as(root, out_gz, mtime, meta, any_zlib, links, Gzip::Python)
}

/// How an arm64 newc archive is compressed. The image's fingerprint epoch decides
/// ([`hydo_image::EpochDefaults::cpio_parallel_gzip`], [`Gzip::of_epoch`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gzip {
    /// zlib's deflate at level 9 on one thread: the bytes of Python's `gzip.GzipFile(...,
    /// compresslevel=9)`, to the fingerprint epoch 8. Since Milestone 473 (tentative number) the
    /// archive goes to the compressing thread in pieces while it is made; the bytes stay the
    /// same.
    Python,
    /// One gzip member whose deflate stream is made on every thread (Milestone 473, tentative
    /// number; from the fingerprint epoch 9): the archive in pieces of [`PIECE`] bytes, each
    /// compressed at level [`PARALLEL_LEVEL`] on its own and ended with a sync flush, so that
    /// the pieces' streams join into one stream. The bytes depend on the archive, the piece size
    /// and the level, not on the count of threads. The guest kernel's gunzip (the only
    /// decompressor of the arm64 kernels, `CONFIG_RD_GZIP`) reads it as any gzip file.
    Parallel,
}

impl Gzip {
    /// The compression of an arm64 image built at `epoch`.
    pub fn of_epoch(epoch: u64) -> Gzip {
        if hydo_image::defaults(epoch, "arm64").cpio_parallel_gzip {
            Gzip::Parallel
        } else {
            Gzip::Python
        }
    }
}

/// The size of the pieces that [`Gzip::Parallel`] compresses on their own, and of the pieces
/// that go to the compressing thread of [`Gzip::Python`].
pub const PIECE: usize = 1 << 20;

/// The deflate level of [`Gzip::Parallel`].
pub const PARALLEL_LEVEL: u32 = 6;

/// [`write_cpio_gz`] with the compression `gz`.
#[allow(clippy::too_many_arguments)]
pub fn write_cpio_gz_as(
    root: &Path,
    out_gz: &Path,
    mtime: u64,
    meta: Option<&Meta>,
    any_zlib: bool,
    links: bool,
    gz: Gzip,
) -> Result<(), Fail> {
    need_zlib(any_zlib)?;
    let bytes = compress_made(gz, available_threads(gz), |sink| {
        let mut w = Writer {
            buf: sink,
            ino: 1,
            mtime,
            err: None,
        };
        archive(root, &mut w, meta, links)?;
        match w.err.take() {
            Some(e) => Err(Fail::Crash(format!("deflate: {e}"))),
            None => Ok(w.buf),
        }
    })?;
    fsx::write_bytes(out_gz, &bytes)
}

fn need_zlib(need: bool) -> Result<(), Fail> {
    if need && !crate::HAVE_ZLIB {
        return Err(Fail::Exit(
            "hydo-build: this build of hydo-build has no zlib (a static musl build), so it cannot \
             write an arm64 initramfs with the recorded bytes; build arm64 images with the Mac \
             release or a hydo-build built for the host"
                .into(),
        ));
    }
    Ok(())
}

/// The compressing threads of `gz`: one for [`Gzip::Python`], every core for the other.
fn available_threads(gz: Gzip) -> usize {
    match gz {
        Gzip::Python => 1,
        Gzip::Parallel => std::thread::available_parallelism().map_or(1, |n| n.get()),
    }
}

/// What `make` writes, compressed as `gz` on `threads` threads into the bytes of a gzip file
/// while `make` runs: `make` writes into [`Pieces`], which hands each [`PIECE`] on.
fn compress_made(
    gz: Gzip,
    threads: usize,
    make: impl FnOnce(Pieces) -> Result<Pieces, Fail>,
) -> Result<Vec<u8>, Fail> {
    let threads = if gz == Gzip::Python {
        1
    } else {
        threads.max(1)
    };
    let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, Vec<u8>)>(2 * threads);
    let rx = std::sync::Mutex::new(rx);
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| -> Result<Vec<(usize, Vec<u8>)>, String> {
                    let mut done = Vec::new();
                    let mut err = None;
                    // Python: the one zlib stream of every piece, in order (one thread)
                    let mut one = (gz == Gzip::Python).then(|| {
                        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(9))
                    });
                    loop {
                        let next = match rx.lock() {
                            Ok(r) => r.recv(),
                            Err(e) => return Err(e.to_string()),
                        };
                        let Ok((i, piece)) = next else { break };
                        // after an error, the pieces are taken and dropped, so the writer
                        // never waits for a thread that stopped
                        if err.is_some() {
                            continue;
                        }
                        let r = match one.as_mut() {
                            Some(e) => e.write_all(&piece).map_err(|e| e.to_string()),
                            None => deflate_piece(&piece).map(|b| done.push((i, b))),
                        };
                        err = r.err();
                    }
                    if let Some(e) = err {
                        return Err(e);
                    }
                    if let Some(e) = one {
                        done.push((0, e.finish().map_err(|e| e.to_string())?));
                    }
                    Ok(done)
                })
            })
            .collect();
        let sink = Pieces {
            buf: Vec::with_capacity(PIECE),
            next: 0,
            tx: Some(tx),
            crc: flate2::Crc::new(),
        };
        let made = make(sink).and_then(|mut p| {
            p.send().map_err(|e| Fail::Crash(format!("deflate: {e}")))?;
            Ok((p.crc.sum(), p.crc.amount()))
        });
        let mut parts = Vec::new();
        for w in workers {
            match w.join() {
                Ok(Ok(d)) => parts.extend(d),
                Ok(Err(e)) => return Err(Fail::Crash(format!("deflate: {e}"))),
                Err(_) => return Err(Fail::Crash("deflate: a compressing thread panicked".into())),
            }
        }
        let (crc, len) = made?;
        parts.sort_by_key(|(i, _)| *i);
        // the header of Python's gzip module: XFL 2 (the best compression), OS 255 (unknown);
        // XFL 0 for the parallel stream's level
        let xfl = if gz == Gzip::Python { 2 } else { 0 };
        let size: usize = parts.iter().map(|(_, b)| b.len()).sum();
        let mut out = Vec::with_capacity(size + 20);
        out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, xfl, 255]);
        for (_, b) in &parts {
            out.extend_from_slice(b);
        }
        if gz == Gzip::Parallel {
            // the last block: empty, fixed codes, BFINAL set
            out.extend_from_slice(&[3, 0]);
        }
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        Ok(out)
    })
}

/// One piece of [`Gzip::Parallel`]: a raw deflate stream at [`PARALLEL_LEVEL`] that ends with a
/// sync flush (an empty stored block), so that the next piece's stream can follow it.
fn deflate_piece(piece: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = flate2::Compress::new(flate2::Compression::new(PARALLEL_LEVEL), false);
    let mut out = Vec::with_capacity(piece.len() / 2 + 4096);
    loop {
        let at = c.total_in() as usize;
        c.compress_vec(&piece[at..], &mut out, flate2::FlushCompress::Sync)
            .map_err(|e| e.to_string())?;
        // done when every byte is in and the flush left room in the output
        if c.total_in() as usize == piece.len() && out.len() < out.capacity() {
            return Ok(out);
        }
        out.reserve(out.capacity().max(1 << 16));
    }
}

/// The writer of [`compress_made`]: the bytes in numbered pieces of [`PIECE`] to the
/// compressing threads, and their CRC-32.
struct Pieces {
    buf: Vec<u8>,
    next: usize,
    tx: Option<std::sync::mpsc::SyncSender<(usize, Vec<u8>)>>,
    crc: flate2::Crc,
}

impl Pieces {
    /// The bytes so far as the next piece; the last piece may be shorter.
    fn send(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let piece = std::mem::replace(&mut self.buf, Vec::with_capacity(PIECE));
        self.crc.update(&piece);
        let tx = self
            .tx
            .as_ref()
            .ok_or_else(|| std::io::Error::other("no compressing thread"))?;
        tx.send((self.next, piece))
            .map_err(|_| std::io::Error::other("the compressing threads stopped"))?;
        self.next += 1;
        Ok(())
    }
}

impl Write for Pieces {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let mut rest = b;
        while !rest.is_empty() {
            let k = (PIECE - self.buf.len()).min(rest.len());
            self.buf.extend_from_slice(&rest[..k]);
            rest = &rest[k..];
            if self.buf.len() == PIECE {
                self.send()?;
            }
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The same newc archive as [`write_cpio_gz`], not compressed and written to `out` as it is
/// made: the root of an image whose root file system is on its disk (`guest.root: disk`,
/// Milestone 284), which the Mac's mkfs helper VM unpacks into the new file system.
pub fn write_cpio_file(
    root: &Path,
    out: &Path,
    mtime: u64,
    meta: Option<&Meta>,
    links: bool,
) -> Result<u64, Fail> {
    let f = fs::File::create(out).map_err(|e| io_fail("cannot write", out, e))?;
    let mut w = Writer {
        buf: CountingWriter {
            inner: std::io::BufWriter::with_capacity(1 << 20, f),
            n: 0,
        },
        ino: 1,
        mtime,
        err: None,
    };
    archive(root, &mut w, meta, links)?;
    if let Some(e) = w.err.take() {
        return Err(io_fail("cannot write", out, e));
    }
    w.buf
        .inner
        .flush()
        .map_err(|e| io_fail("cannot write", out, e))?;
    Ok(w.buf.n)
}

struct CountingWriter<W: Write> {
    inner: W,
    n: u64,
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let k = self.inner.write(b)?;
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Does an image service's meta say that this path is a FIFO?
fn is_fifo(meta: Option<&Meta>, p: &[u8]) -> bool {
    meta.zip(std::str::from_utf8(p).ok())
        .and_then(|(m, n)| m.get(n))
        .is_some_and(|e| e.0 == S_IFIFO)
}

/// How many paths of the tree each file with more than one link has, by device and inode: the
/// count its entries carry. A link that leads out of the tree (a file of the host's store linked
/// into it) does not count.
fn link_counts(root: &Path, paths: &[Vec<u8>]) -> Result<HashMap<(u64, u64), u32>, Fail> {
    let mut n: HashMap<(u64, u64), u32> = HashMap::new();
    for p in paths {
        let full = root.join(std::ffi::OsStr::from_bytes(p));
        let st = fs::symlink_metadata(&full).map_err(|e| io_fail("cannot stat", &full, e))?;
        if st.file_type().is_file() && st.nlink() > 1 {
            *n.entry((st.dev(), st.ino())).or_default() += 1;
        }
    }
    n.retain(|_, c| *c > 1);
    Ok(n)
}

/// Every entry of `root`, sorted, then `dev/console` when the tree has none, then the trailer.
/// `links`: a file of several paths is one inode with its count of links, and only its first
/// path carries the bytes ([`write_cpio_gz`]).
fn archive<W: Write>(
    root: &Path,
    w: &mut Writer<W>,
    meta: Option<&Meta>,
    links: bool,
) -> Result<(), Fail> {
    let mut have_console = false;
    let paths = paths_of(root)?;
    let counts = if links {
        link_counts(root, &paths)?
    } else {
        HashMap::new()
    };
    // the inode number that each linked file's first entry got
    let mut first: HashMap<(u64, u64), u32> = HashMap::new();
    for p in paths {
        let full = root.join(std::ffi::OsStr::from_bytes(&p));
        if std::str::from_utf8(&p).is_err() {
            return Err(Fail::Exit(format!(
                "hydo-build: {}: a file name that is not UTF-8 cannot go into the initramfs",
                full.display()
            )));
        }
        let st = fs::symlink_metadata(&full).map_err(|e| io_fail("cannot stat", &full, e))?;
        if p == b"dev/console" {
            have_console = true;
        }
        let ft = st.file_type();
        if ft.is_symlink() {
            let t = fs::read_link(&full).map_err(|e| io_fail("cannot read link", &full, e))?;
            w.ent(
                &p,
                S_IFLNK | 0o777,
                t.as_os_str().as_bytes(),
                1,
                (0, 0),
                meta,
            );
        } else if ft.is_dir() {
            w.ent(&p, S_IFDIR | (st.mode() & 0o7777), &[], 2, (0, 0), meta);
        } else if is_fifo(meta, &p) {
            // an image service's FIFO (Milestone 316): an empty file in the staged tree
            w.ent(&p, S_IFIFO | (st.mode() & 0o7777), &[], 1, (0, 0), meta);
        } else if let Some(&n) = counts.get(&(st.dev(), st.ino())) {
            let mode = S_IFREG | (st.mode() & 0o7777);
            match first.get(&(st.dev(), st.ino())) {
                Some(&ino) => w.ent_ino(ino, &p, mode, &[], n, (0, 0), meta),
                None => {
                    let data = fs::read(&full).map_err(|e| io_fail("cannot read", &full, e))?;
                    first.insert((st.dev(), st.ino()), w.ino);
                    w.ent(&p, mode, &data, n, (0, 0), meta);
                }
            }
        } else {
            let data = fs::read(&full).map_err(|e| io_fail("cannot read", &full, e))?;
            w.ent(&p, S_IFREG | (st.mode() & 0o7777), &data, 1, (0, 0), meta);
        }
    }
    if !have_console {
        w.ent(b"dev/console", S_IFCHR | 0o600, &[], 1, (5, 1), meta);
    }
    w.ent(b"TRAILER!!!", 0, &[], 1, (0, 0), meta);
    Ok(())
}

/// Python's `gzip.GzipFile(filename="", mode="wb", mtime=0, compresslevel=9).write(data)`.
/// `need_zlib`: the bytes must be zlib's (an image); false for a scratch archive whose bytes do
/// not matter (the Mac's mkfs helper VM).
pub fn gzip_python(data: &[u8], need: bool) -> Result<Vec<u8>, Fail> {
    need_zlib(need)?;
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 255];
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(9));
    enc.write_all(data)
        .map_err(|e| Fail::Crash(format!("deflate: {e}")))?;
    let body = enc
        .finish()
        .map_err(|e| Fail::Crash(format!("deflate: {e}")))?;
    out.extend_from_slice(&body);
    let mut crc = flate2::Crc::new();
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn the_plain_archive_has_the_bytes_of_the_compressed_one() {
        let d = crate::tempdir("hydo-cpio-test-").unwrap();
        let r = d.join("root");
        fs::create_dir_all(r.join("etc/hydo")).unwrap();
        fs::write(r.join("etc/hydo/control"), "agent 1\n").unwrap();
        fs::write(r.join("init"), "#!/bin/sh\n").unwrap();
        std::os::unix::fs::symlink("init", r.join("sbin-init")).unwrap();
        let mut meta = Meta::new();
        meta.insert("init".into(), (S_IFREG, 0o750, 7, 8));
        write_cpio_gz(&r, &d.join("a.cpio.gz"), 1, Some(&meta), false, true).unwrap();
        let n = write_cpio_file(&r, &d.join("a.cpio"), 1, Some(&meta), true).unwrap();
        let mut unz = Vec::new();
        flate2::read::GzDecoder::new(fs::File::open(d.join("a.cpio.gz")).unwrap())
            .read_to_end(&mut unz)
            .unwrap();
        let plain = fs::read(d.join("a.cpio")).unwrap();
        let _ = fs::remove_dir_all(&d);
        assert_eq!(plain.len() as u64, n);
        assert_eq!(plain, unz);
    }

    /// A tree whose archive is a few pieces of [`PIECE`] long: files of bytes that compress, but
    /// not to nothing.
    fn big_tree(d: &Path) -> std::path::PathBuf {
        let r = d.join("root");
        fs::create_dir_all(r.join("data")).unwrap();
        let mut x: u32 = 1;
        for f in 0..5 {
            let b: Vec<u8> = (0..700_000)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    b"hydo builds images "[(x >> 16) as usize % 19] ^ ((x >> 28) as u8 & 1)
                })
                .collect();
            fs::write(r.join(format!("data/f{f}")), b).unwrap();
        }
        r
    }

    /// Milestone 473 (tentative number): the archive goes to zlib in pieces while it is made, and
    /// the file has the bytes of the archive compressed at once (Python's gzip, the bytes of every
    /// recorded arm64 image to the fingerprint epoch 8).
    #[test]
    fn the_archive_in_pieces_has_the_bytes_of_the_whole() {
        let d = crate::tempdir("hydo-cpio-pieces-").unwrap();
        let r = big_tree(&d);
        write_cpio_gz(&r, &d.join("a.cpio.gz"), 1, None, false, true).unwrap();
        write_cpio_file(&r, &d.join("a.cpio"), 1, None, true).unwrap();
        let (gz, plain) = (
            fs::read(d.join("a.cpio.gz")).unwrap(),
            fs::read(d.join("a.cpio")).unwrap(),
        );
        let _ = fs::remove_dir_all(&d);
        assert!(plain.len() > 3 * PIECE, "{}", plain.len());
        assert_eq!(gz, gzip_python(&plain, false).unwrap());
        assert_eq!(Gzip::of_epoch(8), Gzip::Python);
        assert_eq!(Gzip::of_epoch(hydo_image::EPOCH), Gzip::Parallel);
    }

    /// Milestone 473 (tentative number): the parallel gzip of the fingerprint epoch 9 is one gzip
    /// member (the guest kernel's gunzip reads one member of each archive), its bytes do not
    /// depend on the count of threads, and it reads back as the archive.
    #[test]
    fn the_parallel_gzip_is_one_member_whatever_the_threads() {
        assert_eq!(Gzip::of_epoch(9), Gzip::Parallel);
        let d = crate::tempdir("hydo-cpio-parallel-").unwrap();
        let r = big_tree(&d);
        write_cpio_gz_as(
            &r,
            &d.join("p.cpio.gz"),
            1,
            None,
            false,
            true,
            Gzip::Parallel,
        )
        .unwrap();
        write_cpio_file(&r, &d.join("a.cpio"), 1, None, true).unwrap();
        let (gz, plain) = (
            fs::read(d.join("p.cpio.gz")).unwrap(),
            fs::read(d.join("a.cpio")).unwrap(),
        );
        let _ = fs::remove_dir_all(&d);
        let by = |threads: usize, data: &[u8]| {
            compress_made(Gzip::Parallel, threads, |mut p| {
                p.write_all(data).unwrap();
                Ok(p)
            })
            .unwrap()
        };
        assert_eq!(gz, by(1, &plain));
        assert_eq!(gz, by(7, &plain));
        assert_ne!(gz, gzip_python(&plain, false).unwrap());
        // one member: a reader of the first member alone gets every byte, and nothing follows
        let mut one = flate2::read::GzDecoder::new(&gz[..]);
        let mut back = Vec::new();
        one.read_to_end(&mut back).unwrap();
        assert_eq!(back, plain);
        assert_eq!(&gz[..4], &[0x1f, 0x8b, 8, 0]);
        let n = gz.len();
        assert_eq!(&gz[n - 4..], &(plain.len() as u32).to_le_bytes());
        // an archive shorter than a piece, and nothing at all
        for data in [&plain[..1000], &[][..]] {
            let g = by(3, data);
            let mut back = Vec::new();
            flate2::read::GzDecoder::new(&g[..])
                .read_to_end(&mut back)
                .unwrap();
            assert_eq!(back, data);
        }
    }

    /// Milestone 316: an image service's FIFO is an empty file in the staged tree and a FIFO
    /// entry in the archive, with the layer's mode and owners and no data.
    #[test]
    fn an_image_fifo_is_a_fifo_entry() {
        let d = crate::tempdir("hydo-cpio-fifo-").unwrap();
        let r = d.join("root");
        fs::create_dir_all(r.join("oci/s/run")).unwrap();
        fs::write(r.join("oci/s/run/pipe"), "").unwrap();
        fs::write(r.join("oci/s/run/file"), "").unwrap();
        let mut meta = Meta::new();
        meta.insert("oci/s/run/pipe".into(), (S_IFIFO, 0o666, 999, 999));
        let n = write_cpio_file(&r, &d.join("a.cpio"), 1, Some(&meta), true).unwrap();
        let a = fs::read(d.join("a.cpio")).unwrap();
        let _ = fs::remove_dir_all(&d);
        assert_eq!(a.len() as u64, n);
        // each newc header: magic, then inode, mode, uid, gid, nlink, mtime, size as 8 hex digits
        let entry = |name: &str| -> (u32, u32, u32) {
            let at = a
                .windows(name.len() + 1)
                .position(|w| w == [name.as_bytes(), b"\0"].concat())
                .unwrap()
                - 110;
            let field = |i: usize| {
                u32::from_str_radix(std::str::from_utf8(&a[at + 6 + 8 * i..][..8]).unwrap(), 16)
                    .unwrap()
            };
            (field(1), field(2), field(6))
        };
        assert_eq!(entry("oci/s/run/pipe"), (S_IFIFO | 0o666, 999, 0));
        assert_eq!(entry("oci/s/run/file").0 & S_IFMT, S_IFREG);
    }

    /// The newc header fields of `name`'s entry: inode, mode, nlink and size.
    fn fields(a: &[u8], name: &str) -> (u32, u32, u32, u32) {
        let at = a
            .windows(name.len() + 1)
            .position(|w| w == [name.as_bytes(), b"\0"].concat())
            .unwrap()
            - 110;
        let field = |i: usize| {
            u32::from_str_radix(std::str::from_utf8(&a[at + 6 + 8 * i..][..8]).unwrap(), 16)
                .unwrap()
        };
        (field(0), field(1), field(4), field(6))
    }

    /// Milestone 338: with `links`, the paths of one file are one inode with their count of
    /// links, and only the first in path order carries the bytes; without, each path is a whole
    /// copy, as before epoch 5. A link to a file outside the tree counts only the tree's paths.
    #[test]
    fn hard_links_stay_links() {
        let d = crate::tempdir("hydo-cpio-links-").unwrap();
        let r = d.join("root");
        fs::create_dir_all(r.join("bin")).unwrap();
        fs::write(r.join("bin/busybox"), vec![7u8; 5000]).unwrap();
        for a in ["ls", "sh", "cat"] {
            fs::hard_link(r.join("bin/busybox"), r.join("bin").join(a)).unwrap();
        }
        fs::write(d.join("outside"), "out\n").unwrap();
        fs::hard_link(d.join("outside"), r.join("bin/alone")).unwrap();
        fs::write(r.join("bin/other"), "x\n").unwrap();
        let old = write_cpio_file(&r, &d.join("old.cpio"), 1, None, false).unwrap();
        let new = write_cpio_file(&r, &d.join("new.cpio"), 1, None, true).unwrap();
        let (a, b) = (
            fs::read(d.join("old.cpio")).unwrap(),
            fs::read(d.join("new.cpio")).unwrap(),
        );
        let _ = fs::remove_dir_all(&d);
        assert_eq!((a.len() as u64, b.len() as u64), (old, new));
        // before: four copies of 5000 bytes, each its own inode with one link
        assert!(old > 20000 && new < 7000, "{old} {new}");
        let olds: Vec<_> = ["bin/busybox", "bin/cat", "bin/ls", "bin/sh"]
            .iter()
            .map(|n| fields(&a, n))
            .collect();
        assert!(olds.iter().all(|f| f.2 == 1 && f.3 == 5000));
        // now: bin/busybox is first in path order and has the bytes; cat, ls and sh link to it
        let first = fields(&b, "bin/busybox");
        assert_eq!((first.2, first.3), (4, 5000));
        for n in ["bin/cat", "bin/ls", "bin/sh"] {
            assert_eq!(fields(&b, n), (first.0, first.1, 4, 0));
        }
        assert_eq!(fields(&b, "bin/alone").2, 1);
        assert_eq!(fields(&b, "bin/alone").3, 4);
        // the inode numbers after the links go on without a gap
        assert_eq!(fields(&b, "bin/other").0, first.0 + 1);
        // a tree without links gives the same bytes either way
        let d = crate::tempdir("hydo-cpio-nolinks-").unwrap();
        fs::create_dir_all(d.join("root/etc")).unwrap();
        fs::write(d.join("root/etc/a"), "a\n").unwrap();
        write_cpio_file(&d.join("root"), &d.join("x"), 1, None, false).unwrap();
        write_cpio_file(&d.join("root"), &d.join("y"), 1, None, true).unwrap();
        let same = fs::read(d.join("x")).unwrap() == fs::read(d.join("y")).unwrap();
        let _ = fs::remove_dir_all(&d);
        assert!(same);
    }
}
