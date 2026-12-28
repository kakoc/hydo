//! The test client on a partition of its own (`client.partition: true`, Milestone 409).
//!
//! Without the key every file of the image is in one root file system, so a change of one
//! workload script or of the client program builds the whole image again: the services' images
//! are unpacked, the root is made and its owners are set (Saleor: 25 minutes of each build for
//! the owners of 64,535 files). With the key the files of the test client are in their own
//! small file system, mounted read-only on `/hydo`:
//!
//! - the `hydo/` folder's directories (`workload/`, `checks/`), as `/hydo/<dir>` before;
//! - the test composer's plan (`compose.json`, `compose.list`, `compose.checks`), in
//!   `/hydo/.plan/`, because the plan carries each command's content hash, and the names of the
//!   run's folder that a power cut carries (`carry`, Milestone 528, tentative number);
//! - each `client.files` entry, in `/hydo/.files/<dst>`, with a symbolic link at `<dst>` in the
//!   root (a `dst` under `/hydo/` is the file itself).
//!
//! The root keeps nothing that depends on these files' contents. So the root and the data
//! partitions are a function of the rest of the build's inputs, and a build whose inputs other
//! than the client's files are those of the last build keeps the bytes of the last image up to
//! the client partition and writes only the new client partition after them. The key of those
//! inputs is [`system_key`]; the last build's key, the length of the part it keeps and that
//! part's sha256 are in the build directory (`<out>-system.json`, or `<out>-arm64-system.json`).
//! On x86_64 the record also keeps the SHA-256 state after that part ([`Mid`]), so a quick
//! build of the file the last build wrote reads none of its gigabytes again.
//! A fresh build of the same files gives the same bytes: the client partition is made from its
//! tree alone, always at the end of the image.
//!
//! - x86_64: the client file system is the primary partition 4 (`/dev/vda4`) after everything
//!   else, outside the data partition p2 (which the engines snapshot and carry into a recovery
//!   boot), and the host controller mounts it read-only on `/hydo` at every boot. The root's
//!   `/etc/hydo/client` says so.
//! - arm64: the root is the initramfs, so the client is a second gzip'd cpio archive after the
//!   root's own in the same `.cpio.gz` file (Linux unpacks archives one after the other). An
//!   image whose root is on its disk (`guest.root: disk`) is refused for now.
//!
//! The host reads the plan and the folder's files through `hydo_engine::image::embedded_file`,
//! which looks in the client partition (or the second archive) for a path the root does not
//! have.

use crate::fsx::{self, io_fail, lexists};
use crate::image::{self, MkfsTools};
use crate::pyv;
use crate::{outln, Ctx, Fail, Io, Prepared};
use hydo_manifest::py;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Where the client's file system is mounted, and the device of its partition on x86_64.
pub const MOUNT: &str = "/hydo";
pub const DEVICE: &str = "/dev/vda4";
/// The root's record of the client partition (`partition /dev/vda4` or `initramfs`).
pub const MARK: &str = "etc/hydo/client";
/// The MBR entry of the client partition: the fourth primary entry.
pub const MBR_ENTRY: usize = 0x1BE + 16 * 3;

/// Whether the manifest puts the client on its own partition.
pub fn enabled(m: &Value) -> bool {
    m.get("client").and_then(|c| c.get("partition")) == Some(&Value::Bool(true))
}

/// The `client.files` entries: (resolved source, dst, mode).
fn files(m: &Value, manifest_path: &str) -> Result<Vec<(String, String, Option<u32>)>, Fail> {
    let c = m.get("client");
    let mdir = py::dirname(&py::abspath(manifest_path));
    let mut out = Vec::new();
    for e in pyv::items(pyv::get(c, "files")?, "client.files")? {
        let src = py::str_of(&e["src"]);
        let mut src = crate::x86::expanduser(&src);
        if !src.starts_with('/') {
            src = format!("{}/{}", mdir.trim_end_matches('/'), src);
        }
        let mode = match e.get("mode") {
            Some(v) if !v.is_null() => Some(
                hydo_manifest::composer::py_int(&py::str_of(v), 8).map_err(|_| {
                    Fail::Manifest(format!(
                        "client.files: mode {} is not an octal number",
                        py::repr(v)
                    ))
                })? as u32,
            ),
            _ => None,
        };
        out.push((src, py::str_of(&e["dst"]), mode));
    }
    Ok(out)
}

/// The path inside the client tree (the file system's root, mounted on /hydo) of a
/// `client.files` dst, and whether the root needs a link to it.
fn place(dst: &str) -> (String, bool) {
    match dst.strip_prefix("/hydo/") {
        Some(rest) => (rest.trim_end_matches('/').to_string(), false),
        None => (
            format!(
                ".files/{}",
                dst.trim_start_matches('/').trim_end_matches('/')
            ),
            true,
        ),
    }
}

/// Whether `at` is one of the links that hydo-build makes in the guest's `/bin` for the
/// busybox applets ([`crate::x86::link_applets`]): a link to `busybox` beside it.
fn busybox_applet(r: &Path, at: &Path) -> bool {
    at.parent() == Some(r.join("bin").as_path())
        && std::fs::read_link(at).is_ok_and(|t| t == Path::new("busybox"))
}

/// Milestone 552 (tentative number): where the guest's root has a file at `dst` from, for the
/// message of a `client.files` entry that collides with it: the manifest's `root.text` or
/// `root.files` entry of that path, else hydo's own files of the guest. A service's mount
/// target is never in the guest's root: it is inside the service's own tree.
fn root_source(m: &Value, dst: &str) -> String {
    let want = py::normpath(dst);
    let root = m.get("root");
    if root
        .and_then(|r| r.get("text"))
        .and_then(Value::as_object)
        .is_some_and(|t| t.keys().any(|k| py::normpath(k) == want))
    {
        return format!("from root.text's {dst}");
    }
    let file = root
        .and_then(|r| r.get("files"))
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter().find(|e| {
                e.get("dst")
                    .and_then(Value::as_str)
                    .is_some_and(|d| py::normpath(d) == want)
            })
        });
    if let Some(e) = file {
        return format!(
            "from root.files (src {})",
            e.get("src").and_then(Value::as_str).unwrap_or("?")
        );
    }
    "one of hydo's own files of the guest (its programs, and its links in /bin and /etc)"
        .to_string()
}

