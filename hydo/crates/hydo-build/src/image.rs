//! The filesystem images: mke2fs under the frozen clock (or, on the Mac release, inside a helper
//! VM), every time field zeroed afterwards, fixed UUIDs and hash seeds from the project name, and
//! the hand-made MBR. Port of hydo-build's `mkfs`, `zero_times`, `write_mbr`, `uuid_from`, plus
//! the two release patches that were in hydo_bridge.py (`own_by_root`, `mac_mkfs`).

use crate::fsx::{self, io_fail};
use crate::{Ctx, Fail, Io, Release};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Stdio};

pub const FAKE_TS: &str = "2020-09-13 16:26:40";
/// libfaketime reads FAKE_TS in the local time zone; every recorded image was built in UTC+4
/// (the Nix build machine's zone), where FAKE_TS is exactly FIXED_MTIME. TZ=UTC-4 is POSIX notation
/// for UTC+4, set on every faketime'd call, so a build in any zone gets the same bytes.
pub const FAKE_TZ: &str = "UTC-4";

/// `uuid_from(name, salt)`. The prefix `hydo-onboard:` is a fixed salt of the hash, not the
/// skill's name (the skill is `onboard` since Milestone 229): the UUIDs are inside every image,
/// so changing it would move every recorded fingerprint.
pub fn uuid_from(name: &str, salt: &str) -> String {
    let h = fsx::hex(&Sha256::digest(
        format!("hydo-onboard:{name}:{salt}").as_bytes(),
    ));
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// The host tools mkfs needs.
pub struct MkfsTools {
    pub mke2fs: String,
    pub faketime: String,
}

/// Milestone 456 (tentative number): `cmd` runs with the system calls that wait for the disk
/// (`fsync`, `fdatasync`, `sync_file_range`, `syncfs`, `sync`) answered at once with success,
/// without the wait, as `systemd-nspawn --suppress-sync` does: a seccomp filter that the child
/// installs before it starts the program. They change no byte of a file. mke2fs and debugfs
/// call `fsync` when they close the file system. On the bare-metal machine's rotating disks that
/// waited until the root's 3.3 GB of the Chatwoot example were on the disk, while the build only
/// reads the file system back from the page cache to hash it. Without seccomp (another
/// architecture or system, or a kernel without it) the program runs as before.
pub fn without_sync_waits(cmd: &mut Command) -> &mut Command {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure only calls prctl and seccomp, which are async-signal-safe, on a
        // filter that lives in a static.
        unsafe {
            cmd.pre_exec(|| {
                no_sync::install();
                Ok(())
            });
        }
    }
    cmd
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod no_sync {
    /// `struct sock_filter`.
    #[repr(C)]
    struct Insn {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    /// `struct sock_fprog`.
    #[repr(C)]
    struct Prog {
        len: u16,
        filter: *const Insn,
    }

    const LD_W_ABS: u16 = 0x20;
    const JEQ_K: u16 = 0x15;
    const RET_K: u16 = 0x06;
    const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
    const RET_ALLOW: u32 = 0x7fff_0000;
    /// SECCOMP_RET_ERRNO with errno 0: the call returns 0.
    const RET_SUCCESS: u32 = 0x0005_0000;
    const fn i(code: u16, jt: u8, jf: u8, k: u32) -> Insn {
        Insn { code, jt, jf, k }
    }

    /// x86_64's fsync 74, fdatasync 75, sync 162, sync_file_range 277, syncfs 306; every other
    /// call, and every call of another architecture, is allowed.
    static FILTER: [Insn; 10] = [
        i(LD_W_ABS, 0, 0, 4),
        i(JEQ_K, 0, 6, AUDIT_ARCH_X86_64),
        i(LD_W_ABS, 0, 0, 0),
        i(JEQ_K, 5, 0, 74),
        i(JEQ_K, 4, 0, 75),
        i(JEQ_K, 3, 0, 162),
        i(JEQ_K, 2, 0, 277),
        i(JEQ_K, 1, 0, 306),
        i(RET_K, 0, 0, RET_ALLOW),
        i(RET_K, 0, 0, RET_SUCCESS),
    ];

    /// In the child, before exec: no new privileges (which seccomp needs without root), then
    /// the filter. A failure leaves the calls as they are.
    pub fn install() {
        let prog = Prog {
            len: FILTER.len() as u16,
            filter: FILTER.as_ptr(),
        };
        // SAFETY: plain system calls with a valid filter program.
        unsafe {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0 {
                libc::syscall(libc::SYS_seccomp, 1, 0, &prog as *const Prog);
            }
        }
    }

    /// The filter answers `fsync` of a closed descriptor with 0 (without it: EBADF), and leaves
    /// another call alone (`close` of a closed descriptor still fails), in a child process.
    #[test]
    fn a_sync_call_returns_at_once() {
        // SAFETY: the child makes plain system calls only and leaves with _exit.
        unsafe {
            let pid = libc::fork();
            assert!(pid >= 0);
            if pid == 0 {
                let before = libc::fsync(-1);
                install();
                let after = libc::fsync(-1);
                let other = libc::close(-1);
                let ok = before == -1 && after == 0 && other == -1;
                libc::_exit(if ok { 0 } else { 1 });
            }
            let mut st = 0;
            assert_eq!(libc::waitpid(pid, &mut st, 0), pid);
            assert!(libc::WIFEXITED(st) && libc::WEXITSTATUS(st) == 0, "{st}");
        }
    }
}

fn run_checked(cmd: &mut Command, what: &str) -> Result<(), Fail> {
    let st = cmd
        .status()
        .map_err(|e| Fail::Exit(format!("hydo-build: cannot run {what}: {e}")))?;
    if !st.success() {
        return Err(Fail::Exit(format!(
            "hydo-build: {what} failed ({})",
            exit_text(&st)
        )));
    }
    Ok(())
}

pub fn exit_text(st: &std::process::ExitStatus) -> String {
    match st.code() {
        Some(c) => format!("exit status {c}"),
        None => "killed by a signal".into(),
    }
}

fn mke2fs_args(mib_out: &str, uuid: &str, seed: &str, journal: bool) -> Vec<String> {
    let feats = format!(
        "^metadata_csum,^64bit,^flex_bg,^resize_inode{}",
        if journal { ",has_journal" } else { "" }
    );
    let mut a: Vec<String> = ["-q", "-F", "-t", "ext4", "-b", "4096", "-O"]
        .iter()
        .map(|x| x.to_string())
        .collect();
    a.push(feats);
    if journal {
        a.push("-J".into());
        a.push("size=16".into());
    }
    a.push("-U".into());
    a.push(uuid.into());
    a.push("-E".into());
    a.push(format!(
        "hash_seed={seed},lazy_itable_init=0,lazy_journal_init=0"
    ));
    let _ = mib_out;
    a
}

/// Runs `make` (mke2fs) without an inode count; when that fails on a tree, once more with an
/// inode count from the tree's own count.
///
/// Milestone 432 (tentative number): mke2fs gives one inode per 16 KiB, so a tree of many small
/// files (Strapi's 96,000 files of node_modules in a writable layer) fails with "Could not
/// allocate inode". Only such a build makes the file system again, so every build that passed
/// keeps its bytes.
fn with_inodes(
    mut make: impl FnMut(Option<u64>) -> Result<(), Fail>,
    src: Option<&Path>,
    out: &Path,
    mib: u64,
) -> Result<(), Fail> {
    let Err(first) = make(None) else {
        return Ok(());
    };
    let Some(s) = src else { return Err(first) };
    let count = entries(s)?;
    let n = inodes_for(count);
    eprintln!(
        "hydo-build: mke2fs failed on {} (above); made again with {n} inodes for the {count} files and folders of its tree",
        out.display()
    );
    make(Some(n)).map_err(|e| match e {
        Fail::Exit(m) => Fail::Exit(format!(
            "{m}, also with {n} inodes: the partition of {mib} MiB is too small for its tree"
        )),
        other => other,
    })
}

/// The number of files and folders of a tree, itself included.
fn entries(src: &Path) -> Result<u64, Fail> {
    let mut n = 1u64;
    for w in fsx::walk(src)? {
        n += (w.dirs.len() + w.files.len()) as u64;
    }
    Ok(n)
}

/// The inode count for a tree of `n` entries: a quarter more and 4096, for the files that the
/// services write at run time.
pub(crate) fn inodes_for(n: u64) -> u64 {
    n + n / 4 + 4096
}

fn truncate_new(out: &Path, mib: u64) -> Result<(), Fail> {
    let f = fs::File::create(out).map_err(|e| io_fail("cannot write", out, e))?;
    f.set_len(mib * 1024 * 1024)
        .map_err(|e| io_fail("cannot size", out, e))
}

/// `mkfs(T, out, mib, uuid, seed, src, journal)` with the release patches: on the Mac release the
/// filesystem is made inside a helper VM (no src allowed), on the Linux release every inode of a
/// populated root is owned by 0:0 afterwards (unless HYDO_KEEP_OWNERS).
#[allow(clippy::too_many_arguments)]
pub fn mkfs(
    ctx: &Ctx,
    t: &MkfsTools,
    out: &Path,
    mib: u64,
    uuid: &str,
    seed: &str,
    src: Option<&Path>,
    journal: bool,
) -> Result<(), Fail> {
    if let Release::Mac { root, engine } = &ctx.release {
        return mac_mkfs(ctx, root, engine, out, mib, uuid, seed, src, journal);
    }
    let make = |inodes: Option<u64>| -> Result<(), Fail> {
        truncate_new(out, mib)?;
        let mut cmd = Command::new(&t.faketime);
        without_sync_waits(&mut cmd);
        cmd.arg(FAKE_TS).arg(&t.mke2fs);
        cmd.args(mke2fs_args("", uuid, seed, journal));
        if let Some(n) = inodes {
            cmd.arg("-N").arg(n.to_string());
        }
        if let Some(s) = src {
            cmd.arg("-d").arg(s);
        }
        cmd.arg(out);
        cmd.env("TZ", FAKE_TZ)
            .env("SOURCE_DATE_EPOCH", "1600000000");
        run_checked(&mut cmd, "mke2fs")
    };
    with_inodes(make, src, out, mib)?;
    if let (Release::Linux { .. }, Some(s)) = (&ctx.release, src) {
        if !ctx.inputs.keep_owners {
            crate::step_time_stderr(ctx, "mke2fs");
            own_by_root(t, out, 0, s)?;
            crate::step_time_stderr(ctx, "the owners set to root (debugfs)");
        }
    }
    Ok(())
}

/// The file system that starts `at` bytes into the file `path`, as e2fsprogs' tools name it
/// (`path?offset=N`; the file itself at 0).
pub fn device(path: &Path, at: u64) -> std::ffi::OsString {
    let mut d = path.as_os_str().to_os_string();
    if at != 0 {
        d.push(format!("?offset={at}"));
    }
    d
}

/// Milestone 453 (tentative number): [`mkfs`] of the Linux release into the partition that starts
/// `at` bytes into the disk file `disk` (made and sized before), instead of into a file of its
/// own: `mke2fs -E offset=` with the partition's block count, and debugfs on `disk?offset=`. The
/// partition then holds the bytes that the file of its own held, and the disk needs no copy of
/// it. An attempt again with an inode count first clears the partition, as the file of its own
/// was made again.
#[allow(clippy::too_many_arguments)]
pub fn mkfs_into(
    ctx: &Ctx,
    t: &MkfsTools,
    disk: &Path,
    at: u64,
    mib: u64,
    uuid: &str,
    seed: &str,
    src: Option<&Path>,
    journal: bool,
) -> Result<(), Fail> {
    let make = |inodes: Option<u64>| -> Result<(), Fail> {
        if inodes.is_some() {
            zero_range(disk, at, mib << 20)?;
        }
        let mut cmd = Command::new(&t.faketime);
        without_sync_waits(&mut cmd);
        cmd.arg(FAKE_TS).arg(&t.mke2fs);
        let mut a = mke2fs_args("", uuid, seed, journal);
        if let Some(e) = a.iter().position(|x| x == "-E") {
            a[e + 1].push_str(&format!(",offset={at}"));
        }
        cmd.args(a);
        if let Some(n) = inodes {
            cmd.arg("-N").arg(n.to_string());
        }
        if let Some(s) = src {
            cmd.arg("-d").arg(s);
        }
        // the partition's size in 4 KiB blocks (the file is larger than the file system)
        cmd.arg(disk).arg((mib * 256).to_string());
        cmd.env("TZ", FAKE_TZ)
            .env("SOURCE_DATE_EPOCH", "1600000000");
        run_checked(&mut cmd, "mke2fs")
    };
    with_inodes(make, src, disk, mib)?;
    if let Some(s) = src {
        if !ctx.inputs.keep_owners {
            crate::step_time_stderr(ctx, "mke2fs");
            own_by_root(t, disk, at, s)?;
            crate::step_time_stderr(ctx, "the owners set to root (debugfs)");
        }
    }
    Ok(())
}

/// Zeros over `len` bytes of `path` from `at`.
fn zero_range(path: &Path, at: u64, len: u64) -> Result<(), Fail> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| io_fail("cannot open", path, e))?;
    f.seek(SeekFrom::Start(at))
        .map_err(|e| io_fail("cannot write", path, e))?;
    let z = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        let n = left.min(z.len() as u64) as usize;
        f.write_all(&z[..n])
            .map_err(|e| io_fail("cannot write", path, e))?;
        left -= n as u64;
    }
    Ok(())
}

