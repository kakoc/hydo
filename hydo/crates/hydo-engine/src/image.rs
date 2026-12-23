//! Reading files out of a built image without booting it.
//!
//! - an x86_64 image (`*-disk.img`): the root filesystem is ext4 at LBA 2048; it is read with
//!   `debugfs -R "cat <path>" <image>?offset=1048576` (the release bundles debugfs in
//!   `libexec/bin`, first on PATH), as manifest_space.py does;
//! - an arm64 image (`*.cpio.gz`): a gzip'd newc cpio, read directly (hvm_backend.embedded_file).
//!
//! An image with `client.partition: true` (Milestone 409) keeps the `hydo/` folder's files and
//! the test composer's plan apart from its root: on x86_64 in the file system of partition 4,
//! mounted on `/hydo` (the plan in `/hydo/.plan/`); on arm64 in a second archive after the root's
//! in the same `.cpio.gz` file. [`embedded_file`] looks there for a path the root does not have.

use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// hydo-build puts the root filesystem at LBA 2048.
pub const ROOT_OFFSET: u64 = 2048 * 512;

#[derive(Debug)]
pub enum ImageError {
    /// The file is not in the image (or the image could not be read).
    Missing(String),
    /// The image (its path) has no `/etc/hydo/control`: a shell-init image ([`control`]).
    ShellImage(String),
    Io(std::io::Error),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::Missing(m) => f.write_str(m),
            ImageError::ShellImage(p) => write!(
                f,
                "{p}: a shell-init image (no /etc/hydo/control), built before Milestone 136; this \
                 hydo runs agent images only: rebuild it with hydo build"
            ),
            ImageError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ImageError {}

impl From<std::io::Error> for ImageError {
    fn from(e: std::io::Error) -> Self {
        ImageError::Io(e)
    }
}

/// One file of an image's root, by its path without the leading slash (`etc/hydo/hydo.yaml`).
/// A path that the root does not have and that an image with a client partition keeps there
/// ([`client_path`]) is read from the client partition (Milestone 409).
pub fn embedded_file(image: &Path, path: &str) -> Result<String, ImageError> {
    if image.to_string_lossy().ends_with(".cpio.gz") {
        return cpio_file(image, path);
    }
    match debugfs_cat(image, path) {
        Err(ImageError::Missing(m)) => {
            let Some(cp) = client_path(path) else {
                return Err(ImageError::Missing(m));
            };
            let Some(off) = client_offset(image) else {
                return Err(ImageError::Missing(m));
            };
            debugfs_cat_at(image, cp.trim_start_matches("hydo/"), off)
                .map_err(|_| ImageError::Missing(m))
        }
        r => r,
    }
}

/// Where an image with a client partition keeps `path` (an image path without the leading
/// slash), as a path of the guest under `/hydo`: the `hydo/` folder's files are there as they
/// are, and the test composer's plan (`etc/hydo/compose.*`) and the names a power cut carries
/// (`etc/hydo/carry`) are in `hydo/.plan/`. None for every other path, which only the root has.
pub fn client_path(path: &str) -> Option<String> {
    if path.starts_with("hydo/") {
        return Some(path.to_string());
    }
    // Milestone 528 (tentative number): the names of the run's folder that a power cut carries
    if path == hydo_image::CARRY_PATH {
        return Some("hydo/.plan/carry".to_string());
    }
    path.strip_prefix("etc/hydo/compose")
        .map(|rest| format!("hydo/.plan/compose{rest}"))
}

/// The byte offset of the client partition of an x86_64 image (the MBR's fourth entry, type
/// 0x83, Milestone 409), or None for an image without one.
pub fn client_offset(image: &Path) -> Option<u64> {
    let mut f = std::fs::File::open(image).ok()?;
    let mut mbr = [0u8; 512];
    f.read_exact(&mut mbr).ok()?;
    if mbr[0x1FE] != 0x55 || mbr[0x1FF] != 0xAA {
        return None;
    }
    let e = &mbr[0x1EE..0x1FE];
    let lba = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as u64;
    let n = u32::from_le_bytes([e[12], e[13], e[14], e[15]]);
    (e[4] == 0x83 && lba != 0 && n != 0).then_some(lba * 512)
}

/// `debugfs -R "cat /<path>" <image>?offset=...`; an empty answer counts as missing.
pub fn debugfs_cat(image: &Path, path: &str) -> Result<String, ImageError> {
    debugfs_cat_at(image, path, ROOT_OFFSET)
}

/// [`debugfs_cat`] of the file system at byte `offset` of the image. Milestone 490 (tentative
/// number): each file is read once per process, and hydo's own directories with two `debugfs`
/// starts in all ([`crate::ext4_files`]); the text is the same as [`debugfs_cat_read`]'s.
pub fn debugfs_cat_at(image: &Path, path: &str, offset: u64) -> Result<String, ImageError> {
    match crate::ext4_files::cat(image, path, offset).map_err(debugfs_start_error)? {
        Some(text) => Ok(text),
        None => Err(ImageError::Missing(format!(
            "no /{path} in {}",
            image.display()
        ))),
    }
}

/// [`debugfs_cat_at`] with a `debugfs` of its own for the one file, as before Milestone 490.
pub fn debugfs_cat_read(image: &Path, path: &str, offset: u64) -> Result<String, ImageError> {
    let out = Command::new("debugfs")
        .arg("-R")
        .arg(format!("cat /{path}"))
        .arg(format!("{}?offset={}", image.display(), offset))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(debugfs_start_error)?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() || text.trim().is_empty() {
        return Err(ImageError::Missing(format!(
            "no /{path} in {}",
            image.display()
        )));
    }
    Ok(text)
}

/// A `debugfs` that could not be started says which program is missing: the bare
/// "No such file or directory" of a failed start read as if the image were missing
/// (`hydo: hydo: No such file or directory (os error 2)` from `hydo run` with a PATH without
/// /usr/sbin, found by the YugabyteDB onboarding).
fn debugfs_start_error(e: std::io::Error) -> std::io::Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        std::io::Error::new(
            e.kind(),
            "debugfs (e2fsprogs) is not on PATH: hydo reads the files of an image with it (a \
             Linux release has a copy in libexec/bin)",
        )
    } else {
        e
    }
}