/// The client's tree: `c` is the file system's root (mounted on /hydo). With the staged root
/// `r` (a full build), the root gets the mount point, the links of `client.files` and its
/// record [`MARK`]; a build that keeps the last root passes None. `arch` names the record.
pub fn stage_tree(
    m: &Value,
    manifest_path: &str,
    r: Option<&Path>,
    c: &Path,
    arch: &str,
) -> Result<(), Fail> {
    if lexists(c) {
        fsx::force_remove(c)?;
    }
    fsx::makedirs(c)?;
    crate::stage::compose_stage_to(m, c, &c.join(".plan"))?;
    // Milestone 528 (tentative number): the names of the run's folder that a power cut carries
    // depend on the test's files, so they are here, not in the root
    let carry = crate::x86::carry_text(m, manifest_path, arch);
    if !carry.is_empty() {
        fsx::makedirs(&c.join(".plan"))?;
        fsx::write_text(&c.join(".plan/carry"), &carry)?;
    }
    for (src, dst, mode) in files(m, manifest_path)? {
        if !Path::new(&src).exists() && !fsx::is_link(Path::new(&src)) {
            return Err(Fail::Manifest(format!(
                "client.files: {src} does not exist"
            )));
        }
        let (rel, link) = place(&dst);
        let to = c.join(&rel);
        fsx::copy_into(Path::new(&src), &to)?;
        if let Some(md) = mode {
            fsx::chmod(&to, md)?;
        }
        if let (true, Some(r)) = (link, r) {
            let at = crate::x86::under(r, &dst);
            // Milestone 552 (tentative number): a link of the guest's busybox (`/bin/svc`,
            // `/bin/sv` and every other applet that `busybox --list` names) is a convenience
            // for the project's commands, so the client's file takes its place; any other file
            // there is a conflict, and the message names where it comes from
            if busybox_applet(r, &at) {
                fsx::force_remove(&at)?;
            } else if lexists(&at) {
                return Err(Fail::Manifest(format!(
                    "client.files: {dst} is also in the guest's root, {}; give the client's \
                     file another dst",
                    root_source(m, &dst)
                )));
            }
            if let Some(p) = at.parent() {
                fsx::makedirs(p)?;
            }
            std::os::unix::fs::symlink(format!("{MOUNT}/{rel}"), &at)
                .map_err(|e| io_fail("cannot link", &at, e))?;
        }
    }
    if let Some(r) = r {
        fsx::makedirs(&r.join("hydo"))?;
        let mark = if arch == "arm64" {
            "initramfs\n".to_string()
        } else {
            format!("partition {DEVICE}\n")
        };
        fsx::makedirs(&r.join("etc/hydo"))?;
        fsx::write_text(&r.join(MARK), &mark)?;
    }
    // the folder's helpers and the client's programs keep their modes; the times are fixed
    if pyv::get(pyv::section(m, "root")?, "fix_pyc")? != Some(&Value::Bool(false)) {
        crate::pyc::fix_tree(c, fsx::FIXED_MTIME)?;
    }
    fsx::fix_mtimes(c)
}

// ------------------------------------------------------------------ the system's key

fn put(h: &mut Sha256, label: &str, v: &str) {
    h.update(label.as_bytes());
    h.update(b"\0");
    h.update(v.len().to_le_bytes());
    h.update(v.as_bytes());
    h.update(b"\n");
}

/// A file or tree by content: every entry's relative path, kind, mode, owner, size and bytes
/// (a link's target), in sorted order. A missing path is `missing`.
pub fn tree_digest(p: &Path) -> Result<String, Fail> {
    use std::os::unix::fs::MetadataExt;
    let mut h = Sha256::new();
    let mut stack = vec![(p.to_path_buf(), String::new())];
    while let Some((at, rel)) = stack.pop() {
        let Ok(st) = std::fs::symlink_metadata(&at) else {
            put(&mut h, "missing", &rel);
            continue;
        };
        let head = format!("{:o} {}:{} {}", st.mode(), st.uid(), st.gid(), st.len());
        if st.file_type().is_symlink() {
            let t = std::fs::read_link(&at).map_err(|e| io_fail("cannot read", &at, e))?;
            put(&mut h, "link", &format!("{rel} {head} {}", t.display()));
        } else if st.is_dir() {
            put(&mut h, "dir", &format!("{rel} {head}"));
            let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(&at)
                .map_err(|e| io_fail("cannot list", &at, e))?
                .filter_map(Result::ok)
                .map(|e| e.file_name())
                .collect();
            names.sort();
            // a stack: push in reverse so the walk goes in name order
            for n in names.into_iter().rev() {
                let r2 = format!("{rel}/{}", n.to_string_lossy());
                stack.push((at.join(&n), r2));
            }
        } else {
            put(&mut h, "file", &format!("{rel} {head} {}", fsx::sha(&at)?));
        }
    }
    Ok(fsx::hex(&h.finalize()))
}

/// A tool the build may stage or run, by its canonical path and, for a file, its bytes.
fn tool_line(p: &str) -> String {
    let pb = Path::new(p);
    let canon = std::fs::canonicalize(pb).unwrap_or_else(|_| pb.to_path_buf());
    let sha = if canon.is_file() {
        fsx::sha(&canon).unwrap_or_else(|_| "unreadable".into())
    } else if canon.is_dir() {
        "dir".into()
    } else {
        "missing".into()
    };
    format!("{p} -> {} {sha}", canon.display())
}

/// The inputs a build reads tools from: every configured path (each `HYDO_*` input that is set)
/// and the programs a build takes from its build directory when the input is not set.
fn input_paths(ctx: &Ctx, bdir: &Path) -> Vec<String> {
    let i = &ctx.inputs;
    let mut v: Vec<String> = inputs_of(i)
        .iter()
        .filter_map(|x| x.nonempty().map(str::to_string))
        .collect();
    for n in BDIR_PROGRAMS {
        v.push(bdir.join(n).to_string_lossy().into_owned());
    }
    v
}

/// The programs a build takes from its build directory by default.
const BDIR_PROGRAMS: &[&str] = &[
    "hvx_seedrng",
    "hydo_fc",
    "hydo_fc-arm64",
    "hydo-agent",
    "hydo-agent-arm64",
    "hydo-world",
    "hydo-world-tls",
    "hydo-world-arm64",
    "hydo-world-tls-arm64",
    "hydo-read",
    "hydo-read-arm64",
    "hydo-sql",
    "hydo-sql-arm64",
    "hydo-drive",
    "hydo-drive-arm64",
    "hydo-clock",
    "hydo-clock-words",
];

/// Every input of the build configuration (the test `every_input_is_in_the_key` keeps the list
/// whole).
pub fn inputs_of(i: &hydo_config::build::Build) -> Vec<&hydo_config::build::Input> {
    vec![
        &i.busybox,
        &i.busybox_arm64,
        &i.seedrng,
        &i.seedrng_arm64,
        &i.mke2fs,
        &i.faketime,
        &i.iproute2,
        &i.iptables,
        &i.modroot,
        &i.fcbin,
        &i.fcbin_arm64,
        &i.worldbin,
        &i.worldbin_arm64,
        &i.worldbin_tls,
        &i.worldbin_tls_arm64,
        &i.clockbin,
        &i.clockbin_words,
        &i.read_bin,
        &i.read_bin_arm64,
        &i.sql_bin,
        &i.sql_bin_arm64,
        &i.drive_bin,
        &i.drive_bin_arm64,
        &i.agent_bin,
        &i.agent_bin_arm64,
        &i.arm64_store,
        &i.tc_arm64,
        &i.debugfs,
    ]
}