/// The Linux release's `own_by_root`: mke2fs -d records each source file's owner (the building
/// user's uid/gid); set every inode's owner to 0:0 with the bundled debugfs, under the frozen clock.
fn own_by_root(t: &MkfsTools, out: &Path, at: u64, src: &Path) -> Result<(), Fail> {
    let mut paths = vec![src.to_path_buf()];
    for w in fsx::walk(src)? {
        let mut names: Vec<&std::ffi::OsString> = w.dirs.iter().chain(w.files.iter()).collect();
        names.sort();
        paths.extend(names.into_iter().map(|n| w.dir.join(n)));
    }
    let mut lines = Vec::new();
    for p in &paths {
        let st = fs::symlink_metadata(p).map_err(|e| io_fail("cannot stat", p, e))?;
        if st.uid() == 0 && st.gid() == 0 {
            continue;
        }
        let g = if p == src {
            "/".to_string()
        } else {
            format!("/{}", p.strip_prefix(src).unwrap_or(p).to_string_lossy())
        };
        if g.contains('"') || g.contains('\n') {
            return Err(Fail::Manifest(format!(
                "root: a file name with a quote or newline ({}) cannot be re-owned",
                hydo_manifest::py::repr_str(&g)
            )));
        }
        lines.push(format!("sif \"{g}\" uid 0"));
        lines.push(format!("sif \"{g}\" gid 0"));
    }
    if lines.is_empty() {
        return Ok(());
    }
    let dbg = Path::new(&t.mke2fs)
        .parent()
        .unwrap_or(Path::new(""))
        .join("debugfs");
    let cmdf = format!("{}.owners", out.display());
    fsx::write_text(Path::new(&cmdf), &(lines.join("\n") + "\n"))?;
    let r = without_sync_waits(&mut Command::new(&t.faketime))
        .arg(FAKE_TS)
        .arg(&dbg)
        .arg("-w")
        .arg("-f")
        .arg(&cmdf)
        .arg(device(out, at))
        .env("TZ", FAKE_TZ)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    let _ = fs::remove_file(&cmdf);
    let r = r.map_err(|e| {
        Fail::Die(format!(
            "setting the root image's owners to root failed:\n  {e}"
        ))
    })?;
    let errs: Vec<String> = String::from_utf8_lossy(&r.stderr)
        .lines()
        .filter(|x| !x.trim().is_empty() && !x.starts_with("debugfs "))
        .map(str::to_string)
        .collect();
    if !r.status.success() || !errs.is_empty() {
        return Err(Fail::Die(format!(
            "setting the root image's owners to root failed:\n  {}",
            errs.iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n  ")
        )));
    }
    Ok(())
}

/// The Mac release's mkfs: the empty file system with the bytes of the static arm64 mke2fs, made
/// by hydo-build itself ([`crate::emptyfs`], Milestone 475, tentative number), or for a size it
/// does not know by that mke2fs in a helper VM ([`mac_mkfs_vm`]).
#[allow(clippy::too_many_arguments)]
fn mac_mkfs(
    _ctx: &Ctx,
    rel: &Path,
    engine: &Path,
    out: &Path,
    mib: u64,
    uuid: &str,
    seed: &str,
    src: Option<&Path>,
    journal: bool,
) -> Result<(), Fail> {
    if src.is_some() {
        return Err(Fail::Die(
            "internal: populating a filesystem (mke2fs -d) is not supported on the Mac path".into(),
        ));
    }
    if journal && crate::emptyfs::write(out, mib, uuid, seed)? {
        return Ok(());
    }
    mac_mkfs_vm(rel, engine, out, mib, uuid, seed, journal)
}