#[cfg(test)]
mod debugfs_tests {
    #[test]
    fn a_missing_debugfs_is_named() {
        let e = super::debugfs_start_error(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert!(e
            .to_string()
            .starts_with("debugfs (e2fsprogs) is not on PATH"));
        let other =
            super::debugfs_start_error(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert_eq!(other.kind(), std::io::ErrorKind::PermissionDenied);
    }
}

/// One file from a gzip'd newc cpio (hvm_backend.embedded_file). The file may hold several
/// archives one after the other (the client's archive after the root's, Milestone 409): the
/// first entry of `path` counts, and a path the archives lack is looked for where a client
/// archive keeps it ([`client_path`]).
pub fn cpio_file(image: &Path, path: &str) -> Result<String, ImageError> {
    if !indexed(path) {
        return cpio_file_read(image, path);
    }
    let idx = cpio_index_once(image)?;
    let alt = client_path(path).filter(|a| a != path);
    match idx
        .get(path)
        .or_else(|| alt.as_deref().and_then(|a| idx.get(a)))
    {
        Some(Some(b)) => Ok(String::from_utf8_lossy(b).into_owned()),
        // a file larger than the index keeps
        Some(None) => cpio_file_read(image, path),
        None => Err(ImageError::Missing(format!(
            "no {path} in {}",
            image.display()
        ))),
    }
}

/// Milestone 486 (tentative number): the paths whose files [`cpio_index`] keeps: hydo's own files
/// in the root (`etc/hydo/`) and the client archive's (`hydo/`, [`client_path`]). Every file that
/// hydo reads out of an arm64 image around a run is one of them.
fn indexed(path: &str) -> bool {
    path.starts_with("etc/hydo/") || path.starts_with("hydo/")
}

/// The files of an arm64 image under the [`indexed`] paths, each by its name in the archive: the
/// first entry of each name, as [`cpio_file_read`] finds it. A body larger than [`INDEX_MAX`] is
/// None: it is read again when it is asked for (the client archive keeps the project's whole
/// `hydo/` folder, which may hold large programs that no caller reads as text).
type CpioIndex = std::collections::HashMap<String, Option<Vec<u8>>>;

/// The largest body that [`cpio_index`] keeps.
const INDEX_MAX: usize = 4 << 20;

/// Milestone 486 (tentative number): [`cpio_index`] of an image once in this process, as
/// [`sha256_file_once`] hashes it once: the same file under any name, unless it was written since.
/// Before, each [`embedded_file`] call decompressed the whole archive. A `hydo run` of a
/// 16-service example on the Mac made about 45 such calls, 1.1 GB each, and spent 42 s of its
/// 150 s in zlib.
fn cpio_index_once(image: &Path) -> Result<std::sync::Arc<CpioIndex>, ImageError> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    type Slot = Arc<OnceLock<Result<Arc<CpioIndex>, String>>>;
    static DONE: OnceLock<Mutex<HashMap<[i64; 7], Slot>>> = OnceLock::new();
    let id = file_id(image)?;
    let slot = DONE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(id)
        .or_default()
        .clone();
    // the first caller reads the archive; the others wait in get_or_init for its index
    slot.get_or_init(|| cpio_index(image).map(Arc::new).map_err(|e| e.to_string()))
        .clone()
        .map_err(|e| ImageError::Io(std::io::Error::other(e)))
}

/// A file's identity for the caches of this module: its device, inode, size, and modification
/// and change times in nanoseconds.
fn file_id(path: &Path) -> std::io::Result<[i64; 7]> {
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

/// One pass over a gzip'd newc cpio (or several, one after the other) that keeps the files of the
/// [`indexed`] paths and drops the other bodies as they stream by. It walks the archive as
/// [`cpio_file_read`] does, offset for offset.
fn cpio_index(image: &Path) -> std::io::Result<CpioIndex> {
    use std::io::BufRead;
    let gz = MultiGzDecoder::new(std::fs::File::open(image)?);
    let mut r = std::io::BufReader::with_capacity(1 << 20, gz);
    let mut out = CpioIndex::new();
    // the offset in the decompressed bytes, to which the entries are 4-byte aligned
    let mut pos = 0usize;
    let hex = |b: &[u8]| -> Option<usize> {
        usize::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok()
    };
    loop {
        // the next archive starts after the trailer's padding
        loop {
            let buf = r.fill_buf()?;
            if buf.is_empty() {
                return Ok(out);
            }
            let zeros = buf.iter().take_while(|b| **b == 0).count();
            let more = zeros < buf.len();
            r.consume(zeros);
            pos += zeros;
            if more {
                break;
            }
        }
        let start = pos;
        let mut head = [0u8; 110];
        let got = read_full(&mut r, &mut head)?;
        pos += got;
        if got < 110 || &head[..6] != b"070701" {
            return Ok(out);
        }
        let field = |k: usize| hex(&head[6 + 8 * k..14 + 8 * k]);
        let (Some(fsz), Some(nsz)) = (field(6), field(11)) else {
            return Ok(out);
        };
        if nsz == 0 {
            return Ok(out);
        }
        let mut name = vec![0u8; nsz];
        let got = read_full(&mut r, &mut name)?;
        pos += got;
        if got < nsz {
            return Ok(out);
        }
        let name = String::from_utf8_lossy(&name[..nsz - 1]).into_owned();
        let o = (start + 110 + nsz + 3) & !3;
        pos += skip(&mut r, (o - pos) as u64)?;
        if indexed(&name) && !out.contains_key(&name) && fsz > INDEX_MAX {
            pos += skip(&mut r, fsz as u64)?;
            out.insert(name, None);
        } else if indexed(&name) && !out.contains_key(&name) {
            let mut body = Vec::with_capacity(fsz.min(1 << 20));
            (&mut r).take(fsz as u64).read_to_end(&mut body)?;
            pos += body.len();
            out.insert(name, Some(body));
        } else {
            pos += skip(&mut r, fsz as u64)?;
        }
        if pos < o + fsz {
            return Ok(out); // the data ended inside the body
        }
        let next = (o + fsz + 3) & !3;
        pos += skip(&mut r, (next - pos) as u64)?;
    }
}

/// Reads until `buf` is full or the input ends; the bytes read.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Reads and drops `n` bytes (fewer at the input's end); the bytes dropped.
fn skip(r: &mut impl Read, n: u64) -> std::io::Result<usize> {
    Ok(std::io::copy(&mut r.take(n), &mut std::io::sink())? as usize)
}

/// [`cpio_file`] of a path outside the [`indexed`] ones: the whole archive decompressed for it.
fn cpio_file_read(image: &Path, path: &str) -> Result<String, ImageError> {
    let mut data = Vec::new();
    MultiGzDecoder::new(std::fs::File::open(image)?).read_to_end(&mut data)?;
    let alt = client_path(path).filter(|a| a != path);
    let mut found_alt: Option<String> = None;
    let hex = |b: &[u8]| -> Option<usize> {
        usize::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok()
    };
    let mut i = 0usize;
    loop {
        // the next archive starts after the trailer's padding
        while i < data.len() && data[i] == 0 {
            i += 1;
        }
        if !(data.len() >= i + 110 && &data[i..i + 6] == b"070701") {
            break;
        }
        let field = |k: usize| hex(&data[i + 6 + 8 * k..i + 14 + 8 * k]);
        let (Some(fsz), Some(nsz)) = (field(6), field(11)) else {
            break;
        };
        if nsz == 0 || data.len() < i + 110 + nsz {
            break;
        }
        let name = String::from_utf8_lossy(&data[i + 110..i + 110 + nsz - 1]).into_owned();
        let o = (i + 110 + nsz + 3) & !3;
        if name == path {
            let end = (o + fsz).min(data.len());
            return Ok(String::from_utf8_lossy(&data[o..end]).into_owned());
        }
        if found_alt.is_none() && alt.as_deref() == Some(name.as_str()) {
            let end = (o + fsz).min(data.len());
            found_alt = Some(String::from_utf8_lossy(&data[o..end]).into_owned());
        }
        i = (o + fsz + 3) & !3;
    }
    if let Some(t) = found_alt {
        return Ok(t);
    }
    Err(ImageError::Missing(format!(
        "no {path} in {}",
        image.display()
    )))
}

/// The test composer's plan an image carries (`/etc/hydo/compose.json`), or None.
pub fn embedded_compose(image: &Path) -> Option<String> {
    let t = embedded_file(image, "etc/hydo/compose.json").ok()?;
    t.trim().starts_with('{').then_some(t)
}

/// The agent protocol of an agent image: its `/etc/hydo/control` = `agent <protocol>` (every
/// image `hydo build` makes since Milestone 136). An image without the file is a shell-init image,
/// whose engine path was deleted in Milestone 145: it is refused with [`ImageError::ShellImage`]. A
/// control file with any other text is an error too: an image this hydo does not know how to boot.
pub fn control(image: &Path) -> Result<u64, ImageError> {
    std::fs::metadata(image)?; // a missing image is not a shell-init image
    let text = match embedded_file(image, "etc/hydo/control") {
        Ok(t) => t,
        Err(ImageError::Missing(_)) => {
            return Err(ImageError::ShellImage(image.display().to_string()))
        }
        Err(e) => return Err(e),
    };
    parse_control(&text).ok_or_else(|| {
        ImageError::Missing(format!(
            "{}: /etc/hydo/control says {:?}; this hydo boots \"agent <protocol>\" images",
            image.display(),
            text.trim()
        ))
    })
}

/// The text of `/etc/hydo/control`: `agent <protocol>` and a newline; the protocol.
pub fn parse_control(text: &str) -> Option<u64> {
    let mut w = text.split_whitespace();
    match (w.next(), w.next().and_then(|p| p.parse().ok()), w.next()) {
        (Some("agent"), Some(proto), None) => Some(proto),
        _ => None,
    }
}

/// The image record an image carries (`/etc/hydo/image.json`, Milestone 155), or None for an
/// image built before it. A record this hydo cannot read (a newer version) is an error.
pub fn image_record(image: &Path) -> Result<Option<hydo_image::ImageRecord>, String> {
    match embedded_file(image, hydo_image::RECORD_PATH) {
        Ok(t) => hydo_image::parse_record(&t)
            .map(Some)
            .map_err(|e| format!("{}: {e}", image.display())),
        Err(ImageError::Missing(_)) => Ok(None),
        Err(e) => Err(format!("{}: {e}", image.display())),
    }
}

/// The fingerprint epoch an image was built at and its architecture, from its record (an image
/// without a readable record: [`hydo_image::EPOCH_BEFORE_RECORDS`], the architecture by its file
/// name).
pub fn image_epoch(image: &Path) -> (u64, String) {
    match image_record(image) {
        Ok(Some(r)) => (r.epoch, r.arch),
        _ => (
            hydo_image::EPOCH_BEFORE_RECORDS,
            if image.to_string_lossy().ends_with(".cpio.gz") {
                "arm64".into()
            } else {
                "x86_64".into()
            },
        ),
    }
}

/// The defaults that the image's own epoch decides (Milestone 204, [`hydo_image::defaults`]).
pub fn image_defaults(image: &Path) -> (u64, hydo_image::EpochDefaults) {
    let (epoch, arch) = image_epoch(image);
    (epoch, hydo_image::defaults(epoch, &arch))
}

/// `guest.cpu_cache` of an image: the manifest's value, else what an absent key meant at the
/// fingerprint epoch the image was built at (off before epoch 2, on from it on x86_64; M204).
pub fn cpu_cache_of(image: &Path, manifest: Option<bool>) -> bool {
    manifest.unwrap_or_else(|| image_defaults(image).1.cpu_cache)
}

/// The files a run boots an image with ([`boot_files`]).
#[derive(Clone, Debug)]
pub struct BootFiles {
    pub kernel: PathBuf,
    pub initrd: Option<PathBuf>,
    /// The image's record (None: built before Milestone 155).
    pub record: Option<hydo_image::ImageRecord>,
    /// A line for the user: the warning for an image without the record (given once per image
    /// per process).
    pub note: Option<String>,
}

static WARNED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// The kernel (and the x86_64 initramfs) to boot `image` with (Milestone 155). With an image
/// record, the files the record names, looked up by sha256 in the default files' directories and
/// `dirs` (`given`, a kernel the user named, must be the recorded one); a file this hydo does not
/// have is refused with `hydo_image::kernels::missing_message`. Without a record (an image built
/// before M155) today's choice: `given`, else an arm64 image's `/etc/hydo/kernel` (M99), else
/// the default, with a one-line warning.
pub fn boot_files(
    image: &Path,
    default_kernel: &Path,
    default_initrd: Option<&Path>,
    given: Option<&Path>,
    dirs: &[PathBuf],
) -> Result<BootFiles, String> {
    // an image that is not there or cannot be read is refused later, by the step that opens it,
    // with its own words
    let (rec, readable) = match embedded_file(image, hydo_image::RECORD_PATH) {
        Ok(t) => (
            Some(hydo_image::parse_record(&t).map_err(|e| format!("{}: {e}", image.display()))?),
            true,
        ),
        Err(ImageError::Missing(_)) => (None, image.is_file()),
        Err(_) => (None, false),
    };
    let Some(rec) = rec else {
        if !readable {
            return Ok(BootFiles {
                kernel: given.unwrap_or(default_kernel).to_path_buf(),
                initrd: default_initrd.map(Path::to_path_buf),
                record: None,
                note: None,
            });
        }
        let kernel = if image.to_string_lossy().ends_with(".cpio.gz") {
            crate::hvm::kernel_for(image, given, default_kernel)?
        } else {
            given.unwrap_or(default_kernel).to_path_buf()
        };
        let mut w = WARNED.lock().expect("lock");
        let note = (!w.iter().any(|p| p == image)).then(|| {
            w.push(image.to_path_buf());
            hydo_image::kernels::no_record_warning(image)
        });
        return Ok(BootFiles {
            kernel,
            initrd: default_initrd.map(Path::to_path_buf),
            record: None,
            note,
        });
    };
    let mut search: Vec<PathBuf> = Vec::new();
    for d in [
        default_kernel.parent(),
        default_initrd.and_then(Path::parent),
    ]
    .into_iter()
    .flatten()
    .map(Path::to_path_buf)
    .chain(dirs.iter().cloned())
    {
        if !search.contains(&d) {
            search.push(d);
        }
    }
    let f = hydo_image::kernels::find(image, &rec, &search, given)?;
    Ok(BootFiles {
        kernel: f.kernel,
        initrd: f.initrd,
        record: Some(rec),
        note: None,
    })
}

/// The manifest an image carries (`/etc/hydo/hydo.yaml`, whatever its format).
/// The image's added disks (`guest.disks`, Milestone 263): its `/etc/hydo/disks` line, or None
/// for an image without them.
pub fn guest_disks(image: &Path) -> Option<String> {
    let t = embedded_file(image, "etc/hydo/disks").ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// The branch tick's period (`guest.branch_tick`, Milestone 274), from the image's
/// `/etc/hydo/branch-tick`; None without the key (the file is written only with it).
pub fn branch_tick(image: &Path) -> Option<String> {
    let t = embedded_file(image, "etc/hydo/branch-tick").ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Milestone 454: seeded reads of the guest's clock (`guest.clock_jitter`), from the image's
/// `/etc/hydo/clock-jitter`; false without the key (the file is written only with it).
pub fn clock_jitter(image: &Path) -> bool {
    embedded_file(image, "etc/hydo/clock-jitter").is_ok_and(|t| t.trim() == "on")
}

/// Milestone 454: the KVM engine's clock that counts the guest's work (`guest.work_clock`): the
/// nanoseconds per user-mode conditional branch in the image's `/etc/hydo/work-clock`; None
/// without the key (the file is written only with it).
pub fn work_clock(image: &Path) -> Option<String> {
    let t = embedded_file(image, "etc/hydo/work-clock").ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Milestones 319 and 323: how hvx's guest kernel keeps time (`guest.exact_tick`): the word of
/// the image's `/etc/hydo/exact-tick`, `jiffies` (M319's key) or `tsc` (the key, or its default
/// from the fingerprint epoch 5), or None for an image without the file, which boots as before.
pub fn guest_clock(image: &Path) -> Option<&'static str> {
    let t = embedded_file(image, "etc/hydo/exact-tick").ok()?;
    match t.trim() {
        "jiffies" => Some("jiffies"),
        "tsc" => Some("tsc"),
        _ => None,
    }
}

pub fn embedded_manifest(image: &Path) -> Result<String, ImageError> {
    embedded_file(image, "etc/hydo/hydo.yaml")
}

/// Milestone 456 (tentative number): [`sha256_file`] of an image once in this process. A second
/// call for the same file, also while the first one still hashes, gets the first one's answer. The
/// file is the same file, under any name, when its device, inode, size, and modification and change
/// times in nanoseconds are the same; a file written since gets hashed again. `hydo explore
/// --first-run` hashed the image twice at once (the explorer's thread for its record, and the run's
/// `result.json` while every worker waited), about 25 s for the Chatwoot example's 3.9 GB on the
/// bare-metal machine.
pub fn sha256_file_once(path: &Path) -> std::io::Result<String> {
    use std::collections::HashMap;
    use std::os::unix::fs::MetadataExt;
    use std::sync::{Arc, Mutex, OnceLock};
    type Slot = Arc<OnceLock<Result<String, String>>>;
    static DONE: OnceLock<Mutex<HashMap<[i64; 7], Slot>>> = OnceLock::new();
    let m = std::fs::metadata(path)?;
    let id = [
        m.dev() as i64,
        m.ino() as i64,
        m.size() as i64,
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ];
    let slot = DONE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(id)
        .or_default()
        .clone();
    // the first caller hashes; the others wait in get_or_init for its answer
    slot.get_or_init(|| sha256_file(path).map_err(|e| e.to_string()))
        .clone()
        .map_err(std::io::Error::other)
}

/// Lower-case hex sha256 of a file.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::{parse_control, ImageError};

    /// Milestone 456 (tentative number): one hash for both callers, and a new one after a write.
    #[test]
    fn an_image_is_hashed_once_until_it_changes() {
        let d = std::env::temp_dir().join(format!("hydo-sha-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("disk.img");
        std::fs::write(&f, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let both: Vec<String> = std::thread::scope(|s| {
            let a = s.spawn(|| super::sha256_file_once(&f).unwrap());
            let b = s.spawn(|| super::sha256_file_once(&f).unwrap());
            vec![a.join().unwrap(), b.join().unwrap()]
        });
        assert_eq!(both, vec![abc.to_string(), abc.to_string()]);
        // another file under the same name is hashed again
        std::fs::remove_file(&f).unwrap();
        std::fs::write(&f, b"abcd").unwrap();
        assert_eq!(
            super::sha256_file_once(&f).unwrap(),
            super::sha256_file(&f).unwrap()
        );
        assert_ne!(super::sha256_file_once(&f).unwrap(), abc);
        assert!(super::sha256_file_once(&d.join("none")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn control_file() {
        assert_eq!(parse_control("agent 1\n"), Some(1));
        assert_eq!(parse_control("agent 7"), Some(7));
        for bad in ["", "agent", "agent x", "agent 1 2", "shell", "Agent 1"] {
            assert_eq!(parse_control(bad), None, "{bad:?}");
        }
        assert_eq!(
            ImageError::ShellImage("build/explore-disk.img".into()).to_string(),
            "build/explore-disk.img: a shell-init image (no /etc/hydo/control), built before \
             Milestone 136; this hydo runs agent images only: rebuild it with hydo build"
        );
    }
}

#[cfg(test)]
mod client_tests {
    use super::{client_path, cpio_file};
    use flate2::write::GzEncoder;
    use std::io::Write;

    /// A newc archive of (name, bytes) entries and its trailer, padded as the kernel's.
    fn newc(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut b = Vec::new();
        let mut put = |name: &str, data: &[u8]| {
            let h = format!(
                "070701{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}",
                1, 0o100644, 0, 0, 1, 0, data.len(), 0, 0, 0, 0, name.len() + 1, 0
            );
            b.extend_from_slice(h.as_bytes());
            b.extend_from_slice(name.as_bytes());
            b.push(0);
            while b.len() % 4 != 0 {
                b.push(0);
            }
            b.extend_from_slice(data);
            while b.len() % 4 != 0 {
                b.push(0);
            }
        };
        for (n, d) in entries {
            put(n, d.as_bytes());
        }
        put("TRAILER!!!", b"");
        while b.len() % 512 != 0 {
            b.push(0);
        }
        b
    }

    fn gz(b: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    /// Milestone 409: the client's archive after the root's in one file. The root's paths are
    /// read from the first archive, the folder's files and the plan from the second.
    #[test]
    fn the_client_archive_is_read_after_the_roots() {
        let dir = std::env::temp_dir().join(format!("hydo-engine-cpio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x-arm64.cpio.gz");
        let mut f = gz(&newc(&[("etc/hydo/hydo.yaml", "name: x\n"), ("hydo", "")]));
        f.extend(gz(&newc(&[
            ("hydo/workload/parallel_driver_a", "#!/bin/sh\n"),
            ("hydo/.plan/compose.json", "{\"commands\": []}\n"),
        ])));
        std::fs::write(&p, &f).unwrap();
        assert_eq!(cpio_file(&p, "etc/hydo/hydo.yaml").unwrap(), "name: x\n");
        assert_eq!(
            cpio_file(&p, "hydo/workload/parallel_driver_a").unwrap(),
            "#!/bin/sh\n"
        );
        assert_eq!(
            cpio_file(&p, "etc/hydo/compose.json").unwrap(),
            "{\"commands\": []}\n"
        );
        assert!(cpio_file(&p, "etc/hydo/params").is_err());
        // one archive: as before
        std::fs::write(&p, gz(&newc(&[("etc/hydo/compose.json", "{}\n")]))).unwrap();
        assert_eq!(cpio_file(&p, "etc/hydo/compose.json").unwrap(), "{}\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 486 (tentative number): the index of one pass answers as the whole archive read
    /// for each path: the first of two entries of a name, bodies of every length up to its
    /// padding, a body too large for the index, the client's archive, a path outside the index,
    /// and an archive that ends inside a body.
    #[test]
    fn the_index_answers_as_the_whole_archive() {
        use super::{cpio_file_read, INDEX_MAX};
        let dir = std::env::temp_dir().join(format!("hydo-engine-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("y-arm64.cpio.gz");
        let big = "x".repeat(INDEX_MAX + 3);
        let mut f = gz(&newc(&[
            ("etc/hydo/control", "agent 1\n"),
            ("etc/hydo/a", "1"),
            ("etc/hydo/b", "12"),
            ("etc/hydo/c", "123"),
            ("etc/hydo/d", "1234"),
            ("etc/hydo/a", "the second a"),
            ("etc/hydo/big", &big),
            ("etc/passwd", "root:x:0:0::/:/bin/sh\n"),
            ("hydo", ""),
        ]));
        f.extend(gz(&newc(&[
            ("hydo/workload/w", "#!/bin/sh\n"),
            ("hydo/.plan/compose.json", "{}\n"),
            ("etc/hydo/a", "a in the client archive"),
        ])));
        let paths = [
            "etc/hydo/control",
            "etc/hydo/a",
            "etc/hydo/b",
            "etc/hydo/c",
            "etc/hydo/d",
            "etc/hydo/big",
            "etc/hydo/compose.json",
            "etc/hydo/none",
            "etc/passwd",
            "hydo/workload/w",
            "hydo/none",
        ];
        let check = |p: &std::path::Path| {
            for path in paths {
                let whole = cpio_file_read(p, path).map_err(|e| e.to_string());
                let idx = cpio_file(p, path).map_err(|e| e.to_string());
                assert_eq!(idx, whole, "{path}");
            }
        };
        std::fs::write(&p, &f).unwrap();
        check(&p);
        assert_eq!(cpio_file(&p, "etc/hydo/a").unwrap(), "1");
        assert_eq!(cpio_file(&p, "etc/hydo/big").unwrap(), big);
        // the same name written again is another file: it is read again
        let raw = newc(&[("etc/hydo/control", "agent 2\n"), ("etc/hydo/e", "12345")]);
        let cut = raw.windows(5).position(|w| w == b"12345").unwrap() + 2;
        std::fs::write(&p, gz(&raw[..cut])).unwrap();
        check(&p);
        assert_eq!(cpio_file(&p, "etc/hydo/control").unwrap(), "agent 2\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_folder_and_the_plan_are_on_the_client_partition() {
        assert_eq!(
            client_path("etc/hydo/compose.json").as_deref(),
            Some("hydo/.plan/compose.json")
        );
        assert_eq!(
            client_path("hydo/workload/helper_sql.conf").as_deref(),
            Some("hydo/workload/helper_sql.conf")
        );
        assert_eq!(client_path("etc/hydo/hydo.yaml"), None);
        assert_eq!(client_path("etc/hydo/manifest.sh"), None);
    }
}