/// The key of everything the image's root and data partitions are made from: this program, the
/// build's configuration and tools, the manifest without the client's files, the Nix closures
/// (`closures`, store paths named by their content), `root.files` by content, the services'
/// images by digest, and the tools the build already chose (`tools`). Two builds with one key
/// make the same partitions; the key leaves out only what goes on the client partition (the
/// folder's files, the plan, `client.files`' contents).
#[allow(clippy::too_many_arguments)]
pub fn system_key(
    ctx: &Ctx,
    p: &Prepared,
    manifest_path: &str,
    arch: &str,
    out: &str,
    bdir: &Path,
    closures: &str,
    tools: &[&str],
) -> Result<String, Fail> {
    let mut h = Sha256::new();
    put(&mut h, "key", "hydo-build system key 1");
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| fsx::sha(&e).ok())
        .unwrap_or_else(|| "unknown".into());
    put(&mut h, "exe", &exe);
    put(&mut h, "version", hydo_image::hydo_version());
    put(&mut h, "arch", arch);
    put(&mut h, "out", out);
    put(&mut h, "release", &format!("{:?}", ctx.release));
    put(&mut h, "inputs", &format!("{:?}", ctx.inputs));
    put(&mut h, "onboard", &ctx.onboard.display().to_string());
    for t in tools
        .iter()
        .map(|s| s.to_string())
        .chain(input_paths(ctx, bdir))
    {
        put(&mut h, "tool", &tool_line(&t));
    }
    let hist = ctx.onboard.join("..").join("history").join("hydo_hist.sh");
    put(&mut h, "hist", &tool_line(&hist.to_string_lossy()));
    put(&mut h, "closures", closures);
    put(
        &mut h,
        "nix-store",
        &format!("{:?}", crate::x86::which("nix-store")),
    );
    let mf = Path::new(manifest_path);
    let mfile = if mf.is_dir() {
        mf.join("hydo.yaml")
    } else {
        mf.to_path_buf()
    };
    put(&mut h, "manifest", &fsx::sha(&mfile)?);
    // the manifest as the build holds it, without the test composer's plan (it goes on the
    // client partition) but with the plan's parameters, which manifest.sh carries
    let mut m = p.data.clone();
    let compose = m.as_object_mut().and_then(|o| o.remove("_compose"));
    // the folder's commands and checks (with each command's content hash) are the plan's,
    // which is on the client partition
    if let Some(t) = m.get_mut("test").and_then(Value::as_object_mut) {
        t.remove("commands");
        t.remove("checks");
    }
    put(&mut h, "data", &crate::pyjson::dumps_compact_sorted(&m));
    let cp = compose
        .as_ref()
        .filter(|c| py::truthy(c))
        .map(|c| crate::pyjson::dumps_compact_sorted(&c["params"]));
    put(&mut h, "compose-params", &format!("{cp:?}"));
    put(&mut h, "order", &format!("{:?}", p.loaded.service_order));
    put(&mut h, "params", &format!("{:?}", p.loaded.params));
    // the guest programs the root carries because a command or a folder file names them
    let d = &p.data;
    put(
        &mut h,
        "uses",
        &format!(
            "{} {} {} {}",
            crate::x86::uses_readers(d)?,
            crate::x86::uses_sql(d)?,
            crate::x86::uses_drive(d)?,
            crate::x86::uses_own_clock(d)
        ),
    );
    let rootsec = pyv::section(d, "root")?;
    let mdir = py::dirname(&py::abspath(manifest_path));
    for e in pyv::items(pyv::get(rootsec, "files")?, "root.files")? {
        let mut src = crate::x86::expanduser(&py::str_of(&e["src"]));
        if !src.starts_with('/') {
            src = format!("{}/{}", mdir.trim_end_matches('/'), src);
        }
        put(
            &mut h,
            "root.files",
            &format!(
                "{src} {} {}",
                crate::pyjson::dumps_compact_sorted(&e),
                tree_digest(Path::new(&src))?
            ),
        );
    }
    for o in &p.oci {
        put(
            &mut h,
            "oci",
            &format!(
                "{} {} {:?} {} {} {:?} {} {} {:?} {:?} {:?} {} {} {} {}",
                o.svc,
                o.service,
                o.version,
                o.versioned,
                o.path,
                o.img.manifest_digest,
                o.img.config_digest,
                crate::pyjson::dumps_compact_sorted(&o.img.config),
                o.img.layers,
                o.img.ref_names,
                o.env,
                o.final_cmd,
                o.workdir,
                o.user,
                o.writable
            ),
        );
        // Milestone 434: only a service with the keys adds them, so other keys stay the same
        if o.overlay {
            put(&mut h, "oci-overlay", &o.svc);
        }
        if !o.drop.is_empty() {
            put(&mut h, "oci-drop", &o.drop.join("\n"));
        }
        for mt in &o.mounts {
            put(&mut h, "oci-mount", &mt.key_text());
        }
    }
    Ok(fsx::hex(&h.finalize()))
}

// ------------------------------------------------------------------ the record of the last build

/// `<out>-system.json` (x86_64) or `<out>-arm64-system.json` in the build directory.
pub fn record_path(bdir: &Path, out: &str, arch: &str) -> PathBuf {
    if arch == "arm64" {
        bdir.join(format!("{out}-arm64-system.json"))
    } else {
        bdir.join(format!("{out}-system.json"))
    }
}

/// What a build that keeps the last image's system part needs from the last build.
pub struct Last {
    /// The bytes of the image before the client's part.
    pub prefix: u64,
    pub prefix_sha256: String,
    /// The other files' sha256 lines the last build printed (x86_64: the root and data file
    /// systems; arm64: the data disk), as (file name, sha256).
    pub shas: Vec<(String, String)>,
    /// x86_64: the SHA-256 state of the disk's bytes before the client partition, with the
    /// client's MBR entry of `mib` MiB, and the disk file as the last build left it.
    pub mid: Option<Mid>,
}

/// The SHA-256 state after the disk's bytes before the client partition (with its MBR entry
/// for a client of `mib` MiB), and the disk file's identity when the build wrote it: its
/// device, inode, size and change and modification times. A quick build of a client of the
/// same size on that same file reads none of the system part; any other file is read whole and
/// checked against the record's sha256.
#[derive(Clone, Debug, PartialEq)]
pub struct Mid {
    pub mib: u64,
    pub state: [u32; 8],
    pub file: String,
}