/// The same mke2fs options, run by the static arm64 mke2fs of the release `rel` inside a helper VM
/// (`<engine> hvm run`, the Mac engine's boot probe) on the raw file `out`, instead of the host's
/// mke2fs under libfaketime. hydo-build zeroes every time field afterwards, so the image is a pure
/// function of the options. The VM writes the whole file back.
pub fn mac_mkfs_vm(
    rel: &Path,
    engine: &Path,
    out: &Path,
    mib: u64,
    uuid: &str,
    seed: &str,
    journal: bool,
) -> Result<(), Fail> {
    truncate_new(out, mib)?;
    let mut args = vec!["/bin/mke2fs".to_string()];
    args.extend(mke2fs_args("", uuid, seed, journal));
    args.push("/dev/vda".into());
    let guest = rel.join("guest");
    let kernel = rel.join("hv/hvm/explore/out/Image-explore");
    let tmp = crate::tempdir("hydo-mkfs-")?;
    let res = (|| -> Result<(), Fail> {
        let root = tmp.join("root");
        for d in ["bin", "dev", "proc", "sys", "etc"] {
            fs::create_dir_all(root.join(d)).map_err(|e| io_fail("cannot create", &root, e))?;
        }
        fsx::copy_file(&guest.join("busybox"), &root.join("bin/busybox"))?;
        fsx::copy_file(&guest.join("mke2fs"), &root.join("bin/mke2fs"))?;
        std::os::unix::fs::symlink("busybox", root.join("bin/sh"))
            .map_err(|e| io_fail("cannot link", &root, e))?;
        let quoted: Vec<String> = args.iter().map(|x| format!("'{x}'")).collect();
        let init = format!(
            "#!/bin/busybox sh\n\
             /bin/busybox mount -t devtmpfs none /dev\n\
             /bin/busybox mount -t proc none /proc\n\
             n=0; while [ ! -b /dev/vda ] && [ $n -lt 300 ]; do /bin/busybox usleep 10000; n=$((n+1)); done\n\
             if {}; then /bin/busybox sync; echo HYDO-MKFS-OK; else echo HYDO-MKFS-FAIL; fi\n\
             echo HYDO-MKFS-DONE\n\
             while :; do /bin/busybox sleep 3600; done\n",
            quoted.join(" ")
        );
        fsx::write_text(&root.join("init"), &init)?;
        for p in ["init", "bin/busybox", "bin/mke2fs"] {
            fsx::chmod(&root.join(p), 0o755)?;
        }
        let initrd = tmp.join("mkfs.cpio.gz");
        crate::cpio::write_cpio_gz(&root, &initrd, fsx::FIXED_MTIME as u64, None, false, false)?;
        let abs = crate::abspath(out);
        let p = Command::new(engine)
            .arg("hvm")
            .arg("run")
            .arg(&kernel)
            .arg(&initrd)
            .arg("HYDO-MKFS-DONE")
            .env("HVM_DISK", &abs)
            .env("HVM_DISK_OUT", &abs)
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .output()
            .map_err(|e| Fail::Die(format!("cannot run {}: {e}", engine.display())))?;
        let mut con = p.stdout.clone();
        con.extend_from_slice(&p.stderr);
        let con = String::from_utf8_lossy(&con).into_owned();
        if !con.contains("HYDO-MKFS-OK") {
            let tail: String = {
                let c: Vec<char> = con.chars().collect();
                c[c.len().saturating_sub(3000)..].iter().collect()
            };
            eprint!("{tail}");
            return Err(Fail::Die(
                "formatting the data disk in the helper VM failed (output above)".into(),
            ));
        }
        // mke2fs records whether `char` is signed on the machine that ran it (s_flags: 1 =
        // signed directory hash, x86; 2 = unsigned, arm64). Record the x86 value, as a Linux
        // build of the same manifest does; the filesystem is still empty, so nothing else changes.
        let mut f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(out)
            .map_err(|e| io_fail("cannot open", out, e))?;
        let mut b = [0u8; 4];
        f.seek(SeekFrom::Start(1024 + 0x160))
            .and_then(|_| f.read_exact(&mut b))
            .map_err(|e| io_fail("cannot read", out, e))?;
        let fl = (u32::from_le_bytes(b) & !0x3) | 0x1;
        f.seek(SeekFrom::Start(1024 + 0x160))
            .and_then(|_| f.write_all(&fl.to_le_bytes()))
            .map_err(|e| io_fail("cannot write", out, e))?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

/// `guest.root: disk` on the Mac release (Milestone 284): a read-only root file system made from
/// `archive`, the root as a newc cpio ([`crate::cpio::write_cpio_file`], every owner and mode
/// in its headers). The helper VM of [`mac_mkfs`] gets one disk with two partitions: p1, the new
/// file system of `mib` MiB, and p2, the archive. It formats p1 with the same mke2fs options as
/// a root on Linux (no journal), mounts it, unpacks the archive into it with busybox cpio (as
/// root, so the owners stay), and unmounts it; p1 is then copied out to `out`. The kernel writes
/// the files, so the file system's own allocation differs from mke2fs -d's; the helper VM is
/// deterministic, so the same archive gives the same bytes. `archive` is removed once it is in
/// the helper's disk.
#[allow(clippy::too_many_arguments)]
pub fn mac_mkfs_root(
    ctx: &Ctx,
    out: &Path,
    mib: u64,
    uuid: &str,
    seed: &str,
    archive: &Path,
    archive_len: u64,
    io: &mut Io,
) -> Result<(), Fail> {
    let Release::Mac { root: rel, engine } = &ctx.release else {
        return Err(Fail::Exit(
            "hydo-build: guest.root: disk for an arm64 image is built with the Mac release (its engine makes the file system in a helper VM)".into(),
        ));
    };
    let guest = rel.join("guest");
    let kernel = rel.join("hv/hvm/explore/out/Image-explore");
    let tmp = crate::tempdir("hydo-mkfs-root-")?;
    let helper = out.with_extension("helper.img");
    let res = (|| -> Result<(), Fail> {
        let (p1, n1) = (2048u64, mib * 2048);
        let (p2, n2) = (p1 + n1, archive_len.div_ceil(512).max(1));
        assemble_disk(
            &helper,
            p2 + n2,
            &[(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)],
            &[(archive, p2)],
        )?;
        // the archive is in the helper's disk now: a root of gigabytes is not kept twice
        let _ = fs::remove_file(archive);
        let root = tmp.join("root");
        for d in ["bin", "dev", "proc", "sys", "etc", "mnt"] {
            fs::create_dir_all(root.join(d)).map_err(|e| io_fail("cannot create", &root, e))?;
        }
        fsx::copy_file(&guest.join("busybox"), &root.join("bin/busybox"))?;
        fsx::copy_file(&guest.join("mke2fs"), &root.join("bin/mke2fs"))?;
        std::os::unix::fs::symlink("busybox", root.join("bin/sh"))
            .map_err(|e| io_fail("cannot link", &root, e))?;
        let mut args = vec!["/bin/mke2fs".to_string()];
        args.extend(mke2fs_args("", uuid, seed, false));
        args.push("/dev/vda1".into());
        let quoted: Vec<String> = args.iter().map(|x| format!("'{x}'")).collect();
        let init = format!(
            "#!/bin/busybox sh\n\
             b=/bin/busybox\n\
             $b mount -t devtmpfs none /dev\n\
             $b mount -t proc none /proc\n\
             n=0; while [ ! -b /dev/vda2 ] && [ $n -lt 300 ]; do $b usleep 10000; n=$((n+1)); done\n\
             if {} && $b mount -t ext4 -o noatime /dev/vda1 /mnt && cd /mnt && $b cpio -i -d -m -u < /dev/vda2 && cd / && $b umount /mnt && $b sync; then echo HYDO-MKFS-OK; else echo HYDO-MKFS-FAIL; fi\n\
             echo HYDO-MKFS-DONE\n\
             while :; do $b sleep 3600; done\n",
            quoted.join(" ")
        );
        fsx::write_text(&root.join("init"), &init)?;
        for p in ["init", "bin/busybox", "bin/mke2fs"] {
            fsx::chmod(&root.join(p), 0o755)?;
        }
        let initrd = tmp.join("mkfs.cpio.gz");
        crate::cpio::write_cpio_gz(&root, &initrd, fsx::FIXED_MTIME as u64, None, false, false)?;
        let abs = crate::abspath(&helper);
        crate::outln(
            io,
            &format!(
                "hydo-build: making the {mib} MiB root file system in a helper VM from {} MiB of files",
                archive_len >> 20
            ),
        );
        let p = Command::new(engine)
            .arg("hvm")
            .arg("run")
            .arg(&kernel)
            .arg(&initrd)
            .arg("HYDO-MKFS-DONE")
            .env("HVM_DISK", &abs)
            .env("HVM_DISK_OUT", &abs)
            // the archive's partition is not written back: only the MBR and p1
            .env("HVM_DISK_OUT_BYTES", ((p1 + n1) * 512).to_string())
            .env("HVM_MEM_MB", "1024")
            .env("HVM_MAX_EXITS", "100000000000")
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .output()
            .map_err(|e| Fail::Die(format!("cannot run {}: {e}", engine.display())))?;
        let mut con = p.stdout.clone();
        con.extend_from_slice(&p.stderr);
        let con = String::from_utf8_lossy(&con).into_owned();
        if !con.contains("HYDO-MKFS-OK") {
            let tail: String = {
                let c: Vec<char> = con.chars().collect();
                c[c.len().saturating_sub(3000)..].iter().collect()
            };
            eprint!("{tail}");
            return Err(Fail::Die(
                "making the root file system in the helper VM failed (output above)".into(),
            ));
        }
        let mut fi = fs::File::open(&helper).map_err(|e| io_fail("cannot read", &helper, e))?;
        fi.seek(SeekFrom::Start(p1 * 512))
            .map_err(|e| io_fail("cannot seek", &helper, e))?;
        let mut fo = fs::File::create(out).map_err(|e| io_fail("cannot write", out, e))?;
        let n = std::io::copy(&mut (&mut fi).take(n1 * 512), &mut fo)
            .map_err(|e| io_fail("cannot copy into", out, e))?;
        if n != n1 * 512 {
            return Err(Fail::Die(format!(
                "the helper VM's disk {} is shorter than its root partition",
                helper.display()
            )));
        }
        Ok(())
    })();
    let _ = fs::remove_file(&helper);
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn u16_at(b: &[u8], o: usize) -> u32 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u32
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// CRC-16 (polynomial 0x8005, reflected: 0xA001) as ext4's group descriptor checksum uses it.
fn crc16(mut crc: u16, data: &[u8]) -> u16 {
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// Milestone 422: remove `lost+found` from a fresh, empty ext4 image (a service's own file
/// system), so that its root is an empty directory, as Docker's new volume is. An image's
/// entrypoint that refuses a data directory with files it does not know (Redis 8: "Unknown file
/// './lost+found' found in data dir") then takes the directory as it takes Docker's.
///
/// The edit is the one `debugfs -w -R "rmdir lost+found"` makes, done here on the image's bytes so
/// that the Linux build and the Mac build (whose mke2fs runs in a helper VM without debugfs) give
/// the same image: the root's entry is merged into the entry before it and zeroed, the root's
/// link count drops by one, inode 11 is zeroed (as an inode mke2fs never used), and its bit, its
/// blocks' bits and the free counts of the group and the primary superblock are updated (with
/// the group's checksum under `uninit_bg`). The image must be as mke2fs made it: no
/// `metadata_csum` and no 64-bit descriptors (mke2fs_args), `lost+found` inode 11 with only
/// direct blocks or one level of extents. Anything else is refused, not guessed.
pub fn remove_lost_found(path: &Path) -> Result<(), Fail> {
    let bad = |what: &str| {
        Fail::Die(format!(
            "removing lost+found from {}: {what}",
            path.display()
        ))
    };
    let mut f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| io_fail("cannot open", path, e))?;
    let read_at = |f: &mut fs::File, o: u64, n: usize| -> Result<Vec<u8>, Fail> {
        let mut b = vec![0u8; n];
        f.seek(SeekFrom::Start(o))
            .and_then(|_| f.read_exact(&mut b))
            .map_err(|e| io_fail("cannot read", path, e))?;
        Ok(b)
    };
    let write_at = |f: &mut fs::File, o: u64, b: &[u8]| -> Result<(), Fail> {
        f.seek(SeekFrom::Start(o))
            .and_then(|_| f.write_all(b))
            .map_err(|e| io_fail("cannot write", path, e))
    };
    let mut sb = read_at(&mut f, 1024, 1024)?;
    if u16_at(&sb, 0x38) != 0xEF53 {
        return Err(bad("no ext4 superblock"));
    }
    let bs = 1024u64 << u32_at(&sb, 0x18);
    let fdb = u32_at(&sb, 0x14) as u64;
    let bpg = u32_at(&sb, 0x20) as u64;
    let isize = match u16_at(&sb, 0x58) {
        0 => 128,
        x => x as u64,
    };
    let incompat = u32_at(&sb, 0x60);
    let ro_compat = u32_at(&sb, 0x64);
    // INCOMPAT_64BIT, RO_COMPAT_METADATA_CSUM: mke2fs_args turns both off
    if incompat & 0x80 != 0 || ro_compat & 0x400 != 0 {
        return Err(bad("64-bit descriptors or metadata checksums"));
    }
    let gdt_csum = ro_compat & 0x10 != 0;
    let uuid: [u8; 16] = sb[0x68..0x78].try_into().expect("16 bytes");
    let gd_at = |g: u64| (fdb + 1) * bs + g * 32;
    let mut gd0 = read_at(&mut f, gd_at(0), 32)?;
    let gd_sum = |g: u64, d: &[u8]| {
        let c = crc16(0xFFFF, &uuid);
        let c = crc16(c, &(g as u32).to_le_bytes());
        crc16(c, &d[..0x1E])
    };
    if gdt_csum && gd_sum(0, &gd0) != u16_at(&gd0, 0x1E) as u16 {
        return Err(bad("the first group's checksum does not match"));
    }
    let itable = u32_at(&gd0, 0x08) as u64;
    let inode_at = |n: u64| itable * bs + (n - 1) * isize;
    // the blocks of a directory inode: direct blocks, or the leaves of an extent tree of depth 0
    let blocks_of = |ino: &[u8]| -> Result<Vec<u64>, Fail> {
        let ib = &ino[0x28..0x28 + 60];
        if u32_at(ino, 0x20) & 0x80000 != 0 {
            if u16_at(ib, 0) != 0xF30A || u16_at(ib, 6) != 0 {
                return Err(bad("an extent tree deeper than the inode"));
            }
            let mut v = Vec::new();
            for e in 0..u16_at(ib, 2) as usize {
                let x = &ib[12 + 12 * e..24 + 12 * e];
                let len = u16_at(x, 4) as u64;
                let start = ((u16_at(x, 6) as u64) << 32) | u32_at(x, 8) as u64;
                v.extend(start..start + len.min(32768));
            }
            Ok(v)
        } else {
            if u32_at(ib, 48) != 0 {
                return Err(bad("indirect blocks"));
            }
            Ok((0..12)
                .map(|k| u32_at(ib, 4 * k) as u64)
                .filter(|&b| b != 0)
                .collect())
        }
    };
    let mut root = read_at(&mut f, inode_at(2), isize as usize)?;
    let lf = read_at(&mut f, inode_at(11), isize as usize)?;
    if u16_at(&lf, 0) & 0xF000 != 0x4000 {
        return Err(bad("inode 11 is not a directory"));
    }
    // the root's first block holds `.`, `..` and `lost+found` (linear: a fresh, empty root)
    let rb = *blocks_of(&root)?
        .first()
        .ok_or_else(|| bad("the root has no block"))?;
    let mut dir = read_at(&mut f, rb * bs, bs as usize)?;
    let (mut o, mut prev) = (0usize, None);
    let found = loop {
        if o + 8 > dir.len() {
            break None;
        }
        let ino = u32_at(&dir, o);
        let rec = u16_at(&dir, o + 4) as usize;
        let nl = dir[o + 6] as usize;
        if rec < 8 {
            break None;
        }
        if ino == 11 && &dir[o + 8..o + 8 + nl] == b"lost+found" {
            break Some((o, rec, nl));
        }
        prev = Some(o);
        o += rec;
    };
    let ((o, rec, nl), p) = match (found, prev) {
        (Some(x), Some(p)) => (x, p),
        _ => return Err(bad("no lost+found entry in the root")),
    };
    let prec = u16_at(&dir, p + 4) as usize;
    dir[p + 4..p + 6].copy_from_slice(&((prec + rec) as u16).to_le_bytes());
    dir[o..o + 8 + nl].fill(0);
    let links = u16_at(&root, 0x1A);
    root[0x1A..0x1C].copy_from_slice(&((links - 1) as u16).to_le_bytes());
    let freed = blocks_of(&lf)?;
    // the inode's bit and its blocks' bits
    let ibm = u32_at(&gd0, 0x04) as u64;
    let mut imap = read_at(&mut f, ibm * bs, bs as usize)?;
    if imap[1] & (1 << 2) == 0 {
        return Err(bad("inode 11 is not in use"));
    }
    imap[1] &= !(1 << 2);
    let mut groups: Vec<(u64, u64)> = Vec::new(); // (group, blocks freed in it)
    for &b in &freed {
        let g = (b - fdb) / bpg;
        let bit = (b - fdb) % bpg;
        let gd = read_at(&mut f, gd_at(g), 32)?;
        let at = u32_at(&gd, 0x00) as u64 * bs + bit / 8;
        let mut byte = read_at(&mut f, at, 1)?;
        if byte[0] & (1 << (bit % 8)) == 0 {
            return Err(bad("a block of lost+found is not in use"));
        }
        byte[0] &= !(1 << (bit % 8));
        write_at(&mut f, at, &byte)?;
        match groups.iter_mut().find(|(x, _)| *x == g) {
            Some((_, n)) => *n += 1,
            None => groups.push((g, 1)),
        }
    }
    write_at(&mut f, ibm * bs, &imap)?;
    write_at(&mut f, rb * bs, &dir)?;
    write_at(&mut f, inode_at(2), &root)?;
    write_at(&mut f, inode_at(11), &vec![0u8; isize as usize])?;
    // the groups' counts (group 0 also loses the inode and the directory)
    if !groups.iter().any(|(g, _)| *g == 0) {
        groups.push((0, 0));
    }
    for (g, n) in groups {
        let mut gd = if g == 0 {
            std::mem::take(&mut gd0)
        } else {
            read_at(&mut f, gd_at(g), 32)?
        };
        let add = |gd: &mut Vec<u8>, at: usize, d: i64| {
            let v = (u16_at(gd, at) as i64 + d) as u16;
            gd[at..at + 2].copy_from_slice(&v.to_le_bytes());
        };
        add(&mut gd, 0x0C, n as i64);
        if g == 0 {
            add(&mut gd, 0x0E, 1);
            add(&mut gd, 0x10, -1);
        }
        if gdt_csum {
            let c = gd_sum(g, &gd);
            gd[0x1E..0x20].copy_from_slice(&c.to_le_bytes());
        }
        write_at(&mut f, gd_at(g), &gd)?;
    }
    let fb = u32_at(&sb, 0x0C) + freed.len() as u32;
    let fi = u32_at(&sb, 0x10) + 1;
    sb[0x0C..0x10].copy_from_slice(&fb.to_le_bytes());
    sb[0x10..0x14].copy_from_slice(&fi.to_le_bytes());
    write_at(&mut f, 1024, &sb)?;
    f.flush().map_err(|e| io_fail("cannot write", path, e))
}

/// `zero_times(path, all_inode_times)`: zero every superblock time (primary and backups) and the
/// inode times mke2fs stamped (root: atime, ctime, dtime; data disk: all four), plus the extra
/// time fields of large inodes.
pub fn zero_times(path: &Path, all_inode_times: bool) -> Result<(), Fail> {
    let len = fs::metadata(path)
        .map_err(|e| io_fail("cannot stat", path, e))?
        .len();
    zero_times_at(path, 0, len, all_inode_times)
}

/// [`zero_times`] of the file system of `len` bytes that starts `at` bytes into `path`
/// (Milestone 453, tentative number: a partition of the disk file).
pub fn zero_times_at(path: &Path, at: u64, len: u64, all_inode_times: bool) -> Result<(), Fail> {
    let mut f = Shifted {
        f: fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| io_fail("cannot open", path, e))?,
        at,
    };
    let len = len as usize;
    let mut sbuf = vec![0u8; 2048];
    f.seek(SeekFrom::Start(0))
        .and_then(|_| f.read_exact(&mut sbuf))
        .map_err(|e| io_fail("cannot read", path, e))?;
    let sb = 1024usize;
    let inodes = u32_at(&sbuf, sb) as usize;
    let bs = 1024usize << u32_at(&sbuf, sb + 0x18);
    let ipg = u32_at(&sbuf, sb + 0x28) as usize;
    let isize = match u16_at(&sbuf, sb + 0x58) {
        0 => 128,
        x => x as usize,
    };
    let bpg = u32_at(&sbuf, sb + 0x20) as usize;
    let gdtb = if bs == 1024 { 2 } else { 1 };
    let ng = inodes.div_ceil(ipg);
    let put0 = |f: &mut Shifted, o: usize| -> Result<(), Fail> {
        f.seek(SeekFrom::Start(o as u64))
            .and_then(|_| f.write_all(&[0, 0, 0, 0]))
            .map_err(|e| io_fail("cannot write", path, e))
    };
    let read_at = |f: &mut Shifted, o: usize, n: usize| -> Result<Vec<u8>, Fail> {
        let mut b = vec![0u8; n];
        f.seek(SeekFrom::Start(o as u64))
            .and_then(|_| f.read_exact(&mut b))
            .map_err(|e| io_fail("cannot read", path, e))?;
        Ok(b)
    };
    for g in 0..ng {
        let o = if g == 0 {
            sb
        } else {
            g * bpg * bs + if bs == 1024 { 1024 } else { 0 }
        };
        if o + 0x3A <= len && u16_at(&read_at(&mut f, o + 0x38, 2)?, 0) == 0xEF53 {
            for t in [0x2C, 0x30, 0x40, 0x108] {
                put0(&mut f, o + t)?;
            }
        }
    }
    let fields: &[usize] = if all_inode_times {
        &[0x08, 0x0C, 0x10, 0x14]
    } else {
        &[0x08, 0x0C, 0x14]
    };
    for g in 0..ng {
        let itbl = u32_at(&read_at(&mut f, gdtb * bs + g * 32 + 0x08, 4)?, 0) as usize;
        let n = ipg.min(inodes.saturating_sub(g * ipg));
        if n == 0 {
            continue;
        }
        // the group's inode table in one read and one write (the same bytes as one write per field)
        let base = itbl * bs;
        let mut tbl = read_at(&mut f, base, n * isize)?;
        for i in 0..n {
            let io = i * isize;
            for o in fields {
                tbl[io + o..io + o + 4].fill(0);
            }
            if isize > 128 {
                for o in [0x84, 0x88, 0x8C, 0x90, 0x94] {
                    tbl[io + o..io + o + 4].fill(0);
                }
            }
        }
        f.seek(SeekFrom::Start(base as u64))
            .and_then(|_| f.write_all(&tbl))
            .map_err(|e| io_fail("cannot write", path, e))?;
    }
    f.flush().map_err(|e| io_fail("cannot write", path, e))
}

/// A file read and written as if it began `at` bytes in (a partition of a disk file).
struct Shifted {
    f: fs::File,
    at: u64,
}

impl Read for Shifted {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.f.read(b)
    }
}

impl Write for Shifted {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.f.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.f.flush()
    }
}

impl Seek for Shifted {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        match p {
            SeekFrom::Start(o) => self
                .f
                .seek(SeekFrom::Start(o + self.at))
                .map(|x| x - self.at),
            other => self.f.seek(other).map(|x| x.saturating_sub(self.at)),
        }
    }
}