/// The identity of a file as [`Mid`] keeps it.
fn file_id(p: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p).ok()?;
    Some(format!(
        "{}:{}:{}:{}.{}:{}.{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    ))
}

/// SHA-256 in two parts: the state after a prefix of whole 64-byte blocks, then the rest.
const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn blocks(state: &mut [u32; 8], b: &[u8]) {
    crate::sha::compress256(state, b);
}

/// The sha256 of `prefix_len` bytes whose state is `state` followed by `tail`.
fn finish(mut state: [u32; 8], prefix_len: u64, tail: &[u8]) -> String {
    let full = tail.len() / 64 * 64;
    blocks(&mut state, &tail[..full]);
    let mut last = tail[full..].to_vec();
    let bits = (prefix_len + tail.len() as u64) * 8;
    last.push(0x80);
    while last.len() % 64 != 56 {
        last.push(0);
    }
    last.extend_from_slice(&bits.to_be_bytes());
    blocks(&mut state, &last);
    state.iter().map(|w| format!("{w:08x}")).collect()
}

fn state_hex(s: &[u32; 8]) -> String {
    s.iter().map(|w| format!("{w:08x}")).collect()
}

fn state_of(h: &str) -> Option<[u32; 8]> {
    let mut s = [0u32; 8];
    if h.len() != 64 {
        return None;
    }
    for (i, w) in s.iter_mut().enumerate() {
        *w = u32::from_str_radix(h.get(i * 8..i * 8 + 8)?, 16).ok()?;
    }
    Some(s)
}

/// The last build's record when it has `key` and its image is still there.
pub fn last(bdir: &Path, out: &str, arch: &str, key: &str, image: &Path) -> Option<Last> {
    let t = std::fs::read_to_string(record_path(bdir, out, arch)).ok()?;
    let v: Value = serde_json::from_str(&t).ok()?;
    if v["key"].as_str() != Some(key) || !image.is_file() {
        return None;
    }
    let prefix = v["prefix"].as_u64()?;
    if std::fs::metadata(image).ok()?.len() < prefix {
        return None;
    }
    let shas = v["shas"]
        .as_array()?
        .iter()
        .filter_map(|x| Some((x[0].as_str()?.to_string(), x[1].as_str()?.to_string())))
        .collect();
    let mid = (|| {
        let m = &v["mid"];
        Some(Mid {
            mib: m["mib"].as_u64()?,
            state: state_of(m["state"].as_str()?)?,
            file: m["file"].as_str()?.to_string(),
        })
    })();
    Some(Last {
        prefix,
        prefix_sha256: v["prefix_sha256"].as_str()?.to_string(),
        shas,
        mid,
    })
}

/// Write the record of a build that made the whole image.
pub fn write_record(
    bdir: &Path,
    out: &str,
    arch: &str,
    key: &str,
    last: &Last,
) -> Result<(), Fail> {
    let v = json!({
        "about": "hydo build: the key of the image's system part (all but the client partition, client.partition: true), and the bytes a build with the same key keeps",
        "key": key,
        "prefix": last.prefix,
        "prefix_sha256": last.prefix_sha256,
        "shas": last.shas.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
        "mid": last.mid.as_ref().map(|m| json!({"mib": m.mib, "state": state_hex(&m.state), "file": m.file})),
    });
    fsx::write_text(
        &record_path(bdir, out, arch),
        &(serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"),
    )
}

/// Remove a record (a build without the key, or one whose image is not kept).
pub fn remove_record(bdir: &Path, out: &str, arch: &str) {
    let _ = std::fs::remove_file(record_path(bdir, out, arch));
}

// ------------------------------------------------------------------ x86_64: partition 4

/// The client partition's size in MiB: 1.3 times the tree, in steps of 16 MiB, at least 16 (the
/// size of the fingerprint epochs before 12, [`hydo_image::EpochDefaults::client_fit`]).
pub fn client_mib(c: &Path) -> Result<u64, Fail> {
    let du = crate::x86::run_ok(std::process::Command::new("du").arg("-sm").arg(c), "du -sm")?;
    let used: u64 = String::from_utf8_lossy(&du.stdout)
        .split_whitespace()
        .next()
        .and_then(|x| x.parse().ok())
        .ok_or_else(|| Fail::Exit("hydo-build: du -sm printed no size".into()))?;
    Ok(16.max((used * 13 / 10).div_ceil(16) * 16))
}

/// The file system's block size (`mke2fs -b 4096`).
const BLOCK: u64 = 4096;

/// What a tree needs of a client file system: its data blocks (files, folders, long links) and
/// its entries (files and folders).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeNeed {
    pub blocks: u64,
    pub entries: u64,
}

/// The blocks and entries of the tree `c`, by its files' own sizes (not `du`, whose blocks on a
/// compressing file system are fewer than the bytes).
pub fn tree_need(c: &Path) -> Result<TreeNeed, Fail> {
    let mut n = TreeNeed {
        blocks: 0,
        entries: 1,
    };
    for w in fsx::walk(c)? {
        // a folder's names: 8 bytes and the name rounded up to 4 each (ext4's dirent)
        let names: u64 = w
            .dirs
            .iter()
            .chain(w.files.iter())
            .map(|x| 8 + (x.len() as u64).div_ceil(4) * 4)
            .sum::<u64>()
            + 24;
        n.blocks += names.div_ceil(BLOCK).max(1);
        n.entries += (w.dirs.len() + w.files.len()) as u64;
        for f in &w.files {
            let p = w.dir.join(f);
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            let len = md.len();
            n.blocks += if md.file_type().is_symlink() {
                // a link of up to 59 bytes lives in its inode
                u64::from(len > 59)
            } else {
                // and an extent block for each 128 MiB (a block group's worth) of a large file
                len.div_ceil(BLOCK) + len.div_ceil(128 << 20).saturating_sub(1)
            };
        }
    }
    Ok(n)
}

/// The journal of an ext4 file system of `blocks` blocks of 4 KiB, as e2fsprogs 1.47 sizes it
/// (`ext2fs_default_journal_size`): `mke2fs -t ext4` gives the client file system a journal.
fn journal_blocks(blocks: u64) -> u64 {
    match blocks {
        0..2048 => 0,
        2048..32768 => 1024,
        32768..262144 => 4096,
        262144..524288 => 8192,
        524288..4194304 => 16384,
        4194304..8388608 => 32768,
        8388608..16777216 => 65536,
        16777216..33554432 => 131072,
        _ => 262144,
    }
}

/// The blocks that a client file system of `mib` MiB leaves for a tree with `entries` files and
/// folders: all but the journal ([`journal_blocks`]), the inode tables (256 bytes per inode; one
/// inode per 4 KiB below 512 MiB and per 16 KiB from it, mke2fs.conf's `small` and default
/// types, or [`crate::image`]'s count for a tree of many files), and each block group's
/// superblock, descriptors and bitmaps.
pub fn client_room(mib: u64, entries: u64) -> u64 {
    let blocks = mib * (1 << 20) / BLOCK;
    let ratio = if mib < 512 { 4096 } else { 16384 };
    let default_inodes = mib * (1 << 20) / ratio;
    let inodes = if entries > default_inodes {
        crate::image::inodes_for(entries)
    } else {
        default_inodes
    };
    let groups = blocks.div_ceil(32768);
    blocks
        .saturating_sub(journal_blocks(blocks))
        .saturating_sub(inodes * 256 / BLOCK)
        .saturating_sub(groups * 8 + 4)
}

/// Milestone 556 (tentative number): the client partition's size in MiB from the file system's
/// own room ([`client_room`]): the smallest size in steps of 16 MiB, at least 16, whose room
/// holds the tree's blocks ([`tree_need`]), a tenth more, and 1 MiB. The size of 1.3 times the
/// tree ([`client_mib`]) counted no journal: a file system of 16 MiB keeps 4 MiB of journal and
/// 1 MiB of inodes, and holds a file of at most 10.75 MiB, so a static Go client of 12 MiB
/// (bug campaign Z's KurrentDB client) failed the build with "the partition of 16 MiB is too
/// small for its tree".
pub fn client_fit_mib(need: TreeNeed) -> u64 {
    let want = need.blocks + need.blocks / 10 + 256;
    let mut mib = 16;
    while client_room(mib, need.entries) < want {
        mib += 16;
    }
    mib
}

/// The client file system `<out>-client.img` of the tree `c` (its owners and times as the
/// root's).
///
/// Milestone 556 (tentative number): an image of the fingerprint epoch 12
/// ([`hydo_image::EpochDefaults::client_fit`]) has the size of [`client_fit_mib`]. An image of an
/// earlier epoch keeps the size of [`client_mib`], so every image that built keeps its bytes;
/// when its tree does not fit there, the file system is made again at [`client_fit_mib`]'s size
/// (such a build failed before).
pub fn mkfs_client(
    ctx: &Ctx,
    mk: &MkfsTools,
    name: &str,
    c: &Path,
    img: &Path,
) -> Result<u64, Fail> {
    let fit = client_fit_mib(tree_need(c)?);
    let first = if hydo_image::defaults(hydo_image::EPOCH, "x86_64").client_fit {
        fit
    } else {
        client_mib(c)?
    };
    let make = |mib: u64| {
        image::mkfs(
            ctx,
            mk,
            img,
            mib,
            &image::uuid_from(name, "client"),
            &image::uuid_from(name, "client-hash"),
            Some(c),
            false,
        )
    };
    let mib = match make(first) {
        Ok(()) => first,
        Err(Fail::Exit(m)) if fit > first => {
            eprintln!(
                "hydo-build: the client partition of {first} MiB (1.3 times its tree) cannot hold \
                 its tree ({m}); made again at {fit} MiB, the size that counts the file system's \
                 journal and inodes"
            );
            make(fit)?;
            fit
        }
        Err(e) => return Err(e),
    };
    image::zero_times(img, false)?;
    Ok(mib)
}

/// The MBR entry of the client partition at `lba`, `n` sectors.
fn entry(lba: u64, n: u64) -> Result<[u8; 16], Fail> {
    let u = |v: u64| {
        u32::try_from(v).map_err(|_| Fail::Exit("hydo-build: the disk is too large".into()))
    };
    let mut e = [0u8; 16];
    e[1..4].copy_from_slice(b"\xfe\xff\xff");
    e[4] = 0x83;
    e[5..8].copy_from_slice(b"\xfe\xff\xff");
    e[8..12].copy_from_slice(&u(lba)?.to_le_bytes());
    e[12..16].copy_from_slice(&u(n)?.to_le_bytes());
    Ok(e)
}

/// The sha256 of the disk's part before the client partition, without the client's MBR entry.
fn prefix_hasher() -> crate::sha::Sha {
    crate::sha::Sha::new()
}

fn feed_prefix(h: &mut crate::sha::Sha, at: u64, b: &[u8]) {
    // the client's entry (bytes MBR_ENTRY..MBR_ENTRY+16 of the disk) is left out
    let (lo, hi) = (MBR_ENTRY as u64, MBR_ENTRY as u64 + 16);
    let end = at + b.len() as u64;
    if end <= lo || at >= hi {
        h.update(b);
        return;
    }
    let a = lo.saturating_sub(at) as usize;
    let z = (hi.min(end) - at) as usize;
    h.update(&b[..a]);
    h.update(&b[z..]);
}

/// A full build's end: the client file system appended to the assembled `disk` as partition 4.
/// Returns the record of the part before it, and the whole disk's sha256 (Milestone 450,
/// tentative number: from the SHA-256 state of the part before the client, as the quick build
/// makes it, so the disk is not read a second time for its hash).
pub fn append_x86(disk: &Path, client: &Path, mib: u64) -> Result<(Last, String), Fail> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(disk)
        .map_err(|e| io_fail("cannot open", disk, e))?;
    let prefix = f
        .metadata()
        .map_err(|e| io_fail("cannot stat", disk, e))?
        .len();
    check_size(prefix + (mib << 20))?;
    let e = entry(prefix / 512, mib * 2048)?;
    // Milestone 450 (tentative number): the two hashes of the part before the client (without
    // and with the client's MBR entry) run in two threads while this one reads
    type Chunk = (u64, std::sync::Arc<Vec<u8>>);
    let (h, state) = std::thread::scope(|sc| -> Result<(crate::sha::Sha, [u32; 8]), Fail> {
        let (ta, ra) = std::sync::mpsc::sync_channel::<Chunk>(8);
        let (tb, rb) = std::sync::mpsc::sync_channel::<Chunk>(8);
        let ja = sc.spawn(move || {
            let mut h = prefix_hasher();
            for (at, b) in ra {
                feed_prefix(&mut h, at, &b);
            }
            h
        });
        let jb = sc.spawn(move || {
            let mut state = H0;
            for (_, b) in rb {
                blocks(&mut state, &b);
            }
            state
        });
        let mut at = 0u64;
        let read = (|| -> Result<(), Fail> {
            while at < prefix {
                let n = (1u64 << 20).min(prefix - at) as usize;
                let mut buf = vec![0u8; n];
                f.read_exact(&mut buf)
                    .map_err(|e| io_fail("cannot read", disk, e))?;
                let b = std::sync::Arc::new(buf);
                let with = if at == 0 {
                    let mut m = (*b).clone();
                    m[MBR_ENTRY..MBR_ENTRY + 16].copy_from_slice(&e);
                    std::sync::Arc::new(m)
                } else {
                    b.clone()
                };
                if ta.send((at, b)).is_err() || tb.send((at, with)).is_err() {
                    return Err(Fail::Crash("a hash thread of the disk ended".into()));
                }
                at += n as u64;
            }
            Ok(())
        })();
        drop(ta);
        drop(tb);
        let h = ja
            .join()
            .map_err(|_| Fail::Crash("a hash thread of the disk failed".into()))?;
        let state = jb
            .join()
            .map_err(|_| Fail::Crash("a hash thread of the disk failed".into()))?;
        read.map(|()| (h, state))
    })?;
    f.seek(SeekFrom::Start(MBR_ENTRY as u64))
        .and_then(|_| f.write_all(&e))
        .map_err(|e| io_fail("cannot write", disk, e))?;
    f.seek(SeekFrom::Start(prefix))
        .map_err(|e| io_fail("cannot seek", disk, e))?;
    let mut c = std::fs::read(client).map_err(|er| io_fail("cannot read", client, er))?;
    let size = mib << 20;
    if c.len() as u64 > size {
        return Err(Fail::Crash(format!(
            "{}: larger than its partition",
            client.display()
        )));
    }
    f.write_all(&c)
        .map_err(|er| io_fail("cannot copy into", disk, er))?;
    f.set_len(prefix + size)
        .map_err(|e| io_fail("cannot size", disk, e))?;
    drop(f);
    // the file system's own size is the partition's; a shorter file ends in zeros
    c.resize(size as usize, 0);
    let sha = finish(state, prefix, &c);
    Ok((
        Last {
            prefix,
            prefix_sha256: h.hex(),
            shas: Vec::new(),
            mid: file_id(disk).map(|file| Mid { mib, state, file }),
        },
        sha,
    ))
}

/// Milestone 450 (tentative number): the record of the part before the client partition, from
/// the disk's bytes as [`image::assemble_disk_observed`] writes them: the sha256 without the
/// client's MBR entry ...
pub struct PrefixSha(crate::sha::Sha);

impl image::DiskObserver for PrefixSha {
    fn feed(&mut self, at: u64, b: &[u8]) {
        feed_prefix(&mut self.0, at, b);
    }
    fn finish(self: Box<Self>) -> Vec<String> {
        vec![self.0.hex()]
    }
}

/// ... and the SHA-256 state with the client's MBR entry `entry` (in a second thread).
pub struct MidState {
    entry: [u8; 16],
    state: [u32; 8],
    carry: Vec<u8>,
}

impl image::DiskObserver for MidState {
    fn feed(&mut self, at: u64, b: &[u8]) {
        let mut v = std::mem::take(&mut self.carry);
        v.extend_from_slice(b);
        let lo = MBR_ENTRY as u64;
        let start = at - (v.len() - b.len()) as u64;
        if start <= lo && lo + 16 <= start + v.len() as u64 {
            let i = (lo - start) as usize;
            v[i..i + 16].copy_from_slice(&self.entry);
        }
        let full = v.len() / 64 * 64;
        blocks(&mut self.state, &v[..full]);
        self.carry = v[full..].to_vec();
    }
    fn finish(self: Box<Self>) -> Vec<String> {
        vec![state_hex(&self.state), self.carry.len().to_string()]
    }
}