/// `write_mbr(img, parts)`.
pub fn write_mbr(img: &Path, parts: &[(u32, u32)]) -> Result<(), Fail> {
    let mut mbr = [0u8; 512];
    mbr[0x1B8..0x1BC].copy_from_slice(b"\x0b\xd0\xea\x1d");
    for (k, (lba, n)) in parts.iter().enumerate() {
        let off = 0x1BE + 16 * k;
        mbr[off] = 0;
        mbr[off + 1..off + 4].copy_from_slice(b"\xfe\xff\xff");
        mbr[off + 4] = 0x83;
        mbr[off + 5..off + 8].copy_from_slice(b"\xfe\xff\xff");
        mbr[off + 8..off + 12].copy_from_slice(&lba.to_le_bytes());
        mbr[off + 12..off + 16].copy_from_slice(&n.to_le_bytes());
    }
    mbr[0x1FE] = 0x55;
    mbr[0x1FF] = 0xAA;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .open(img)
        .map_err(|e| io_fail("cannot open", img, e))?;
    f.write_all(&mbr)
        .map_err(|e| io_fail("cannot write", img, e))
}

/// A disk of `total_sectors` with the MBR and each (image, start lba) copied in. Milestone 475
/// (tentative number): without the images' chunks of zeros ([`copy_sparse`]), so the disk has
/// the same bytes and stays sparse.
pub fn assemble_disk(
    disk: &Path,
    total_sectors: u64,
    parts: &[(u32, u32)],
    images: &[(&Path, u64)],
) -> Result<(), Fail> {
    {
        let f = fs::File::create(disk).map_err(|e| io_fail("cannot write", disk, e))?;
        f.set_len(total_sectors * 512)
            .map_err(|e| io_fail("cannot size", disk, e))?;
    }
    write_mbr(disk, parts)?;
    let mut fo = fs::OpenOptions::new()
        .write(true)
        .open(disk)
        .map_err(|e| io_fail("cannot open", disk, e))?;
    for (img, lba) in images {
        copy_sparse(&mut fo, disk, img, lba * 512)?;
    }
    Ok(())
}

/// Milestone 450 (tentative number): copy `img` into the new `disk` (made with `set_len`, so
/// every byte not written reads as zero) at byte `at`, without writing its chunks of zeros. The
/// disk has the same bytes and stays sparse; a root of 3,328 MiB is mostly zeros.
fn copy_sparse(fo: &mut fs::File, disk: &Path, img: &Path, at: u64) -> Result<(), Fail> {
    let mut fi = fs::File::open(img).map_err(|e| io_fail("cannot read", img, e))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut pos = at;
    loop {
        // fill the buffer (a read may return less)
        let mut n = 0;
        while n < buf.len() {
            match fi.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_fail("cannot read", img, e)),
            }
        }
        if n == 0 {
            return Ok(());
        }
        if !all_zero(&buf[..n]) {
            fo.seek(SeekFrom::Start(pos))
                .and_then(|_| fo.write_all(&buf[..n]))
                .map_err(|e| io_fail("cannot copy into", disk, e))?;
        }
        pos += n as u64;
    }
}

/// Milestone 450 (tentative number): a reader of a disk's bytes in order, as
/// [`assemble_disk_observed`] makes them, in a thread of its own.
pub trait DiskObserver: Send {
    /// The disk's bytes at byte `at` (every byte once, in order).
    fn feed(&mut self, at: u64, b: &[u8]);
    /// What it found, as text.
    fn finish(self: Box<Self>) -> Vec<String>;
}

/// The whole disk's sha256.
pub struct WholeSha(crate::sha::Sha);

impl WholeSha {
    pub fn boxed() -> Box<dyn DiskObserver> {
        Box::new(WholeSha(crate::sha::Sha::new()))
    }
}

impl DiskObserver for WholeSha {
    fn feed(&mut self, _at: u64, b: &[u8]) {
        self.0.update(b);
    }
    fn finish(self: Box<Self>) -> Vec<String> {
        vec![self.0.hex()]
    }
}

/// [`assemble_disk`] that reads each image once (Milestone 450, tentative number): it gives
/// each image's sha256, and every observer reads the whole disk's bytes, the zeros too, while
/// the disk is written. So the disk is never read back for its hashes. The images must come in
/// the disk's order, without overlap.
pub fn assemble_disk_observed(
    disk: &Path,
    total_sectors: u64,
    parts: &[(u32, u32)],
    images: &[(&Path, u64)],
    observers: Vec<Box<dyn DiskObserver>>,
) -> Result<(Vec<String>, Vec<Vec<String>>), Fail> {
    use std::sync::mpsc::sync_channel;
    use std::sync::Arc;
    {
        let f = fs::File::create(disk).map_err(|e| io_fail("cannot write", disk, e))?;
        f.set_len(total_sectors * 512)
            .map_err(|e| io_fail("cannot size", disk, e))?;
    }
    write_mbr(disk, parts)?;
    let mut mbr = vec![0u8; 512];
    {
        let mut f = fs::File::open(disk).map_err(|e| io_fail("cannot read", disk, e))?;
        f.read_exact(&mut mbr)
            .map_err(|e| io_fail("cannot read", disk, e))?;
    }
    let mut fo = fs::OpenOptions::new()
        .write(true)
        .open(disk)
        .map_err(|e| io_fail("cannot open", disk, e))?;
    let end = total_sectors * 512;
    let n_images = images.len();
    std::thread::scope(|sc| -> Result<(Vec<String>, Vec<Vec<String>>), Fail> {
        let (tp, rp) = sync_channel::<(usize, Arc<Vec<u8>>)>(8);
        let jp = sc.spawn(move || {
            let mut hs: Vec<crate::sha::Sha> =
                (0..n_images).map(|_| crate::sha::Sha::new()).collect();
            for (k, b) in rp {
                hs[k].update(&b);
            }
            hs.into_iter()
                .map(crate::sha::Sha::hex)
                .collect::<Vec<String>>()
        });
        let mut txs = Vec::new();
        let mut js = Vec::new();
        for mut o in observers {
            let (t, r) = sync_channel::<(u64, Arc<Vec<u8>>)>(8);
            js.push(sc.spawn(move || {
                for (at, b) in r {
                    o.feed(at, &b);
                }
                o.finish()
            }));
            txs.push(t);
        }
        let gone = || Fail::Crash("a hash thread of the disk ended".into());
        let send = |at: u64, b: &Arc<Vec<u8>>| -> Result<(), Fail> {
            for t in &txs {
                t.send((at, b.clone())).map_err(|_| gone())?;
            }
            Ok(())
        };
        let zero = Arc::new(vec![0u8; 1 << 20]);
        let zeros_to = |pos: &mut u64, to: u64| -> Result<(), Fail> {
            while *pos < to {
                let n = (1u64 << 20).min(to - *pos);
                let b = if n == 1 << 20 {
                    zero.clone()
                } else {
                    Arc::new(vec![0u8; n as usize])
                };
                send(*pos, &b)?;
                *pos += n;
            }
            Ok(())
        };
        let mut pos = 0u64;
        let body = (|| -> Result<(), Fail> {
            send(0, &Arc::new(mbr))?;
            pos = 512;
            for (k, (img, lba)) in images.iter().enumerate() {
                let at = lba * 512;
                if at < pos {
                    return Err(Fail::Crash(format!(
                        "{}: its part overlaps the one before it",
                        img.display()
                    )));
                }
                zeros_to(&mut pos, at)?;
                let mut fi = fs::File::open(img).map_err(|e| io_fail("cannot read", img, e))?;
                loop {
                    let mut buf = vec![0u8; 1 << 20];
                    let mut n = 0;
                    while n < buf.len() {
                        match fi.read(&mut buf[n..]) {
                            Ok(0) => break,
                            Ok(r) => n += r,
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                            Err(e) => return Err(io_fail("cannot read", img, e)),
                        }
                    }
                    if n == 0 {
                        break;
                    }
                    buf.truncate(n);
                    if !all_zero(&buf) {
                        fo.seek(SeekFrom::Start(pos))
                            .and_then(|_| fo.write_all(&buf))
                            .map_err(|e| io_fail("cannot copy into", disk, e))?;
                    }
                    let b = Arc::new(buf);
                    tp.send((k, b.clone())).map_err(|_| gone())?;
                    send(pos, &b)?;
                    pos += n as u64;
                }
            }
            if pos > end {
                return Err(Fail::Crash(format!(
                    "{}: the parts are larger than the disk",
                    disk.display()
                )));
            }
            zeros_to(&mut pos, end)
        })();
        drop(tp);
        drop(txs);
        let shas = jp
            .join()
            .map_err(|_| Fail::Crash("a hash thread of the disk failed".into()))?;
        let mut outs = Vec::new();
        for j in js {
            outs.push(
                j.join()
                    .map_err(|_| Fail::Crash("a hash thread of the disk failed".into()))?,
            );
        }
        body.map(|()| (shas, outs))
    })
}