/// The two observers of a disk whose part before the client ends at byte `prefix`, for a
/// client of `mib` MiB.
pub fn prefix_observers(prefix: u64, mib: u64) -> Result<Vec<Box<dyn image::DiskObserver>>, Fail> {
    check_size(prefix + (mib << 20))?;
    let e = entry(prefix / 512, mib * 2048)?;
    Ok(vec![
        Box::new(PrefixSha(prefix_hasher())),
        Box::new(MidState {
            entry: e,
            state: H0,
            carry: Vec::new(),
        }),
    ])
}

/// [`append_x86`] after [`prefix_observers`] read the part before the client (Milestone 450,
/// tentative number): the disk is not read again. `outs` are the two observers' results.
pub fn append_x86_observed(
    disk: &Path,
    client: &Path,
    mib: u64,
    outs: &[Vec<String>],
) -> Result<(Last, String), Fail> {
    let bad = || Fail::Crash("the disk's hash threads gave no result".into());
    let prefix_sha256 = outs
        .first()
        .and_then(|o| o.first())
        .ok_or_else(bad)?
        .clone();
    let mid = outs.get(1).ok_or_else(bad)?;
    let state = mid.first().and_then(|h| state_of(h)).ok_or_else(bad)?;
    if mid.get(1).map(String::as_str) != Some("0") {
        return Err(Fail::Crash(
            "the disk's part before the client is not whole 64-byte blocks".into(),
        ));
    }
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(disk)
        .map_err(|e| io_fail("cannot open", disk, e))?;
    let prefix = f
        .metadata()
        .map_err(|e| io_fail("cannot stat", disk, e))?
        .len();
    check_size(prefix + (mib << 20))?;
    let e = entry(prefix / 512, mib * 2048)?;
    f.seek(SeekFrom::Start(MBR_ENTRY as u64))
        .and_then(|_| f.write_all(&e))
        .map_err(|e| io_fail("cannot write", disk, e))?;
    f.seek(SeekFrom::Start(prefix))
        .map_err(|e| io_fail("cannot seek", disk, e))?;
    let mut c = std::fs::read(client).map_err(|er| io_fail("cannot read", client, er))?;
    let size = mib << 20;
    if c.len() as u64 > size {
        return Err(Fail::Crash(format!(
            "{}: larger than its partition",
            client.display()
        )));
    }
    f.write_all(&c)
        .map_err(|er| io_fail("cannot copy into", disk, er))?;
    f.set_len(prefix + size)
        .map_err(|e| io_fail("cannot size", disk, e))?;
    drop(f);
    c.resize(size as usize, 0);
    let sha = finish(state, prefix, &c);
    Ok((
        Last {
            prefix,
            prefix_sha256,
            shas: Vec::new(),
            mid: file_id(disk).map(|file| Mid { mib, state, file }),
        },
        sha,
    ))
}

fn check_size(total: u64) -> Result<(), Fail> {
    if total > image::disk_max_bytes() {
        return Err(Fail::Exit(format!(
            "hydo-build: the disk with the client partition is {} MiB, more than the {} MiB an \
             engine maps; make data.size_mib or the services' images smaller",
            total >> 20,
            image::disk_max_bytes() >> 20
        )));
    }
    Ok(())
}

/// A quick build's image: the last image's bytes before its client partition stay where they
/// are; the client's MBR entry and the new client file system are written after them (as a full
/// build rewrites the image file in place too). The system part is read whole and checked
/// against the record's sha256 unless the file is the one the last build left, with a client
/// of the same size ([`Mid`]). Returns the new image's sha256, the record of its system part and
/// whether the system part was read,
/// or None when the last image is not the one the record names: the image is then left as it
/// was, and the caller builds the whole image.
pub fn replace_x86(
    disk: &Path,
    last: &Last,
    client: &Path,
    mib: u64,
) -> Result<Option<(String, Last, bool)>, Fail> {
    check_size(last.prefix + (mib << 20))?;
    let e = entry(last.prefix / 512, mib * 2048)?;
    let kept = last
        .mid
        .as_ref()
        .filter(|m| m.mib == mib && file_id(disk).as_deref() == Some(m.file.as_str()))
        .map(|m| m.state);
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(disk)
        .map_err(|e| io_fail("cannot open", disk, e))?;
    let state = match kept {
        Some(st) => st,
        None => {
            let mut check = prefix_hasher();
            let mut state = H0;
            let mut buf = vec![0u8; 4 << 20];
            let mut at = 0u64;
            while at < last.prefix {
                let n = (buf.len() as u64).min(last.prefix - at) as usize;
                f.read_exact(&mut buf[..n])
                    .map_err(|er| io_fail("cannot read", disk, er))?;
                feed_prefix(&mut check, at, &buf[..n]);
                if at == 0 {
                    buf[MBR_ENTRY..MBR_ENTRY + 16].copy_from_slice(&e);
                }
                blocks(&mut state, &buf[..n]);
                at += n as u64;
            }
            if fsx::hex(&check.finalize()) != last.prefix_sha256 {
                return Ok(None);
            }
            state
        }
    };
    let size = mib << 20;
    let mut c = std::fs::read(client).map_err(|er| io_fail("cannot read", client, er))?;
    if c.len() as u64 > size {
        return Err(Fail::Crash(format!(
            "{}: larger than its partition",
            client.display()
        )));
    }
    let written = c.len();
    // the file system's own size is the partition's; a shorter file ends in zeros
    c.resize(size as usize, 0);
    let sha = finish(state, last.prefix, &c);
    let w = (|| -> std::io::Result<()> {
        f.seek(SeekFrom::Start(MBR_ENTRY as u64))?;
        f.write_all(&e)?;
        f.set_len(last.prefix)?;
        f.seek(SeekFrom::Start(last.prefix))?;
        f.write_all(&c[..written])?;
        f.set_len(last.prefix + size)?;
        f.flush()
    })();
    w.map_err(|er| io_fail("cannot write", disk, er))?;
    drop(f);
    let next = Last {
        prefix: last.prefix,
        prefix_sha256: last.prefix_sha256.clone(),
        shas: last.shas.clone(),
        mid: file_id(disk).map(|file| Mid { mib, state, file }),
    };
    Ok(Some((sha, next, kept.is_none())))
}

// ------------------------------------------------------------------ arm64: a second archive

/// The client's archive: the tree `c` as `hydo/...` in a gzip'd newc cpio of its own, compressed
/// as `gz` (the root's archive's compression). `wrap` is a scratch folder of the build directory,
/// removed afterwards (with the tree).
pub fn client_archive(
    c: &Path,
    wrap: &Path,
    links: bool,
    gz: crate::cpio::Gzip,
) -> Result<Vec<u8>, Fail> {
    if lexists(wrap) {
        fsx::force_remove(wrap)?;
    }
    fsx::makedirs(wrap)?;
    let res = (|| -> Result<Vec<u8>, Fail> {
        let w = wrap.join("tree");
        fsx::makedirs(&w)?;
        std::fs::rename(c, w.join("hydo")).map_err(|e| io_fail("cannot move", c, e))?;
        fsx::fix_mtimes(&w)?;
        let out = wrap.join("client.cpio.gz");
        crate::cpio::write_cpio_gz_as(&w, &out, fsx::FIXED_MTIME as u64, None, true, links, gz)?;
        std::fs::read(&out).map_err(|e| io_fail("cannot read", &out, e))
    })();
    let _ = fsx::force_remove(wrap);
    res
}

/// A full arm64 build's end: the client's archive appended to the root's `cpio`. Returns the
/// record of the root's part.
pub fn append_arm64(cpio: &Path, archive: &[u8]) -> Result<Last, Fail> {
    let root = std::fs::read(cpio).map_err(|e| io_fail("cannot read", cpio, e))?;
    let sha = fsx::hex(&Sha256::digest(&root));
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(cpio)
        .map_err(|e| io_fail("cannot open", cpio, e))?;
    f.write_all(archive)
        .map_err(|e| io_fail("cannot write", cpio, e))?;
    Ok(Last {
        prefix: root.len() as u64,
        prefix_sha256: sha,
        shas: Vec::new(),
        mid: None,
    })
}

/// A quick arm64 build's image: the last root archive (checked against the record) and the new
/// client archive, moved over `cpio`. None when the last image is not the record's.
pub fn replace_arm64(cpio: &Path, last: &Last, archive: &[u8]) -> Result<Option<String>, Fail> {
    let mut fi = std::fs::File::open(cpio).map_err(|e| io_fail("cannot read", cpio, e))?;
    let mut root = vec![0u8; last.prefix as usize];
    fi.read_exact(&mut root)
        .map_err(|e| io_fail("cannot read", cpio, e))?;
    if fsx::hex(&Sha256::digest(&root)) != last.prefix_sha256 {
        return Ok(None);
    }
    let tmp = cpio.with_file_name(format!("{}.new", fsx::basename_str(cpio)));
    let mut whole = Sha256::new();
    whole.update(&root);
    whole.update(archive);
    let w = (|| -> std::io::Result<()> {
        let mut fo = std::fs::File::create(&tmp)?;
        fo.write_all(&root)?;
        fo.write_all(archive)?;
        fo.flush()
    })();
    if let Err(e) = w {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_fail("cannot write", &tmp, e));
    }
    std::fs::rename(&tmp, cpio).map_err(|e| io_fail("cannot replace", cpio, e))?;
    Ok(Some(fsx::hex(&whole.finalize())))
}