/// Milestone 453 (tentative number): the hashes of a disk whose file systems were made in place
/// ([`mkfs_into`]), from one read of it: the sha256 of each partition `(start byte, length)` in
/// `parts`, and what each observer found, as [`assemble_disk_observed`] gives them for a disk it
/// assembles. Each observer sees every byte of the disk once, in order.
pub fn hash_disk_observed(
    disk: &Path,
    parts: &[(u64, u64)],
    observers: Vec<Box<dyn DiskObserver>>,
) -> Result<(Vec<String>, Vec<Vec<String>>), Fail> {
    use std::sync::mpsc::sync_channel;
    use std::sync::Arc;
    let end = fs::metadata(disk)
        .map_err(|e| io_fail("cannot stat", disk, e))?
        .len();
    let mut fi = fs::File::open(disk).map_err(|e| io_fail("cannot read", disk, e))?;
    let n_parts = parts.len();
    std::thread::scope(|sc| -> Result<(Vec<String>, Vec<Vec<String>>), Fail> {
        let (tp, rp) = sync_channel::<(usize, Arc<Vec<u8>>, usize, usize)>(8);
        let jp = sc.spawn(move || {
            let mut hs: Vec<crate::sha::Sha> =
                (0..n_parts).map(|_| crate::sha::Sha::new()).collect();
            for (k, b, from, to) in rp {
                hs[k].update(&b[from..to]);
            }
            hs.into_iter()
                .map(crate::sha::Sha::hex)
                .collect::<Vec<String>>()
        });
        let mut txs = Vec::new();
        let mut js = Vec::new();
        for mut o in observers {
            let (t, r) = sync_channel::<(u64, Arc<Vec<u8>>)>(8);
            js.push(sc.spawn(move || {
                for (at, b) in r {
                    o.feed(at, &b);
                }
                o.finish()
            }));
            txs.push(t);
        }
        let gone = || Fail::Crash("a hash thread of the disk ended".into());
        let body = (|| -> Result<(), Fail> {
            let mut pos = 0u64;
            while pos < end {
                let want = (1u64 << 20).min(end - pos) as usize;
                let mut buf = vec![0u8; want];
                fi.read_exact(&mut buf)
                    .map_err(|e| io_fail("cannot read", disk, e))?;
                let b = Arc::new(buf);
                for (k, (at, len)) in parts.iter().enumerate() {
                    let (lo, hi) = ((*at).max(pos), (at + len).min(pos + want as u64));
                    if lo < hi {
                        tp.send((k, b.clone(), (lo - pos) as usize, (hi - pos) as usize))
                            .map_err(|_| gone())?;
                    }
                }
                for t in &txs {
                    t.send((pos, b.clone())).map_err(|_| gone())?;
                }
                pos += want as u64;
            }
            Ok(())
        })();
        drop(tp);
        drop(txs);
        let shas = jp
            .join()
            .map_err(|_| Fail::Crash("a hash thread of the disk failed".into()))?;
        let mut outs = Vec::new();
        for j in js {
            outs.push(
                j.join()
                    .map_err(|_| Fail::Crash("a hash thread of the disk failed".into()))?,
            );
        }
        body.map(|()| (shas, outs))
    })
}

/// Whether every byte is zero.
fn all_zero(b: &[u8]) -> bool {
    // an OR over each 4 KiB block (which the compiler vectorizes), stopping at a block with data
    b.chunks(4096)
        .all(|c| c.iter().fold(0u8, |a, &x| a | x) == 0)
}

/// The largest disk an engine maps without hvx's sparse disks (hvx's page-array disk,
/// `HVX_DISK_MAX`; the other engines follow it): 4 GiB.
pub const DISK_MAX_BYTES: u64 = 4 << 30;

/// Milestone 451: the largest disk the build makes. A module with the sparse disks of Milestone
/// 451 says what it maps in `/sys/module/<module>/parameters/disk_max_mib` (32768 MiB), which any
/// user can read; the module is the one of `HVX_DEV` (`/dev/hvx`: `hvx`). Without such a module
/// (an older one, none, the Mac) the limit stays [`DISK_MAX_BYTES`].
pub fn disk_max_bytes() -> u64 {
    if let Some(&fixed) = FIXED_DISK_MAX.get() {
        return fixed;
    }
    static MAX: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let module = *MAX.get_or_init(|| {
        let dev = HVX_DEV
            .get()
            .map_or(hydo_config::engine::DEFAULT_DEV, String::as_str);
        let name = Path::new(dev)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "hvx".into());
        let param = fs::read_to_string(format!("/sys/module/{name}/parameters/disk_max_mib")).ok();
        disk_max_of(param.as_deref())
    });
    engine_disk_max(FILE_DISK_ENGINE.get().copied().unwrap_or(false), module)
}

/// Milestone 505 (tentative number): the largest disk for the engine: [`FILE_DISK_MAX_BYTES`]
/// for the KVM and Mac engines (`file_engine`), at least the hvx module's `module` bytes.
pub fn engine_disk_max(file_engine: bool, module: u64) -> u64 {
    if file_engine {
        module.max(FILE_DISK_MAX_BYTES)
    } else {
        module
    }
}

/// A limit that [`disk_max_bytes`] returns instead of the loaded module's, for tests that check
/// the refusals and warnings at a known limit whichever hvx module the machine has loaded.
static FIXED_DISK_MAX: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Fix [`disk_max_bytes`] to `bytes` for the rest of the process (tests only: a program reads
/// the loaded module's limit). A second call keeps the first value.
pub fn fix_disk_max_bytes(bytes: u64) {
    let _ = FIXED_DISK_MAX.set(bytes);
}

/// The hvx device whose module [`disk_max_bytes`] asks (`HVX_DEV`, set by the program's main
/// from its configuration; unset: `/dev/hvx`).
static HVX_DEV: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Name the hvx device (the configuration's `HVX_DEV`) before the first build.
pub fn set_hvx_dev(dev: &str) {
    let _ = HVX_DEV.set(dev.to_string());
}

/// Milestone 505 (tentative number): the largest disk of the KVM engine and of the Mac engine,
/// 32 GiB, as hvx's sparse disks. Neither maps the disk into the guest's memory: each reads the
/// image file through a copy-on-write table over a read-only mapping (`hydo_hvm::disk`), and its
/// virtio block device gives the guest a 64-bit size. Only hvx's page-array disk of the modules
/// before Milestone 451 stops at [`DISK_MAX_BYTES`]. Shiori's and Formbricks's disks of 5,249 and
/// 7,809 MiB stopped `hydo onboard --auto` on GitHub's KVM runners at the build, before any run.
pub const FILE_DISK_MAX_BYTES: u64 = 32 << 30;

/// Whether the build is for an engine that maps a disk file ([`FILE_DISK_MAX_BYTES`]).
static FILE_DISK_ENGINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Milestone 505 (tentative number): say before the first build that the image is for the KVM
/// engine (`HYDO_BACKEND=kvm`) or the Mac engine, whose disks [`disk_max_bytes`] lets grow to
/// [`FILE_DISK_MAX_BYTES`]. A disk of more than 4 GiB built so does not boot on an hvx module
/// without sparse disks; the build says so.
pub fn set_file_disk_engine(yes: bool) {
    let _ = FILE_DISK_ENGINE.set(yes);
}

/// Milestone 535 (tentative number): whether a Linux build is for the KVM engine, the engine
/// that `hydo run` takes on this machine. `HYDO_BACKEND` decides when it is set (`backend`).
/// Without it, `hydo run` takes hvx when the hvx device is there (`hvx_present`), else KVM when
/// `/dev/kvm` is open to the user (`kvm_usable`, asked only then), else hvx. Before, only
/// `HYDO_BACKEND=kvm` gave the build the KVM engine's limit. So on a KVM host without the hvx
/// module, where `hydo run` takes KVM, the build refused a disk over 4 GiB with hvx's limit
/// (Novu's image in bug campaign U). A build for hvx keeps the limit of its module
/// ([`disk_max_bytes`]).
pub fn runs_on_kvm(
    backend: Option<&str>,
    hvx_present: bool,
    kvm_usable: impl FnOnce() -> bool,
) -> bool {
    match backend {
        Some(b) => b == "kvm",
        None => !hvx_present && kvm_usable(),
    }
}

/// [`runs_on_kvm`] for this machine: the hvx device `hvx_dev` and `/dev/kvm` as they are here.
pub fn machine_runs_on_kvm(backend: Option<&str>, hvx_dev: &str) -> bool {
    runs_on_kvm(backend, Path::new(hvx_dev).exists(), || {
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .is_ok()
    })
}

/// The engine whose limit [`disk_max_bytes`] is, for the build's words.
pub fn disk_engine() -> &'static str {
    if FIXED_DISK_MAX.get().is_none() && FILE_DISK_ENGINE.get().copied().unwrap_or(false) {
        if cfg!(target_os = "macos") {
            "the Mac engine"
        } else {
            "the KVM engine"
        }
    } else {
        "the hvx engine"
    }
}

/// [`disk_max_bytes`] from the parameter's text: its MiB when it says more than
/// [`DISK_MAX_BYTES`], else [`DISK_MAX_BYTES`].
pub fn disk_max_of(param: Option<&str>) -> u64 {
    param
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|mib| mib << 20)
        .filter(|&b| b > DISK_MAX_BYTES)
        .unwrap_or(DISK_MAX_BYTES)
}

/// The services' own file systems (`services[].storage.size_mib`) on the disk, in MiB, as
/// [`assemble_disk_volumes`] lays them out: each one and the 1 MiB before it. 0 without any.
pub fn volumes_mib(m: &serde_json::Value) -> u64 {
    hydo_manifest::storage::volumes(m)
        .iter()
        .map(|(_, st, _)| st.size_mib.unwrap_or(0) + 1)
        .sum()
}