/// The line a quick build prints first.
pub fn reuse_line(io: &mut Io, image: &Path, what: &str) {
    outln(
        io,
        &format!(
            "hydo-build: client.partition: only the client's files changed since the last build \
             of {}: {what} kept byte for byte, the client partition written new (hydo build \
             --full builds every part)",
            image.display()
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every input of the build configuration is in the key's list: a new `HYDO_*` input must
    /// be added to [`inputs_of`], or a change of its file would keep a stale root.
    #[test]
    fn every_input_is_in_the_key() {
        let b = hydo_config::build::Build::default();
        let n = format!("{b:?}").matches("Input {").count();
        assert_eq!(inputs_of(&b).len(), n);
    }

    /// The client's MBR entry is left out of the prefix's digest, whatever the read's bounds.
    #[test]
    fn the_prefix_digest_skips_the_client_entry() {
        let mut a = vec![7u8; 4096];
        let mut b = a.clone();
        b[MBR_ENTRY..MBR_ENTRY + 16].fill(9);
        a[100] = 1;
        b[100] = 1;
        let whole = |x: &[u8], step: usize| {
            let mut h = prefix_hasher();
            let mut at = 0;
            while at < x.len() {
                let n = step.min(x.len() - at);
                feed_prefix(&mut h, at as u64, &x[at..at + n]);
                at += n;
            }
            fsx::hex(&h.finalize())
        };
        assert_eq!(whole(&a, 4096), whole(&b, 4096));
        assert_eq!(whole(&a, 7), whole(&b, 4096));
        assert_eq!(whole(&a, 1), whole(&b, 13));
        a[MBR_ENTRY + 16] = 0;
        assert_ne!(whole(&a, 4096), whole(&b, 4096));
    }

    /// The sha256 from a kept state and the rest is the sha256 of the whole.
    /// Milestone 450 (tentative number): appending the client gives the whole disk's sha256
    /// from its state (no second read), the same as hashing the file, and the prefix records of
    /// the two hash threads are those of one pass.
    #[test]
    fn the_appended_disk_hashes_as_its_file() {
        let d = std::env::temp_dir().join(format!("hydo-append-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let disk = d.join("disk.img");
        let client = d.join("client.img");
        // a prefix of 3 MiB and a bit (whole sectors), with data in its first and last MiB
        let mut pre: Vec<u8> = vec![0u8; (3 << 20) + 4096];
        for (i, b) in pre.iter_mut().enumerate().take(5000) {
            *b = (i % 251) as u8;
        }
        let n = pre.len();
        pre[n - 10] = 9;
        std::fs::write(&disk, &pre).unwrap();
        std::fs::write(&client, b"client bytes").unwrap();
        let (last, sha) = append_x86(&disk, &client, 1).unwrap();
        assert_eq!(sha, fsx::sha(&disk).unwrap());
        let mut check = prefix_hasher();
        feed_prefix(&mut check, 0, &pre);
        assert_eq!(last.prefix_sha256, fsx::hex(&check.finalize()));
        assert_eq!(last.prefix, n as u64);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 450 (tentative number): the disk assembled in one pass with the observers of
    /// the part before the client has the bytes, hashes and record of the assembly with the
    /// disk read back (`assemble_disk` and `append_x86`), and without a client the whole
    /// disk's hash is the file's.
    #[test]
    fn the_one_pass_disk_is_the_two_pass_disk() {
        let d = std::env::temp_dir().join(format!("hydo-onepass-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, c) = (d.join("a.img"), d.join("b.img"), d.join("c.img"));
        let mut av = vec![0u8; 2 << 20];
        av[1024] = 5;
        av[(1 << 20) + 3] = 6;
        let mut bv = vec![0u8; 1 << 20];
        bv[77] = 7;
        std::fs::write(&a, &av).unwrap();
        std::fs::write(&b, &bv).unwrap();
        std::fs::write(&c, b"the client").unwrap();
        let (p1, n1) = (2048u64, 4096u64);
        let (p2, n2) = (p1 + n1, 2048u64);
        let parts = [(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)];
        let imgs: [(&Path, u64); 2] = [(&a, p1), (&b, p2)];
        let old = d.join("old.img");
        image::assemble_disk(&old, p2 + n2, &parts, &imgs).unwrap();
        let (last0, sha0) = append_x86(&old, &c, 1).unwrap();
        let new = d.join("new.img");
        let obs = prefix_observers((p2 + n2) * 512, 1).unwrap();
        let (shas, outs) =
            image::assemble_disk_observed(&new, p2 + n2, &parts, &imgs, obs).unwrap();
        assert_eq!(shas, vec![fsx::sha(&a).unwrap(), fsx::sha(&b).unwrap()]);
        let (last1, sha1) = append_x86_observed(&new, &c, 1, &outs).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), std::fs::read(&new).unwrap());
        assert_eq!(sha0, sha1);
        assert_eq!(sha1, fsx::sha(&new).unwrap());
        assert_eq!(
            (last0.prefix, &last0.prefix_sha256),
            (last1.prefix, &last1.prefix_sha256)
        );
        assert_eq!(
            last0.mid.as_ref().map(|m| m.state),
            last1.mid.as_ref().map(|m| m.state)
        );
        let whole = d.join("whole.img");
        let (_, outs) = image::assemble_disk_observed(
            &whole,
            p2 + n2,
            &parts,
            &imgs,
            vec![image::WholeSha::boxed()],
        )
        .unwrap();
        assert_eq!(outs[0][0], fsx::sha(&whole).unwrap());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_kept_state_finishes_the_whole_digest() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        for cut in [0usize, 64, 4096, 262_144] {
            for end in [cut, cut + 1, cut + 55, cut + 56, cut + 64, data.len()] {
                let mut st = H0;
                blocks(&mut st, &data[..cut]);
                assert_eq!(
                    finish(st, cut as u64, &data[cut..end]),
                    fsx::hex(&Sha256::digest(&data[..end])),
                    "{cut} {end}"
                );
            }
        }
        assert_eq!(state_of(&state_hex(&H0)), Some(H0));
    }

    #[test]
    fn a_dst_under_hydo_is_the_file_itself() {
        assert_eq!(place("/hydo/bin/c"), ("bin/c".to_string(), false));
        assert_eq!(place("/usr/bin/c"), (".files/usr/bin/c".to_string(), true));
    }

    /// Milestone 556 (tentative number): the room of a client file system is at most what
    /// mke2fs 1.47 leaves free with hydo's options (measured on the bare-metal machine: 2,807,
    /// 6,647, 26,615 and 57,331 blocks at 16, 32, 128 and 256 MiB), and a 12 MiB client needs
    /// 32 MiB where 1.3 times its tree gave 16.
    #[test]
    fn the_client_partition_counts_the_file_systems_room() {
        for (mib, free) in [(16, 2807), (32, 6647), (128, 26615), (256, 57331)] {
            let r = client_room(mib, 20);
            assert!(r <= free && free - r < 32, "{mib} MiB: {r} of {free}");
        }
        assert_eq!(journal_blocks(4096), 1024);
        assert_eq!(journal_blocks(32768), 4096);
        // a tree of many files gets the inodes of image::inodes_for
        assert!(client_room(16, 10_000) < client_room(16, 20));
        let small = TreeNeed {
            blocks: 40,
            entries: 14,
        };
        assert_eq!(client_fit_mib(small), 16);
        // the KurrentDB client of bug campaign Z: about 12 MiB and a few small files
        let go = TreeNeed {
            blocks: 12 * 256 + 20,
            entries: 14,
        };
        assert_eq!(client_fit_mib(go), 32);
        // the largest file that 16 MiB held (10.75 MiB) fits at 16 with a tenth more and 1 MiB
        // only below about 9 MiB
        assert_eq!(
            client_fit_mib(TreeNeed {
                blocks: 9 * 256,
                entries: 14
            }),
            16
        );
        assert_eq!(
            client_fit_mib(TreeNeed {
                blocks: 10 * 256,
                entries: 14
            }),
            32
        );
        // the tree's own sizes: a file, a folder, a short and a long link
        let d = std::env::temp_dir().join(format!("hydo-client-need-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(d.join("bin/c"), vec![7u8; 3 * 4096 + 1]).unwrap();
        std::os::unix::fs::symlink("c", d.join("bin/short")).unwrap();
        std::os::unix::fs::symlink("x".repeat(80), d.join("bin/long")).unwrap();
        let n = tree_need(&d).unwrap();
        // 2 folders, 4 blocks of the file, 1 of the long link
        assert_eq!(
            n,
            TreeNeed {
                blocks: 7,
                entries: 5
            }
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