/// Milestone 367: the disk that [`assemble_disk_volumes`] refuses, known from the manifest
/// alone. Its smallest size is the 1 MiB before the root partition, a root of at least 1 MiB,
/// `data.size_mib`, and the services' own file systems ([`volumes_mib`]). When that already
/// passes [`disk_max_bytes`], `--check` and the build stop before any image is unpacked, with
/// the words the disk's assembly would use. The SeaweedFS onboarding's manifest gave the data
/// disk 1,792 MiB beside eight file systems: `--check` printed `OK`, and the build stopped only
/// after it had unpacked the images.
pub fn disk_refusal(m: &serde_json::Value) -> Option<String> {
    let vols = volumes_mib(m);
    if vols == 0 {
        return None;
    }
    let data = m
        .get("data")
        .and_then(|d| d.get("size_mib"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(512);
    let least = 2 + data + vols;
    let max = disk_max_bytes() >> 20;
    (least > max).then(|| {
        format!(
            "hydo-build: the disk with the services' own file systems is at least {least} MiB \
             (data.size_mib {data} and the storage file systems {vols} MiB, each with 1 MiB \
             before it, besides the root), more than the {max} MiB an engine maps; make \
             data.size_mib or the storage size_mib values smaller. The services' own file \
             systems come on top of data.size_mib, which needs only the run's own files"
        )
    })
}

/// The services' own file systems (services[].storage.size_mib; docs/design/storage-faults.md):
/// the disk of [`assemble_disk`] with the root partition p1 as before, the data file system at
/// the start of p2, and an extended partition p3 after it that holds one logical partition per
/// file system, in the order given (Linux names them p5, p6, ...). Each logical partition is
/// preceded by its extended boot record and starts 1 MiB after it.
///
/// p2's entry spans the extended partition too (the data file system is smaller than p2, which
/// ext4 allows): the engines treat p2 as the data partition (hvx snapshots, restores,
/// fingerprints it and carries it into the recovery boot after a power cut), so the services'
/// own file systems must lie inside it to travel with it. Linux reads overlapping MBR entries
/// as they are written.
pub fn assemble_disk_volumes(
    disk: &Path,
    parts: [(u32, u32); 2],
    images: &[(&Path, u64)],
    vols: &[(&Path, u64)],
    sparse: bool,
) -> Result<u64, Fail> {
    let ext_start = parts[1].0 as u64 + parts[1].1 as u64;
    let mut ebrs: Vec<(u64, u64)> = Vec::new(); // (EBR lba, logical partition sectors)
    let mut at = ext_start;
    for (_, mib) in vols {
        let n = mib * 2048;
        ebrs.push((at, n));
        at += 2048 + n;
    }
    let total = at;
    if total * 512 > disk_max_bytes() {
        return Err(Fail::Exit(format!(
            "hydo-build: the disk with the services' own file systems is {} MiB, more than the {} MiB an engine maps; make data.size_mib or the storage size_mib values smaller",
            total / 2048,
            disk_max_bytes() >> 20
        )));
    }
    let u32_of = |v: u64| -> Result<u32, Fail> {
        u32::try_from(v).map_err(|_| Fail::Exit("hydo-build: the disk is too large".into()))
    };
    {
        let f = fs::File::create(disk).map_err(|e| io_fail("cannot write", disk, e))?;
        f.set_len(total * 512)
            .map_err(|e| io_fail("cannot size", disk, e))?;
    }
    let ext = (u32_of(ext_start)?, u32_of(total - ext_start)?);
    let mut fo = fs::OpenOptions::new()
        .write(true)
        .open(disk)
        .map_err(|e| io_fail("cannot open", disk, e))?;
    let entry = |rec: &mut [u8; 512], k: usize, kind: u8, lba: u32, n: u32| {
        let off = 0x1BE + 16 * k;
        rec[off] = 0;
        rec[off + 1..off + 4].copy_from_slice(b"\xfe\xff\xff");
        rec[off + 4] = kind;
        rec[off + 5..off + 8].copy_from_slice(b"\xfe\xff\xff");
        rec[off + 8..off + 12].copy_from_slice(&lba.to_le_bytes());
        rec[off + 12..off + 16].copy_from_slice(&n.to_le_bytes());
    };
    let mut mbr = [0u8; 512];
    mbr[0x1B8..0x1BC].copy_from_slice(b"\x0b\xd0\xea\x1d");
    entry(&mut mbr, 0, 0x83, parts[0].0, parts[0].1);
    // p2 runs to the end of the disk, over the extended partition (the doc comment)
    entry(
        &mut mbr,
        1,
        0x83,
        parts[1].0,
        u32_of(total - parts[1].0 as u64)?,
    );
    entry(&mut mbr, 2, 0x05, ext.0, ext.1);
    mbr[0x1FE] = 0x55;
    mbr[0x1FF] = 0xAA;
    let mut put = |lba: u64, bytes: &[u8]| -> Result<(), Fail> {
        fo.seek(SeekFrom::Start(lba * 512))
            .map_err(|e| io_fail("cannot seek", disk, e))?;
        fo.write_all(bytes)
            .map_err(|e| io_fail("cannot write", disk, e))
    };
    put(0, &mbr)?;
    for (k, (lba, n)) in ebrs.iter().enumerate() {
        let mut ebr = [0u8; 512];
        // entry 1: the logical partition, relative to this record
        entry(&mut ebr, 0, 0x83, 2048, u32_of(*n)?);
        // entry 2: the next record, relative to the extended partition's start
        if let Some((next, nn)) = ebrs.get(k + 1) {
            entry(
                &mut ebr,
                1,
                0x05,
                u32_of(next - ext_start)?,
                u32_of(2048 + nn)?,
            );
        }
        ebr[0x1FE] = 0x55;
        ebr[0x1FF] = 0xAA;
        put(*lba, &ebr)?;
    }
    // Milestone 450 (tentative number): the x86_64 build writes no chunk of zeros (`sparse`);
    // the arm64 build too since Milestone 475 (tentative number)
    let mut copy = |img: &Path, lba: u64| -> Result<(), Fail> {
        if sparse {
            return copy_sparse(&mut fo, disk, img, lba * 512);
        }
        fo.seek(SeekFrom::Start(lba * 512))
            .map_err(|e| io_fail("cannot seek", disk, e))?;
        let mut fi = fs::File::open(img).map_err(|e| io_fail("cannot read", img, e))?;
        std::io::copy(&mut fi, &mut fo)
            .map(|_| ())
            .map_err(|e| io_fail("cannot copy into", disk, e))
    };
    for (img, lba) in images {
        copy(img, *lba)?;
    }
    for ((img, _), (lba, _)) in vols.iter().zip(&ebrs) {
        copy(img, lba + 2048)?;
    }
    Ok(total)
}

/// The `sha256(<name>)=<hex>` lines a build ends with; returns (file name, sha256) of each.
pub fn print_shas(io: &mut Io, paths: &[&Path]) -> Result<Vec<(String, String)>, Fail> {
    let mut out = Vec::new();
    for p in paths {
        let h = fsx::sha(p)?;
        crate::outln(io, &format!("  sha256({})={}", fsx::basename_str(p), h));
        out.push((fsx::basename_str(p), h));
    }
    Ok(out)
}

/// Milestone 450 (tentative number): the sha256 of files that no later step changes, each in a
/// thread of its own from [`Hashing::start`], so that they are hashed while the build goes on;
/// [`Hashing::wait`] waits for them and gives them in their order.
pub struct Hashing {
    files: Vec<(
        std::path::PathBuf,
        std::thread::JoinHandle<Result<String, Fail>>,
    )>,
}

impl Hashing {
    pub fn start(paths: &[&Path]) -> Hashing {
        Hashing {
            files: paths
                .iter()
                .map(|p| {
                    let q = p.to_path_buf();
                    (p.to_path_buf(), std::thread::spawn(move || fsx::sha(&q)))
                })
                .collect(),
        }
    }

    /// The files' (name, sha256) in order, once every thread has ended.
    pub fn wait(self) -> Result<Vec<(String, String)>, Fail> {
        let mut out = Vec::new();
        for (p, j) in self.files {
            let h = j
                .join()
                .unwrap_or_else(|_| Err(Fail::Crash("a hash thread failed".into())))?;
            out.push((fsx::basename_str(&p), h));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disk_limit_follows_the_module() {
        // Milestone 451: a module with sparse disks says 32768; anything else keeps 4 GiB
        assert_eq!(disk_max_of(Some("32768\n")), 32 << 30);
        assert_eq!(disk_max_of(None), DISK_MAX_BYTES);
        assert_eq!(disk_max_of(Some("1024")), DISK_MAX_BYTES);
        assert_eq!(disk_max_of(Some("x")), DISK_MAX_BYTES);
        // Milestone 505 (tentative number): the KVM and Mac engines map a disk file of 32 GiB
        assert_eq!(engine_disk_max(true, DISK_MAX_BYTES), 32 << 30);
        assert_eq!(engine_disk_max(false, DISK_MAX_BYTES), DISK_MAX_BYTES);
        assert_eq!(engine_disk_max(true, 64 << 30), 64 << 30);
    }

    /// Milestone 535 (tentative number): a Linux build is for the engine that `hydo run` takes
    /// there: HYDO_BACKEND when set, else hvx where its device is, else KVM where /dev/kvm is
    /// open, else hvx.
    #[test]
    fn the_build_is_for_the_engine_that_runs_here() {
        let never = || -> bool { panic!("/dev/kvm asked") };
        assert!(runs_on_kvm(Some("kvm"), true, never));
        assert!(!runs_on_kvm(Some("hvx"), false, never));
        assert!(!runs_on_kvm(None, true, never));
        assert!(runs_on_kvm(None, false, || true));
        assert!(!runs_on_kvm(None, false, || false));
    }

    /// Milestone 450 (tentative number): the disk made by the sparse copy has the bytes of the
    /// plain copy (the parts at their offsets, zeros elsewhere), with data across chunk ends.
    #[test]
    fn the_sparse_disk_has_the_plain_disks_bytes() {
        let d = std::env::temp_dir().join(format!("hydo-sparse-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let a = d.join("a.img");
        let b = d.join("b.img");
        let mut av = vec![0u8; (2 << 20) + 512 * 3];
        av[10] = 1;
        av[(1 << 20) - 1] = 2;
        av[(2 << 20) + 700] = 3;
        let mut bv = vec![0u8; 1 << 20];
        bv[(1 << 20) - 1] = 4;
        fs::write(&a, &av).unwrap();
        fs::write(&b, &bv).unwrap();
        let disk = d.join("disk.img");
        let (p1, n1) = (2048u64, (av.len() as u64).div_ceil(512));
        let (p2, n2) = (p1 + n1, 2048u64);
        let (shas, outs) = assemble_disk_observed(
            &disk,
            p2 + n2,
            &[(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)],
            &[(&a, p1), (&b, p2)],
            vec![WholeSha::boxed()],
        )
        .unwrap();
        assert_eq!(shas, vec![fsx::sha(&a).unwrap(), fsx::sha(&b).unwrap()]);
        assert_eq!(outs[0][0], fsx::sha(&disk).unwrap());
        let got = fs::read(&disk).unwrap();
        assert_eq!(got.len() as u64, (p2 + n2) * 512);
        let mut want = vec![0u8; got.len()];
        want[..512].copy_from_slice(&got[..512]);
        want[(p1 * 512) as usize..(p1 * 512) as usize + av.len()].copy_from_slice(&av);
        want[(p2 * 512) as usize..(p2 * 512) as usize + bv.len()].copy_from_slice(&bv);
        assert_eq!(got, want);
        assert_eq!(&got[0x1FE..0x200], &[0x55, 0xAA]);
        assert!(
            all_zero(&[0u8; 9000])
                && !all_zero(&{
                    let mut z = [0u8; 9000];
                    z[8999] = 1;
                    z
                })
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// Milestone 453 (tentative number): a disk whose partitions were written in place, read
    /// once, gives the partitions' and the disk's hashes that the assembly from files of their
    /// own gives; a partition that does not end on a MiB is cut out of its chunk.
    #[test]
    fn the_disk_made_in_place_hashes_as_the_assembled_disk() {
        let d = std::env::temp_dir().join(format!("hydo-inplace-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.img"), d.join("b.img"));
        let mut av = vec![7u8; (1 << 20) + 512 * 5];
        av[3] = 1;
        let mut bv = vec![0u8; 1 << 20];
        bv[5] = 9;
        fs::write(&a, &av).unwrap();
        fs::write(&b, &bv).unwrap();
        let (p1, n1) = (2048u64, (av.len() as u64).div_ceil(512));
        let (p2, n2) = (p1 + n1, 2048u64);
        let parts = [(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)];
        let joined = d.join("joined.img");
        let (shas, outs) = assemble_disk_observed(
            &joined,
            p2 + n2,
            &parts,
            &[(&a, p1), (&b, p2)],
            vec![WholeSha::boxed()],
        )
        .unwrap();
        let placed = d.join("placed.img");
        {
            let mut f = fs::File::create(&placed).unwrap();
            f.set_len((p2 + n2) * 512).unwrap();
            f.seek(SeekFrom::Start(p1 * 512)).unwrap();
            f.write_all(&av).unwrap();
            f.seek(SeekFrom::Start(p2 * 512)).unwrap();
            f.write_all(&bv).unwrap();
        }
        write_mbr(&placed, &parts).unwrap();
        let (shas2, outs2) = hash_disk_observed(
            &placed,
            &[(p1 * 512, av.len() as u64), (p2 * 512, n2 * 512)],
            vec![WholeSha::boxed()],
        )
        .unwrap();
        assert_eq!(shas2, shas);
        assert_eq!(outs2, outs);
        assert_eq!(fs::read(&placed).unwrap(), fs::read(&joined).unwrap());
        assert_eq!(device(&placed, 0), placed.as_os_str());
        assert_eq!(
            device(&placed, 4096).to_string_lossy(),
            format!("{}?offset=4096", placed.display())
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// A host tool from PATH or the usual sbin directories.
    fn tool(n: &str) -> Option<String> {
        let path = std::env::var("PATH").unwrap_or_default();
        let found = path
            .split(':')
            .chain(["/sbin", "/usr/sbin"])
            .map(|d| format!("{d}/{n}"))
            .find(|p| Path::new(p).is_file());
        found
    }

    /// Milestone 432 (tentative number): a tree of more files than mke2fs's default inode count
    /// for its size is made again with an inode count from the tree; a tree that fits is made
    /// once, as before. Without mke2fs (the Mac) it says so.
    #[test]
    fn a_tree_of_many_files_gets_its_inodes() {
        let Some(mke2fs) = tool("mke2fs") else {
            eprintln!("SKIPPED: no mke2fs on this host");
            return;
        };
        let dir = std::env::temp_dir().join(format!("hydo-build-ino-{}", std::process::id()));
        let tree = dir.join("tree");
        fs::create_dir_all(tree.join("d")).unwrap();
        // 16 MiB gives 4096 inodes (one per 4 KiB below 512 MiB): 5000 empty files do not fit
        for i in 0..5000 {
            fs::write(tree.join("d").join(format!("f{i}")), b"").unwrap();
        }
        assert_eq!(entries(&tree).unwrap(), 5002);
        let img = dir.join("t.img");
        let mut tries = Vec::new();
        let make = |n: Option<u64>| {
            tries.push(n);
            truncate_new(&img, 16)?;
            let mut c = Command::new(&mke2fs);
            c.args(mke2fs_args(
                "",
                "0f0e0d0c-0b0a-4908-8706-050403020100",
                "1f0e0d0c-0b0a-4908-8706-050403020100",
                false,
            ));
            if let Some(n) = n {
                c.arg("-N").arg(n.to_string());
            }
            c.arg("-d").arg(&tree).arg(&img).stderr(Stdio::null());
            run_checked(&mut c, "mke2fs")
        };
        with_inodes(make, Some(&tree), &img, 16).unwrap();
        assert_eq!(tries, vec![None, Some(inodes_for(5002))]);
        // a tree that fits: one try, without -N
        let small = dir.join("small");
        fs::create_dir_all(&small).unwrap();
        fs::write(small.join("a"), b"x").unwrap();
        let mut tries = Vec::new();
        let make = |n: Option<u64>| {
            tries.push(n);
            truncate_new(&img, 16)?;
            let mut c = Command::new(&mke2fs);
            c.args(mke2fs_args(
                "",
                "0f0e0d0c-0b0a-4908-8706-050403020100",
                "1f0e0d0c-0b0a-4908-8706-050403020100",
                false,
            ));
            c.arg("-d").arg(&small).arg(&img);
            run_checked(&mut c, "mke2fs")
        };
        with_inodes(make, Some(&small), &img, 16).unwrap();
        assert_eq!(tries, vec![None]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Milestone 422: a service's own file system without lost+found. On a host with e2fsprogs
    /// (the bare-metal machine), an image of `mke2fs_args` gets the edit, and a copy gets
    /// debugfs's `rmdir lost+found`: e2fsck finds nothing to fix in either and reads both as the
    /// same file system (the same counts of files and blocks), the root lists only `.` and `..`,
    /// and the edit made twice gives the same bytes. Without e2fsprogs (the Mac) it says so.
    #[test]
    fn an_own_file_system_has_an_empty_root() {
        let (Some(mke2fs), Some(debugfs), Some(e2fsck)) =
            (tool("mke2fs"), tool("debugfs"), tool("e2fsck"))
        else {
            eprintln!("SKIPPED: no mke2fs, debugfs and e2fsck on this host");
            return;
        };
        let dir = std::env::temp_dir().join(format!("hydo-build-lf-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mine = dir.join("mine.img");
        for gdt in [false, true] {
            truncate_new(&mine, 64).unwrap();
            let mut a = mke2fs_args(
                "",
                "0f0e0d0c-0b0a-4908-8706-050403020100",
                "1f0e0d0c-0b0a-4908-8706-050403020100",
                true,
            );
            if gdt {
                // the uninit_bg group checksums too
                let i = a.iter().position(|x| x.starts_with('^')).unwrap();
                a[i].push_str(",uninit_bg");
            }
            let st = Command::new(&mke2fs).args(&a).arg(&mine).status().unwrap();
            assert!(st.success());
            let theirs = dir.join("theirs.img");
            fs::copy(&mine, &theirs).unwrap();
            remove_lost_found(&mine).unwrap();
            let st = Command::new(&debugfs)
                .args(["-w", "-R", "rmdir lost+found"])
                .arg(&theirs)
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(st.success());
            // e2fsck finds nothing to fix in either (it does not ask for lost+found)
            let fsck = |p: &Path| {
                let o = Command::new(&e2fsck).arg("-fn").arg(p).output().unwrap();
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
                String::from_utf8_lossy(&o.stdout).replace(&p.display().to_string(), "IMG")
            };
            assert_eq!(fsck(&mine), fsck(&theirs), "gdt_csum={gdt}");
            let ls = Command::new(&debugfs)
                .args(["-R", "ls -l /"])
                .arg(&mine)
                .output()
                .unwrap();
            let ls = String::from_utf8_lossy(&ls.stdout).into_owned();
            assert!(!ls.contains("lost+found") && ls.contains(" .."), "{ls}");
            // a pure function of the image: the edit of a second copy gives the same bytes
            let again = dir.join("again.img");
            truncate_new(&again, 64).unwrap();
            let st = Command::new(&mke2fs).args(&a).arg(&again).status().unwrap();
            assert!(st.success());
            remove_lost_found(&again).unwrap();
            zero_times(&again, true).unwrap();
            zero_times(&mine, true).unwrap();
            assert!(fs::read(&again).unwrap() == fs::read(&mine).unwrap());
            // a second edit is refused: there is no lost+found left
            assert!(remove_lost_found(&mine).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// The layout of a disk with two own file systems: p1, p2 over everything after it, the
    /// extended p3 inside p2, and the chain of extended boot records with each file system's
    /// bytes 1 MiB after its record.
    #[test]
    fn volumes_lie_inside_p2() {
        let dir = std::env::temp_dir().join(format!("hydo-build-vol-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mk = |n: &str, mib: u64, b: u8| {
            let p = dir.join(n);
            fs::write(&p, vec![b; (mib << 20) as usize]).unwrap();
            p
        };
        let (root, data) = (mk("r", 1, 1), mk("d", 2, 2));
        let (v1, v2) = (mk("v1", 1, 3), mk("v2", 2, 4));
        let disk = dir.join("disk.img");
        let total = assemble_disk_volumes(
            &disk,
            [(2048, 2048), (4096, 4096)],
            &[(&root, 2048), (&data, 4096)],
            &[(&v1, 1), (&v2, 2)],
            false,
        )
        .unwrap();
        let img = fs::read(&disk).unwrap();
        // Milestone 450 (tentative number): the sparse copy of the x86_64 build, the same bytes
        let sparse = dir.join("sparse.img");
        assemble_disk_volumes(
            &sparse,
            [(2048, 2048), (4096, 4096)],
            &[(&root, 2048), (&data, 4096)],
            &[(&v1, 1), (&v2, 2)],
            true,
        )
        .unwrap();
        assert!(fs::read(&sparse).unwrap() == img);
        assert_eq!(total, 8192 + 2048 + 2048 + 2048 + 4096);
        assert_eq!(img.len() as u64, total * 512);
        let le = |o: usize| u32::from_le_bytes(img[o..o + 4].try_into().unwrap()) as u64;
        let ent = |base: usize, k: usize| {
            let o = base + 0x1BE + 16 * k;
            (img[o + 4], le(o + 8), le(o + 12))
        };
        assert_eq!(ent(0, 0), (0x83, 2048, 2048));
        assert_eq!(ent(0, 1), (0x83, 4096, total - 4096), "p2 runs to the end");
        assert_eq!(ent(0, 2), (0x05, 8192, total - 8192), "p3 inside p2");
        assert_eq!(ent(0, 3), (0, 0, 0));
        // the first record (at the extended partition's start) and the next one
        let e1 = 8192 * 512;
        assert_eq!(&img[e1 + 0x1FE..e1 + 0x200], &[0x55, 0xAA]);
        assert_eq!(ent(e1, 0), (0x83, 2048, 2048));
        assert_eq!(ent(e1, 1), (0x05, 2048 + 2048, 2048 + 4096));
        let e2 = (8192 + 4096) * 512;
        assert_eq!(ent(e2, 0), (0x83, 2048, 4096));
        assert_eq!(ent(e2, 1), (0, 0, 0));
        assert_eq!(img[(8192 + 2048) * 512], 3);
        assert_eq!(img[(8192 + 4096 + 2048) * 512], 4);
        assert_eq!(img[4096 * 512], 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
